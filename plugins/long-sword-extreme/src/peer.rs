//! Long-sword state and persistent contacts for each receiving hunter.
use crate::battle::{BATTLES, Battle};
use mhgu_sdk::{
    hunter,
    weapon::style::{
        action,
        remote::{PLAYER_COUNT, Playback, Roster},
    },
};

pub(super) static PLAYBACK: Playback = Playback {
    tick,
    observe: None,
    action_state: None,
};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Slot(pub usize);
pub(super) const COUNT: usize = PLAYER_COUNT;

impl Slot {
    pub(super) fn of(actor: u32) -> Option<Self> {
        let key = BATTLES.owner(actor)?;
        Some(Self(key.index()))
    }

    pub(super) fn live(self) -> Option<u32> {
        let roster = unsafe { Roster::current() }?;
        let key = roster.get(self.0)?;
        if BATTLES.owner(key.actor)? != key {
            return None;
        }
        if key.role.controlled() {
            (key.style() == Some(crate::STYLE_ID)).then_some(key.actor)
        } else {
            unsafe { BATTLES.live_peer(self.0, &roster, crate::WEAPON) }
        }
    }

    pub(super) fn reset_contacts(self) {
        crate::instant::reset(self);
        crate::discharge::reset(self);
        crate::release::reset(self);
    }
}

unsafe extern "C" fn tick(actor: u32, state: u8) {
    unsafe {
        let Some(index) = Roster::current().and_then(|roster| roster.peer_index(actor)) else {
            return;
        };
        if hunter::equipped_weapon(actor) != Some(crate::WEAPON) {
            return;
        }
        let slot = Slot(index);
        BATTLES.update_peer(index, actor, |playback, changed| {
            if changed {
                slot.reset_contacts();
            }
            playback
                .get_or_insert_with(|| Battle::peer(actor, slot))
                .play_received(actor, state);
        });
    }
}

pub(super) unsafe fn collision_pass(slot: Slot) {
    let Some(actor) = slot.live() else {
        BATTLES.update_peer(slot.0, 0, |_, changed| {
            if changed {
                slot.reset_contacts();
            }
        });
        return;
    };
    BATTLES.try_with(actor, |playback| {
        if let Some(battle) = playback {
            unsafe { battle.submit_counter_strike(actor) };
            if battle.remote {
                // Native recoil and arts never call the peer action handler.
                let (group, index) = unsafe { action::current(actor) };
                if !unsafe { hunter::in_displayed_area(actor) }
                    || !matches!(action::custom_id(group, index), Some(48..=53 | 71 | 72))
                {
                    battle.clear_action_effects();
                }
            }
        }
    });
}
