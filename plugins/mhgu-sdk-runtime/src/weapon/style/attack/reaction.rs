//! Deliver authored ground reactions inside GU's monster damage pass.
use crate::weapon::party;
use alloc::vec::Vec;
use mhgu_sdk::{
    combat::collision::hurt::{MonsterSpawn, prepare_ground_topple},
    hunter::party::Member,
    service,
    sync::Shared,
};

struct PendingTopple {
    hunter: Member,
    style: u32,
    target: u32,
    spawn: MonsterSpawn,
}

static PENDING: Shared<Vec<PendingTopple>> = Shared::new(Vec::new());

pub(super) fn queue(hunter: u32, style: u32, target: u32, spawn: MonsterSpawn) {
    if service::on_game_thread()
        && let Some(hunter) = party::find(hunter)
    {
        PENDING.with(|pending| {
            pending.retain(|entry| entry.target != target);
            pending.push(PendingTopple {
                hunter,
                style,
                target,
                spawn,
            });
        });
    }
}

pub(super) fn clear(hunter: u32) {
    PENDING.with(|pending| pending.retain(|entry| entry.hunter.actor != hunter));
}

fn take(target: u32) -> Option<PendingTopple> {
    PENDING.with(|pending| {
        let position = pending.iter().position(|entry| entry.target == target)?;
        Some(pending.swap_remove(position))
    })
}

#[forge::hook(offset = 0x9d67c)]
unsafe fn clear_damage(actor: u32) -> u32 {
    // GU clears a monster's accumulated damage before the next collision
    // batch. A reaction that was bypassed expires with those same hits.
    take(actor);
    original!(actor)
}

#[forge::hook(offset = 0x9a828)]
unsafe fn react(actor: u32) -> u32 {
    if let Some(pending) = take(actor)
        && service::on_game_thread()
        && party::find(pending.hunter.actor) == Some(pending.hunter)
    {
        let hunter = pending.hunter.actor;
        let entry = unsafe {
            if pending.hunter.role.controlled() {
                crate::weapon::style::controlled_entry(hunter)
            } else {
                crate::weapon::style::multiplayer::peer_entry(hunter)
            }
        };
        if entry.is_some_and(|entry| entry.style.id == pending.style)
            && unsafe { MonsterSpawn::from_owned_damage_target(hunter, actor) }
                == Some(pending.spawn)
        {
            unsafe { prepare_ground_topple(actor) };
        }
    }
    // Both extensions use GU's one post-damage dispatch, in this order.
    unsafe { crate::species::response::prepare_reaction(actor) };
    original!(actor)
}

pub(super) fn install(base: u32) {
    forge::install_hook!(base, clear_damage);
    forge::install_hook!(base, react);
}
