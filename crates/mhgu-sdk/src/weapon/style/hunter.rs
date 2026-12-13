//! GU's live hunter manager and equipped weapon query.
use crate::memory::entry;

core::arch::global_asm!(
    ".syntax unified",
    ".arm",
    ".fpu vfpv3",
    ".text",
    ".align 2",
    ".global mhgu_timed_attack_bonus",
    ".hidden mhgu_timed_attack_bonus",
    ".type mhgu_timed_attack_bonus,%function",
    "mhgu_timed_attack_bonus:",
    "vmov s0,r2",
    "mov r2,#0",
    "bx r3",
);
unsafe extern "C" {
    fn mhgu_timed_attack_bonus(actor: u32, amount: i32, frames: u32, setter: usize);
}

/// Apply a timed additive attack bonus in GU's Might Seed slot if it improves
/// the current bonus. GU handles expiry, stat recalculation and the HUD.
///
/// # Safety
/// The actor must be the live local quest hunter on the game thread.
pub unsafe fn apply_attack_bonus(actor: u32, amount: i8, frames: f32) {
    unsafe {
        if ((actor + 10242) as *const i8).read() < amount {
            mhgu_timed_attack_bonus(actor, i32::from(amount), frames.to_bits(), entry(0x301e90));
        }
    }
}

/// Extend GU's super armor timer without shortening an existing effect.
/// # Safety
/// The actor must be the live local quest hunter on the game thread.
pub unsafe fn grant_super_armor(actor: u32, frames: f32) {
    let timer = (actor + 10288) as *mut f32;
    unsafe { timer.write(timer.read().max(frames)) };
}

/// Restore sharpness up to the equipped weapon's current maximum.
///
/// # Safety
/// The actor must be the live local quest hunter on the game thread.
pub unsafe fn restore_sharpness(actor: u32, amount: u16) {
    let restore: unsafe extern "C" fn(u32, i32, u32) =
        unsafe { core::mem::transmute(entry(0x2ad288)) };
    unsafe { restore(actor, i32::from(amount), 0) };
}

/// Set the current points and refresh GU's cached grade without a sharpening event.
/// # Safety
/// The actor must be the live local quest hunter with an initialized melee weapon.
pub unsafe fn set_sharpness_points(actor: u32, points: i32) {
    unsafe {
        let maximum = ((actor + 10104) as *const i32).read();
        let points = points.clamp(0, maximum.max(0));
        let grade: unsafe extern "C" fn(u32, i32) -> u32 =
            core::mem::transmute(entry(0x29cdfc));
        ((actor + 10100) as *mut i32).write(points);
        ((actor + 5104) as *mut u32).write(grade(actor, points));
    }
}

pub(super) unsafe fn manager() -> Option<u32> {
    let manager = unsafe { (entry(0x1885b58) as *const u32).read() };
    (manager != 0).then_some(manager)
}

pub(super) unsafe fn local_in(manager: u32) -> u32 {
    let local: unsafe extern "C" fn(u32) -> u32 = unsafe { core::mem::transmute(entry(0x276278)) };
    unsafe { local(manager) }
}

/// # Safety
/// Call on GU's game thread and use the actor within this callback.
pub unsafe fn local() -> Option<u32> {
    let actor = unsafe { local_in(manager()?) };
    (actor != 0).then_some(actor)
}

/// # Safety
/// The actor must be a live GU hunter on the game thread.
pub unsafe fn area(actor: u32) -> u8 {
    unsafe { ((actor + 4180) as *const u8).read() }
}

/// Is the hunter in the area GU is displaying? During scene setup, use the local hunter.
///
/// # Safety
/// The actor must be a live hunter on the game thread.
pub unsafe fn in_displayed_area(actor: u32) -> bool {
    let owner = unsafe { area(actor) };
    crate::scene::Scene::active_area().or_else(|| unsafe { local().map(|hunter| area(hunter)) })
        == Some(owner)
}

/// Check a peer against both the observer and the displayed scene during area transitions.
///
/// # Safety
/// Both actors must be live hunters on the game thread.
pub unsafe fn visible_to(actor: u32, observer: u32) -> bool {
    let owner = unsafe { area(actor) };
    owner == unsafe { area(observer) }
        && crate::scene::Scene::active_area().is_none_or(|area| area == owner)
}

/// # Safety
/// The actor must be a live quest hunter on the game thread.
pub unsafe fn is_alive(actor: u32) -> bool {
    unsafe { ((actor + 5078) as *const i16).read() > 0 }
}

