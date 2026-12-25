//! Observe GU's native hunter hold without taking ownership of the sequence.
use mhgu_sdk::{hunter::Hunter, monster::context::MonsterContext, service};
use super::hunter::{Life, lifecycle};

const HOLD_QUERY: u32 = 0xC7318;
const HOLD_QUERY_HEAD: [u32; 3] = [0xE92D41F0, 0xE1A08001, 0xE1A07000];
const HUNTER_MANAGER: u32 = 0x1885B58;
const HUNTER_AT: u32 = 0x276748;
const HUNTER_AT_HEAD: [u32; 2] = [0xE0800101, 0xE590001C];
const HOLD_ENEMY_OFFSET: usize = 12902;
const STRUGGLE_REMAINING_OFFSET: usize = 11077;

/// Native hunter state and predicate results from GU C7318. The original phase decides how
/// to use them. In particular, mode 1 permits UEm043's native held branch
/// and is also true in an entry action. No mode alone certifies escape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HoldObservation {
    pub action: (u16, u16),
    /// Native mHoldDamageEnemyId. 0xFFFF means there is no assigned holder.
    pub holder_set_id: u16,
    /// Raw native escape counter. Interpret alongside the action and holder.
    pub struggle_remaining: u8,
    pub mode0: bool,
    pub mode1: bool,
    pub mode3: bool,
    pub mode5: bool,
}

/// Current FHL1 life for a live GU hunter in this roster slot and task.
/// The FHL1 producer supplies quest. Do not pass an HQC1 epoch or quest ID.
///
/// # Safety
/// Use the active GU 1.4 ARM Forge text address and call on the game thread.
pub unsafe fn life_at(base: u32, quest: u32, slot: u8) -> Option<Life> {
    if quest == 0 {
        return None;
    }
    let address = unsafe { roster_address(base, slot) }?;
    let life = (lifecycle()?.current)(quest, address);
    (life.quest == quest && life.hunter == address && life.actor != 0).then_some(life)
}

unsafe fn roster_address(base: u32, slot: u8) -> Option<u32> {
    if base == 0 || !service::on_game_thread() || slot >= 4 {
        return None;
    }
    unsafe {
        if ((base + HUNTER_AT) as *const [u32; 2]).read() != HUNTER_AT_HEAD {
            return None;
        }
        let manager = ((base + HUNTER_MANAGER) as *const u32).read();
        if manager == 0 {
            return None;
        }
        let at: unsafe extern "C" fn(u32, u32) -> u32 =
            core::mem::transmute((base + HUNTER_AT) as usize);
        let hunter = Hunter::from_raw(at(manager, u32::from(slot)))?;
        (hunter.is_quest() && hunter.is_alive()).then_some(hunter.actor_address())
    }
}

/// Read the live, registered hunter at the given GU quest roster slot.
/// Call in the current monster's callback with the Life supplied by its
/// lifecycle owner. None indicates an unavailable observation.
///
/// # Safety
/// `base` must be the current GU 1.4 ARM main text address. Obtain it from
/// the loaded Forge instance, and call with a live MonsterContext.
pub unsafe fn observe(base: u32, ctx: &MonsterContext<'_>, life: Life, slot: u8) -> Option<HoldObservation> {
    if base == 0 || !service::on_game_thread() || slot >= 4 || life.quest == 0 || life.actor == 0
        || life.hunter == 0 || ctx.health().0 <= 0 || ctx.spawn().set_id == u16::MAX
        || (lifecycle()?.current)(life.quest, life.hunter) != life
    {
        return None;
    }

    unsafe {
        if ((base + HOLD_QUERY) as *const [u32; 3]).read() != HOLD_QUERY_HEAD {
            return None;
        }
        if roster_address(base, slot)? != life.hunter {
            return None;
        }
        let hunter = Hunter::from_raw(life.hunter)?;
        if hunter.area() != ctx.character().area() {
            return None;
        }

        let query: unsafe extern "C" fn(u32, u32, u32, u32) -> u32 =
            core::mem::transmute((base + HOLD_QUERY) as usize);
        let check = |mode| query(ctx.actor_address(), mode, u32::from(slot), 1) != 0;
        let hunter_address = life.hunter as *const u8;
        Some(HoldObservation {
            action: hunter.current_action(),
            holder_set_id: hunter_address.add(HOLD_ENEMY_OFFSET).cast::<u16>().read(),
            struggle_remaining: hunter_address.add(STRUGGLE_REMAINING_OFFSET).read(),
            mode0: check(0),
            mode1: check(1),
            mode3: check(3),
            mode5: check(5),
        })
    }
}
