//! Native quest carry locomotion for a field object drawn by the caller.
//! This path never awards a pouch item or requests a retail carry model.
use super::{
    Hunter,
    party::{self, Member, Role},
};
use crate::memory::{Field, entry};

const GROUP: u16 = 0x1000;
const MODEL_KIND: Field<u16> = Field::at(12958);
const STATE: Field<u16> = Field::at(12960);
const PROP: Field<u32> = Field::at(12964);
const USED_ITEM: Field<u16> = Field::at(9504);

/// Match a remote field carry before GU allocates an inventory prop.
/// The callback only inspects the world, without entering another action.
/// Register with [super::interaction::register_peer_carry].
pub type PeerProvider = extern "C" fn(&Member, &Hunter<'_>) -> bool;

/// # Safety
/// Called by the resident runtime on the game thread at GU 2FFD60.
#[doc(hidden)]
pub unsafe fn prepare_peer(actor: u32, matches: impl FnOnce(&Member, &Hunter<'_>) -> bool) {
    let Some(member) = party::member(actor).filter(|m| m.role == Role::Remote) else {
        return;
    };
    let Some(hunter) = (unsafe { member.hunter() }) else {
        return;
    };
    let object = hunter.0.object();
    // 2FFD60 maps 2105..2115 to eleven retail carry models. An unknown
    // item otherwise gets the first model even without a real pickup.
    if matches!(hunter.current_action(), (GROUP, 0..=2 | 9))
        && object.get(STATE) == 0
        && hunter.empty_prop()
        && !(2105..=2115).contains(&object.get(USED_ITEM))
        && unsafe { hunter.is_alive() }
        && matches(&member, &hunter)
    {
        unsafe { hunter.set_carry_state(2) };
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CarryState {
    Holding,
    Releasing,
    Released,
}

impl Hunter<'_> {
    /// Inspect a field carry, including on peers. Slot 3 keeps the load
    /// until the release marker in 2C40D0. Ignore retail props even when
    /// their native group and motion are identical.
    ///
    /// # Safety
    /// Requires a live quest hunter on the game thread.
    pub unsafe fn field_carry_state(self) -> Option<CarryState> {
        let (group, slot) = self.current_action();
        if group != GROUP || !self.empty_prop() {
            return None;
        }
        match (slot, self.0.object().get(STATE)) {
            (3, 2) => Some(CarryState::Releasing),
            (3, 0 | 4) => Some(CarryState::Released),
            // 2C3A28 also dispatches steps, ledges and landing poses
            // (e.g. slot 14 -> 2CDEC4). GU retains state 2 through them.
            (_, 2) => Some(CarryState::Holding),
            _ => None,
        }
    }

    fn empty_prop(self) -> bool {
        let actor = self.0.object();
        actor.get(MODEL_KIND) == 0 && actor.get(PROP) == 0
    }

    unsafe fn change_carry_action(self, group: u16, slot: u16) -> bool {
        // uPlayerQuest +760 (2AB670) handles motion bookkeeping and netPlAction.
        let change: unsafe extern "C" fn(u32, u32, u32, u32) -> u32 =
            unsafe { core::mem::transmute(entry(0x2ab670)) };
        unsafe { change(self.actor_address(), group.into(), slot.into(), 0) };
        self.current_action() == (group, slot)
    }

    unsafe fn set_carry_state(self, state: u32) {
        let set: unsafe extern "C" fn(u32, u32) = unsafe { core::mem::transmute(entry(0x2ffe74)) };
        unsafe { set(self.actor_address(), state) };
    }
}

/// A field carry owned by one controlled hunter generation. Release this on
/// the quest thread when the field object disappears. GU owns ordinary exits.
#[must_use = "keep alive until GU or the field object releases the load"]
pub struct FieldCarry(Member);

impl FieldCarry {
    /// Start the ordinary sheathed carry action for an externally drawn object.
    ///
    /// # Safety
    /// Begin, use and drop only on the GU game thread, outside any lock that
    /// may be acquired by hunter callbacks. The caller arbitrates the object.
    pub unsafe fn begin(member: Member) -> Option<Self> {
        if !member.role.controlled() {
            return None;
        }
        let hunter = unsafe { member.hunter() }?;
        if !hunter.is_quest()
            || !matches!(hunter.current_action(), (1, 0 | 23 | 24) | (2, 0..=5 | 13))
            || hunter.0.object().get(STATE) != 0
            || !hunter.empty_prop()
            || hunter.airborne()
            || unsafe {
                !hunter.is_alive() || crate::weapon::style::action::weapon_drawn(member.actor)
            }
        {
            return None;
        }
        // 2FFD60 skips the retail egg/ore prop when state 2 is already
        // active. Leave the used item (+9504) and pouch untouched.
        unsafe {
            hunter.set_carry_state(2);
            if !hunter.change_carry_action(GROUP, 9) {
                if hunter.empty_prop() && hunter.0.object().get(STATE) == 2 {
                    hunter.set_carry_state(0);
                }
                return None;
            }
        }
        Some(Self(member))
    }

    /// Run GU's normal release animation, including its hand-off frame.
    pub fn release(&self) -> bool {
        let Some(hunter) = (unsafe { self.0.hunter() }) else {
            return false;
        };
        unsafe {
            hunter.is_alive()
                && matches!(hunter.current_action(), (GROUP, 0..=2 | 9))
                && !hunter.airborne()
                && hunter.field_carry_state() == Some(CarryState::Holding)
                && hunter.change_carry_action(GROUP, 3)
        }
    }
}

impl Drop for FieldCarry {
    fn drop(&mut self) {
        let Some(hunter) = (unsafe { self.0.hunter() }) else {
            return;
        };
        // Never cancel damage, a new action or a normal inventory carry.
        if matches!(
            unsafe { hunter.field_carry_state() },
            Some(CarryState::Holding | CarryState::Releasing)
        ) {
            unsafe {
                hunter.set_carry_state(0);
                if hunter.is_alive() {
                    hunter.change_carry_action(1, 0);
                }
            }
        }
    }
}