/// # Safety
/// The actor must be a live GU hunter on the game thread.
pub unsafe fn equipped_weapon(actor: u32) -> Option<u8> {
    unsafe {
        let equipment = ((actor + 5060) as *const u32).read();
        (equipment != 0).then(|| ((equipment + 1236) as *const u8).read())
    }
}

/// # Safety
/// The actor must be a live GU hunter on the game thread.
pub unsafe fn is_female(actor: u32) -> bool {
    unsafe {
        let equipment = ((actor + 5060) as *const u32).read();
        equipment != 0 && ((equipment + 1240) as *const u8).read() == 1
    }
}

/// Compare the primary part's bound rModel path (GU BCB6BC and 307F18).
/// # Safety
/// The actor must be a live GU hunter on the game thread.
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub unsafe fn uses_primary_model(actor: u32, path: &core::ffi::CStr) -> bool {
    unsafe {
        let part = ((actor + 9120) as *const u32).read();
        if part == 0 { return false; }
        let model = ((part + 240) as *const u32).read();
        model != 0 && core::ffi::CStr::from_ptr((model + 8) as *const _) == path
    }
}

/// Read the hunter's current sharpness grade through the virtual used by GU 178030.
///
/// # Safety
/// The actor must be a live, equipped quest hunter on the game thread.
pub unsafe fn sharpness_grade(actor: u32) -> u32 {
    unsafe {
        let vtable = (actor as *const *const usize).read();
        let grade: unsafe extern "C" fn(u32) -> u32 =
            core::mem::transmute(vtable.add(508 / 4).read());
        grade(actor)
    }
}

/// Whether this actor has the task hunter layout used by weapon actions.
///
/// # Safety
/// The actor must be a live GU hunter on the game thread.
pub unsafe fn is_quest(actor: u32) -> bool {
    unsafe {
        let vtable = (actor as *const *const usize).read();
        if vtable.is_null() {
            return false;
        }
        let get_type: unsafe extern "C" fn(u32) -> *const usize =
            core::mem::transmute(vtable.add(5).read());
        let quest = entry(0x1886bb8) as *const usize; // uPlayerQuest
        let mut kind = get_type(actor);
        while !kind.is_null() {
            if kind == quest {
                return true;
            }
            // MtDTI's parent descriptor is set by GU 7AEDCC.
            kind = kind.add(4).read() as *const usize;
        }
        false
    }
}

/// # Safety
/// The actor must be a live, equipped GU hunter on the game thread.
pub unsafe fn has_skill(actor: u32, skill: u32) -> bool {
    let has: unsafe extern "C" fn(u32, u32) -> u32 =
        unsafe { core::mem::transmute(entry(0x2864c4)) };
    unsafe { has(actor, skill) != 0 }
}

/// # Safety
/// The actor must be a live, equipped GU hunter on the game thread.
pub unsafe fn has_food_skill(actor: u32, skill: u32) -> bool {
    let has: unsafe extern "C" fn(u32, u32) -> u32 =
        unsafe { core::mem::transmute(entry(0x2864d4)) };
    unsafe { has(actor, skill) == 1 }
}

/// Resolve the effective Evasion level, including GU's conditional bonuses.
///
/// # Safety
/// The actor must be a live, equipped GU hunter on the game thread.
pub unsafe fn evasion_level(actor: u32) -> i32 {
    let query: unsafe extern "C" fn(u32) -> i32 = unsafe { core::mem::transmute(entry(0x2a69dc)) };
    unsafe { query(actor) }
}

/// Whether GU currently restrains the hunter from weapon actions and Hunter Arts
/// (snowman, mud, web, bone/mucus, heavy bubble, stun, paralysis, or sleep;
/// matches GU 2A98AC, 2F1900, and 11E3F44).
///
/// # Safety
/// The actor must be a live quest hunter on the game thread.
pub unsafe fn is_restrained(actor: u32) -> bool {
    unsafe {
        let bound: unsafe extern "C" fn(u32) -> u32 = core::mem::transmute(entry(0x2a98ac));
        let stunned: unsafe extern "C" fn(u32) -> u32 = core::mem::transmute(entry(0x2f1900));
        bound(actor) != 0
            || stunned(actor) != 0
            || ((actor + 10404) as *const i32).read() > 0
            || ((actor + 10412) as *const i32).read() > 0
    }
}
