use core::sync::atomic::{
    AtomicBool,
    Ordering::{Acquire, Release},
};
use mhgu_sdk::{
    combat::hitstop::{self, Mode, Response, Rule},
    hunter::{
        self,
        party::{HunterStates, Member, PLAYER_COUNT},
    },
    sync::Shared,
};

use crate::weapon::{
    party, read, set,
    style::{controller, deflection::contact_serial},
};

const STOP: u32 = 108;
const FULL: u32 = 10156;
const SLOW: u32 = 10160;

#[derive(Clone, Copy)]
struct Resolved {
    hit: u32,
    serial: u16,
    response: Response,
}

// Keep the same four in-flight contacts per hunter. A flurry of world hits
// from one weapon must not exhaust another hunter's hitstop records.
static RESOLVED: HunterStates<[Option<Resolved>; 4]> = HunterStates::new(|| [None; 4]);
static PENDING: Shared<[Option<(Member, f32)>; PLAYER_COUNT]> = Shared::new([None; PLAYER_COUNT]);
static HAS_PENDING: AtomicBool = AtomicBool::new(false);

fn pending(key: Member, frames: f32) -> f32 {
    PENDING.with(|slots| {
        let old = core::mem::replace(
            &mut slots[key.index()],
            (frames > 0.).then_some((key, frames)),
        );
        HAS_PENDING.store(slots.iter().any(Option::is_some), Release);
        old.filter(|(owner, _)| *owner == key)
            .map_or(0., |(_, frames)| frames)
    })
}

pub(super) fn reset() {
    RESOLVED.clear();
    PENDING.with(|slots| {
        *slots = [None; PLAYER_COUNT];
        HAS_PENDING.store(false, Release);
    });
}

pub(super) fn clear(actor: u32) {
    RESOLVED.remove(actor);
    PENDING.with(|slots| {
        for slot in slots.iter_mut() {
            slot.take_if(|(key, _)| key.actor == actor);
        }
        HAS_PENDING.store(slots.iter().any(Option::is_some), Release);
    });
}

fn take(actor: u32, hit: u32) -> Option<Resolved> {
    RESOLVED.with(actor, |slots| {
        slots
            .iter_mut()
            .find_map(|slot| slot.take_if(|entry| entry.hit == hit))
    })
}

pub(super) unsafe fn finish_contact(hit: u32) {
    if hitstop::is_profiled(unsafe { read::<u8>(hit, STOP) }) {
        take(unsafe { read(hit, 112) }, hit);
    }
}

extern "C" fn bind(style: u32, rule: Rule) -> bool {
    let Some(entry) = super::super::registered_entry(style) else {
        return false;
    };
    entry.hitstop_rule.store(rule as *mut (), Release);
    true
}

pub(in crate::weapon::style) unsafe fn record(
    actor: u32,
    hit: u32,
    target: u32,
    part: u32,
    factor: *const f32,
) {
    let value = unsafe { read::<u8>(hit, STOP) };
    if target == 0 || !hitstop::is_profiled(value) {
        return;
    }
    unsafe {
        if read::<u32>(hit, 112) != actor {
            return;
        }
        let Some(key) = party::find(actor) else {
            return;
        };
        let entry = if key.role.controlled() {
            super::super::controlled_entry(actor)
        } else {
            super::super::multiplayer::peer_entry(actor)
        };
        let Some(rule) = entry
            .map(|e| e.hitstop_rule.load(Acquire))
            .filter(|p| !p.is_null())
        else {
            return;
        };
        let rule: Rule = core::mem::transmute(rule);
        let ratio = if read::<u16>(part, 10) & 0x2000 == 0 {
            factor.read()
        } else {
            0.
        };
        let response = rule(hitstop::frames(value).unwrap_or(0.), ratio);
        if !response.frames.is_finite() || response.frames < 0. || party::find(actor) != Some(key) {
            return;
        }
        let serial = contact_serial(hit);
        RESOLVED.with(actor, |slots| {
            if let Some(index) = slots
                .iter()
                .position(|slot| slot.is_some_and(|e| e.hit == hit))
                .or_else(|| slots.iter().position(Option::is_none))
            {
                slots[index] = Some(Resolved {
                    hit,
                    serial,
                    response,
                });
            }
        });
    }
}

#[forge::hook(offset = 0x16db68)]
unsafe fn resolve(manager: u32, hit: u32) -> u32 {
    unsafe {
        let actor = read::<u32>(hit, 112);
        if let Some(allow) = controller::active(actor).and_then(|action| action.allow_hitstop)
            && !allow(actor, hit)
        {
            return 0;
        }
        let encoded = read::<u8>(hit, STOP);
        let Some(frames) = hitstop::frames(encoded) else {
            return original!(manager, hit);
        };
        let eligible = actor != 0
            && read::<u8>(hit, 110) == 0
            && read::<u8>(hit, 48) & 8 != 0
            && hunter::is_quest(actor);
        let profiled = hitstop::is_profiled(encoded);
        let response = if profiled {
            take(actor, hit)
                .filter(|entry| eligible && entry.serial == contact_serial(hit))
                .and_then(|entry| {
                    Some((
                        party::find(actor)?,
                        entry.response,
                        read::<f32>(actor, FULL),
                        read::<f32>(actor, SLOW),
                    ))
                })
        } else {
            None
        };
        set(hit, STOP, hitstop::native_factor(encoded));
        let result = original!(manager, hit);
        set(hit, STOP, encoded);
        if let Some((key, response, full, slow)) = response {
            if party::find(actor) != Some(key) {
                return result;
            }
            // GU counts both timers down together. Include the full phase in
            // the slow timer so it becomes visible after the full timer expires.
            set(actor, FULL, full);
            set(
                actor,
                SLOW,
                match response.mode {
                    Mode::Slow => full + response.frames,
                    _ => slow,
                },
            );
            pending(
                key,
                match response.mode {
                    Mode::AddFull => response.frames,
                    _ => 0.,
                },
            );
        } else if !profiled
            && eligible
            && (read::<f32>(actor, FULL) > 0. || read::<f32>(actor, SLOW) > 0.)
        {
            set(actor, FULL, frames);
            set(actor, SLOW, 0f32);
        }
        result
    }
}

#[forge::hook(offset = 0x29cec4)]
unsafe fn tick(actor: u32) -> u32 {
    if !HAS_PENDING.load(Acquire) {
        return original!(actor);
    }
    let Some(key) = party::find(actor) else {
        return original!(actor);
    };
    let frames = pending(key, 0.);
    if frames == 0. {
        return original!(actor);
    }
    unsafe {
        // Apply the queued full stop without spending its first update.
        let full = read::<f32>(actor, FULL);
        let slow = read::<f32>(actor, SLOW);
        let result = original!(actor);
        if party::find(actor) != Some(key) {
            return result;
        }
        set(actor, FULL, full + frames);
        if slow > full {
            set(actor, SLOW, slow + frames);
        }
        result
    }
}

pub(super) fn install(base: u32) {
    static API: hitstop::Service = hitstop::Service(bind);
    forge::install_hook!(base, resolve);
    forge::install_hook!(base, tick);
    unsafe { hitstop::publish(&API) };
}
