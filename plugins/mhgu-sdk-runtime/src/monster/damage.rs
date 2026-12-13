//! Correlate a hunter contact with GU's accepted damage inside one hit-check call.
use super::MonsterContext;
use crate::gu::read;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering};
use mhgu_sdk::{
    monster::hit::{self, HunterDamage, HunterDamageFn, HunterDamageService},
    service::on_game_thread,
    sync::Shared,
    weapon::style::hunter,
};

struct Roll {
    position: [f32; 3],
    affinity: f32,
    hunter_slot: u8,
    local: bool,
    part: u8,
}

struct Contact {
    hit: u32,
    target: u32,
    part: u32,
    roll: Option<Roll>,
    event: Option<HunterDamage>,
}

static CURRENT: Shared<Option<Contact>> = Shared::new(None);
static OBSERVERS: Shared<Vec<HunterDamageFn>> = Shared::new(Vec::new());
static ENABLED: AtomicBool = AtomicBool::new(false);

extern "C" fn subscribe(observer: HunterDamageFn) -> bool {
    if !on_game_thread() {
        return false;
    }
    OBSERVERS.with(|list| {
        if !list.iter().any(|old| core::ptr::fn_addr_eq(*old, observer)) {
            list.push(observer);
        }
    });
    if !ENABLED.swap(true, Ordering::AcqRel) {
        super::install_damage_queue();
        forge::install_hook!(forge::mem::text_addr(), dispatch);
    }
    true
}

pub(super) fn publish() {
    static SERVICE: HunterDamageService = HunterDamageService(subscribe);
    unsafe { hit::publish_hunter_damage(&SERVICE) };
}

// GU 16C0C0 passes eight words. 170968 dispatches to 176AD0 or 173A24
// for hunters. Blocked contacts can roll affinity without ever queuing damage.
#[forge::hook(offset = 0x170968)]
unsafe fn dispatch(
    manager: u32,
    hit: u32,
    target: u32,
    point: u32,
    from: u32,
    to: u32,
    part: u32,
    flags: u32,
) -> u32 {
    if !on_game_thread() {
        return original!(manager, hit, target, point, from, to, part, flags);
    }
    let contact =
        (hit != 0 && part != 0 && unsafe { read::<u8>(hit, 109) } == 1).then_some(Contact {
            hit,
            target,
            part,
            roll: None,
            event: None,
        });
    let previous = CURRENT.with(|slot| core::mem::replace(slot, contact));
    let result = original!(manager, hit, target, point, from, to, part, flags);
    let completed = CURRENT.with(|slot| core::mem::replace(slot, previous));
    if let Some(event) = completed.and_then(|c| c.event) {
        // A callback may subscribe or produce another contact.
        let count = OBSERVERS.with(|list| list.len());
        for i in 0..count {
            let observer = OBSERVERS.with(|list| list[i]);
            observer(&event);
        }
    }
    result
}

// Called after the existing 17885C hook has applied any registered affinity changes.
pub(crate) unsafe fn resolved(actor: u32, hit: u32, target: u32, part: u32, affinity: *const f32) {
    if !ENABLED.load(Ordering::Acquire) || !on_game_thread() || actor == 0 || affinity.is_null() {
        return;
    }
    let local = unsafe { hunter::local() } == Some(actor);
    CURRENT.with(|slot| {
        let Some(c) = slot else { return };
        if (c.hit, c.target, c.part) != (hit, target, part) {
            return;
        }
        unsafe {
            c.roll = Some(Roll {
                position: read(hit, 32),
                affinity: affinity.read(),
                part: read(part, 8),
                hunter_slot: read(actor, 4177),
                local,
            });
        }
    });
}

pub(super) fn accepted(ctx: &MonsterContext<'_>, part: u8, amount: u32) {
    if ENABLED.load(Ordering::Acquire) {
        CURRENT.with(|slot| {
            if let Some(c) = slot
                && c.target == ctx.actor_address()
                && let Some(roll) = c.roll.take_if(|roll| roll.part == part)
            {
                c.event = Some(HunterDamage {
                    kind: ctx.kind(),
                    part,
                    amount,
                    position: roll.position,
                    affinity: roll.affinity,
                    hunter_slot: roll.hunter_slot,
                    local: roll.local,
                });
            }
        });
    }
}
