use core::sync::atomic::{
    AtomicBool,
    Ordering::{Acquire, Release},
};
use mhgu_sdk::{
    combat::hitstop::{self, Mode, Response, Rule},
    hunter,
    sync::Shared,
    weapon::style::remote::PLAYER_COUNT,
};

use crate::weapon::{
    read, set,
    style::{controller, deflection::contact_serial},
};

const STOP: u32 = 108;
const FULL: u32 = 10156;
const SLOW: u32 = 10160;

#[derive(Clone, Copy)]
struct Resolved {
    hit: u32,
    actor: u32,
    serial: u16,
    response: Response,
}

static RESOLVED: Shared<[Option<Resolved>; PLAYER_COUNT]> = Shared::new([None; PLAYER_COUNT]);

static PENDING: Shared<[(u32, f32); PLAYER_COUNT]> = Shared::new([(0, 0.); PLAYER_COUNT]);
static HAS_PENDING: AtomicBool = AtomicBool::new(false);

fn pending(actor: u32, frames: f32) -> f32 {
    if frames == 0. && !HAS_PENDING.load(Acquire) {
        return 0.;
    }
    PENDING.with(|slots| {
        let mut previous = 0.;
        if let Some(slot) = slots.iter_mut().find(|slot| slot.0 == actor) {
            previous = slot.1;
            *slot = (0, 0.);
        }
        if frames > 0.
            && let Some(slot) = slots.iter_mut().find(|slot| slot.0 == 0)
        {
            *slot = (actor, frames);
        }
        HAS_PENDING.store(slots.iter().any(|slot| slot.0 != 0), Release);
        previous
    })
}

pub(super) fn reset() {
    RESOLVED.with(|slots| *slots = [None; PLAYER_COUNT]);
    PENDING.with(|slots| {
        *slots = [(0, 0.); PLAYER_COUNT];
        HAS_PENDING.store(false, Release);
    });
}

pub(super) fn clear(actor: u32) {
    pending(actor, 0.);
    RESOLVED.with(|slots| {
        for slot in slots {
            slot.take_if(|entry| entry.actor == actor);
        }
    });
}

fn take(hit: u32) -> Option<Resolved> {
    RESOLVED.with(|slots| {
        slots
            .iter_mut()
            .find_map(|slot| slot.take_if(|entry| entry.hit == hit))
    })
}

pub(super) unsafe fn finish_contact(hit: u32) {
    if hitstop::is_profiled(unsafe { read::<u8>(hit, STOP) }) {
        take(hit);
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
        let entry = if super::super::local_hunter() == actor {
            super::super::local_entry(actor)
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
        if !response.frames.is_finite() || response.frames < 0. {
            return;
        }
        let serial = contact_serial(hit);
        RESOLVED.with(|slots| {
            if let Some(index) = slots
                .iter()
                .position(|slot| slot.is_some_and(|e| e.hit == hit))
                .or_else(|| slots.iter().position(Option::is_none))
            {
                slots[index] = Some(Resolved {
                    hit,
                    actor,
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
            take(hit)
                .filter(|entry| {
                    eligible && entry.actor == actor && entry.serial == contact_serial(hit)
                })
                .map(|entry| {
                    (
                        entry.response,
                        read::<f32>(actor, FULL),
                        read::<f32>(actor, SLOW),
                    )
                })
        } else {
            None
        };
        set(hit, STOP, hitstop::native_factor(encoded));
        let result = original!(manager, hit);
        set(hit, STOP, encoded);
        if let Some((response, full, slow)) = response {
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
                actor,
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
    let frames = pending(actor, 0.);
    if frames == 0. {
        return original!(actor);
    }
    unsafe {
        // Apply the queued full stop without spending its first update.
        let full = read::<f32>(actor, FULL);
        let slow = read::<f32>(actor, SLOW);
        let result = original!(actor);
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
