#![allow(deprecated)]
//! Deprecated compatibility shim; use [`crate::combat::melee`].

pub use crate::combat::melee::{
    BLADE_CONTACT_OFFSETS, BladeImpact, ContactCallback, ContactService, DamageKind,
    DeflectionService, ImpactService, MonsterReaction, MonsterStrikes, PartContact, PartImpact,
    PartService, Strike, StrikeContact, StrikePower, StrikeService, StrikeTarget, TargetContact,
    WorldStrikePower,
};

#[deprecated(note = "use mhgu_sdk::combat::hit::HitHooks::target")]
pub fn bind_strike_target(id: u32, select: StrikeTarget) -> bool {
    crate::combat::melee::bind_strike_target(id, select)
}

#[deprecated(note = "use mhgu_sdk::combat::hit::HitHooks::on_strike")]
pub fn bind_strike_contact(id: u32, callback: StrikeContact) -> bool {
    crate::combat::melee::bind_strike_contact(id, callback)
}

#[deprecated(note = "use mhgu_sdk::combat::hit::HitHooks::on_monster")]
pub fn bind_monster_strikes(id: u32, observer: &'static MonsterStrikes) -> bool {
    crate::combat::melee::bind_monster_strikes(id, observer)
}

#[deprecated(note = "use mhgu_sdk::combat::hit::HitPolicy::world or world_strike")]
pub fn bind_world_strike_power(id: u32, lookup: WorldStrikePower) -> bool {
    crate::combat::melee::bind_world_strike_power(id, lookup)
}

#[doc(hidden)]
#[deprecated(note = "use mhgu_sdk::combat::melee::publish_strike")]
pub unsafe fn publish_strike(api: &'static StrikeService) -> bool {
    unsafe { crate::combat::melee::publish_strike(api) }
}

/// # Safety
/// The actor must be a live GU hunter on the game thread.
#[deprecated(note = "use mhgu_sdk::combat::melee::hitstop_active")]
pub unsafe fn hitstop_active(actor: u32) -> bool {
    unsafe { crate::combat::melee::hitstop_active(actor) }
}

/// # Safety
/// The actor must be the live local hunter on the game thread.
#[deprecated(note = "use mhgu_sdk::combat::melee::extend_full_hitstop")]
pub unsafe fn extend_full_hitstop(actor: u32, frames: f32) -> f32 {
    unsafe { crate::combat::melee::extend_full_hitstop(actor, frames) }
}

/// # Safety
/// The actor must be the live local hunter on the game thread.
#[deprecated(note = "use mhgu_sdk::combat::melee::clear_hitstop")]
pub unsafe fn clear_hitstop(actor: u32) {
    unsafe { crate::combat::melee::clear_hitstop(actor) }
}

/// # Safety
/// Publish only at registry initialization on GU's game thread.
#[deprecated(note = "use mhgu_sdk::combat::melee::publish_deflection")]
pub unsafe fn publish_deflection(api: &'static DeflectionService) -> bool {
    unsafe { crate::combat::melee::publish_deflection(api) }
}

/// # Safety
/// The actor must be the live local hunter during its style controller tick.
#[deprecated(note = "use mhgu_sdk::combat::hit::take_deflection")]
pub unsafe fn take_deflection(actor: u32) -> bool {
    unsafe { crate::combat::melee::take_deflection(actor) }
}

/// # Safety
/// The caller selects a live weapon part (hand 0 or 1).
#[deprecated(note = "use mhgu_sdk::combat::melee::equipped_tip")]
pub unsafe fn equipped_tip(actor: u32, hand: usize, joint: u8) -> Option<f32> {
    unsafe { crate::combat::melee::equipped_tip(actor, hand, joint) }
}

/// # Safety
/// The registry publishes this resident service once on the game thread.
#[deprecated(note = "use mhgu_sdk::combat::melee::publish_contact")]
pub unsafe fn publish_contact(api: &'static ContactService) -> bool {
    unsafe { crate::combat::melee::publish_contact(api) }
}

/// # Safety
/// The callback must remain valid for the lifetime of the registered style.
#[deprecated(note = "use mhgu_sdk::combat::hit::HitHooks::on_contact")]
pub unsafe fn bind_contact(id: u32, callback: ContactCallback) -> bool {
    unsafe { crate::combat::melee::bind_contact(id, callback) }
}

/// # Safety
/// Publish on the game thread with a resident descriptor.
#[deprecated(note = "use mhgu_sdk::combat::melee::publish_impact")]
pub unsafe fn publish_impact(api: &'static ImpactService) -> bool {
    unsafe { crate::combat::melee::publish_impact(api) }
}

/// # Safety
/// Call immediately after submitting the local hunter's attack on hand 0 or 1.
#[deprecated(note = "use mhgu_sdk::combat::hit::HitPolicy::first_impact")]
pub unsafe fn first_impact(actor: u32, hand: usize, callback: BladeImpact) {
    unsafe { crate::combat::melee::first_impact(actor, hand, callback) }
}

#[doc(hidden)]
#[deprecated(note = "use mhgu_sdk::combat::melee::publish_part")]
pub unsafe fn publish_part(api: &'static PartService) -> bool {
    unsafe { crate::combat::melee::publish_part(api) }
}

#[deprecated(note = "use mhgu_sdk::combat::hit::HitHooks::on_part")]
pub fn bind_part_impact(id: u32, callback: PartImpact) -> bool {
    crate::combat::melee::bind_part_impact(id, callback)
}
