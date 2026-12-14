//! Deprecated compatibility shim; use [`crate::hunter`].

/// # Safety
/// The actor must be the live local quest hunter on the game thread.
#[deprecated(note = "use mhgu_sdk::hunter::apply_attack_bonus")]
pub unsafe fn apply_attack_bonus(actor: u32, amount: i8, frames: f32) {
    unsafe { crate::hunter::apply_attack_bonus(actor, amount, frames) }
}

/// # Safety
/// The actor must be the live local quest hunter on the game thread.
#[deprecated(note = "use mhgu_sdk::hunter::grant_super_armor")]
pub unsafe fn grant_super_armor(actor: u32, frames: f32) {
    unsafe { crate::hunter::grant_super_armor(actor, frames) }
}

/// # Safety
/// The actor must be the live local quest hunter on the game thread.
#[deprecated(note = "use mhgu_sdk::hunter::restore_sharpness")]
pub unsafe fn restore_sharpness(actor: u32, amount: u16) {
    unsafe { crate::hunter::restore_sharpness(actor, amount) }
}

/// # Safety
/// The actor must be the live local quest hunter with an initialized melee weapon.
#[deprecated(note = "use mhgu_sdk::hunter::set_sharpness_points")]
pub unsafe fn set_sharpness_points(actor: u32, points: i32) {
    unsafe { crate::hunter::set_sharpness_points(actor, points) }
}

/// # Safety
/// Call on GU's game thread and use the actor within this callback.
#[deprecated(note = "use mhgu_sdk::hunter::local or Hunter::local")]
pub unsafe fn local() -> Option<u32> {
    unsafe { crate::hunter::local() }
}

/// # Safety
/// The actor must be a live GU hunter on the game thread.
#[deprecated(note = "use mhgu_sdk::hunter::area or Character::area")]
pub unsafe fn area(actor: u32) -> u8 {
    unsafe { crate::hunter::area(actor) }
}

/// # Safety
/// The actor must be a live hunter on the game thread.
#[deprecated(note = "use mhgu_sdk::hunter::in_displayed_area or Hunter::in_displayed_area")]
pub unsafe fn in_displayed_area(actor: u32) -> bool {
    unsafe { crate::hunter::in_displayed_area(actor) }
}

/// # Safety
/// Both actors must be live hunters on the game thread.
#[deprecated(note = "use mhgu_sdk::hunter::visible_to or Hunter::visible_to")]
pub unsafe fn visible_to(actor: u32, observer: u32) -> bool {
    unsafe { crate::hunter::visible_to(actor, observer) }
}

/// # Safety
/// The actor must be a live quest hunter on the game thread.
#[deprecated(note = "use mhgu_sdk::hunter::is_alive or Hunter::is_alive")]
pub unsafe fn is_alive(actor: u32) -> bool {
    unsafe { crate::hunter::is_alive(actor) }
}

/// # Safety
/// The actor must be a live GU hunter on the game thread.
#[deprecated(note = "use mhgu_sdk::hunter::equipped_weapon or Hunter::equipped_weapon")]
pub unsafe fn equipped_weapon(actor: u32) -> Option<u8> {
    unsafe { crate::hunter::equipped_weapon(actor) }
}

/// # Safety
/// The actor must be a live GU hunter on the game thread.
#[deprecated(note = "use mhgu_sdk::hunter::is_female or Hunter::is_female")]
pub unsafe fn is_female(actor: u32) -> bool {
    unsafe { crate::hunter::is_female(actor) }
}

/// # Safety
/// The actor must be a live GU hunter on the game thread.
#[deprecated(note = "use mhgu_sdk::hunter::uses_primary_model or Hunter::uses_primary_model")]
pub unsafe fn uses_primary_model(actor: u32, path: &core::ffi::CStr) -> bool {
    unsafe { crate::hunter::uses_primary_model(actor, path) }
}

/// # Safety
/// The actor must be a live, equipped quest hunter on the game thread.
#[deprecated(note = "use mhgu_sdk::hunter::sharpness_grade or Hunter::sharpness_grade")]
pub unsafe fn sharpness_grade(actor: u32) -> u32 {
    unsafe { crate::hunter::sharpness_grade(actor) }
}

/// # Safety
/// The actor must be a live GU hunter on the game thread.
#[deprecated(note = "use mhgu_sdk::hunter::is_quest or Hunter::is_quest")]
pub unsafe fn is_quest(actor: u32) -> bool {
    unsafe { crate::hunter::is_quest(actor) }
}

/// # Safety
/// The actor must be a live, equipped GU hunter on the game thread.
#[deprecated(note = "use mhgu_sdk::hunter::has_skill or Hunter::has_skill")]
pub unsafe fn has_skill(actor: u32, skill: u32) -> bool {
    unsafe { crate::hunter::has_skill(actor, skill) }
}

/// # Safety
/// The actor must be a live, equipped GU hunter on the game thread.
#[deprecated(note = "use mhgu_sdk::hunter::has_food_skill or Hunter::has_food_skill")]
pub unsafe fn has_food_skill(actor: u32, skill: u32) -> bool {
    unsafe { crate::hunter::has_food_skill(actor, skill) }
}

/// # Safety
/// The actor must be a live, equipped GU hunter on the game thread.
#[deprecated(note = "use mhgu_sdk::hunter::evasion_level or Hunter::evasion_level")]
pub unsafe fn evasion_level(actor: u32) -> i32 {
    unsafe { crate::hunter::evasion_level(actor) }
}

/// # Safety
/// The actor must be a live quest hunter on the game thread.
#[deprecated(note = "use mhgu_sdk::hunter::is_restrained or Hunter::is_restrained")]
pub unsafe fn is_restrained(actor: u32) -> bool {
    unsafe { crate::hunter::is_restrained(actor) }
}
