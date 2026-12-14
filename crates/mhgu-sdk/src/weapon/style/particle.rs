//! Deprecated compatibility shim; use [`crate::particle`], [`crate::character::Character`], and [`crate::hunter`].

use crate::character::Character;

pub use crate::particle::{
    Anchor, Bank, DrawModel, ModelRenderer, ModelService, OnRelease, ParticleObservers,
    ReleaseService, TrackedUnits,
};

#[doc(hidden)]
#[deprecated(note = "use mhgu_sdk::particle::publish_release")]
pub unsafe fn publish_release(api: &'static ReleaseService) -> bool {
    unsafe { crate::particle::publish_release(api) }
}

#[deprecated(note = "use mhgu_sdk::particle::on_release")]
pub fn on_release(style: u32, released: OnRelease) -> bool {
    crate::particle::on_release(style, released)
}

#[doc(hidden)]
#[deprecated(note = "use mhgu_sdk::particle::publish_observers")]
pub unsafe fn publish_observers(service: &'static ParticleObservers) -> bool {
    unsafe { crate::particle::publish_observers(service) }
}

#[deprecated(note = "use mhgu_sdk::particle::observe_release")]
pub fn observe_release(callback: OnRelease) -> bool {
    crate::particle::observe_release(callback)
}

#[doc(hidden)]
#[deprecated(note = "use mhgu_sdk::particle::publish_model")]
pub unsafe fn publish_model(api: &'static ModelService) -> bool {
    unsafe { crate::particle::publish_model(api) }
}

#[deprecated(note = "use mhgu_sdk::particle::bind_model")]
pub fn bind_model(renderer: &'static ModelRenderer) -> bool {
    crate::particle::bind_model(renderer)
}

/// # Safety
/// The caller must remove the handle on native release and before stopping it.
#[deprecated(note = "use mhgu_sdk::particle::stop_unit")]
pub unsafe fn stop_unit(unit: u32) {
    unsafe { crate::particle::stop_unit(unit) }
}

/// # Safety
/// Call on the game thread for a live unit emitted with a world anchor by `Bank`.
#[deprecated(note = "use mhgu_sdk::particle::move_world_unit")]
pub unsafe fn move_world_unit(unit: u32, position: [f32; 3]) {
    unsafe { crate::particle::move_world_unit(unit, position) }
}

/// # Safety
/// The unit must meet the game-thread and live-handle requirements of `move_world_unit`.
#[deprecated(note = "use mhgu_sdk::particle::pose_world_unit")]
pub unsafe fn pose_world_unit(unit: u32, position: [f32; 3], angles: [u16; 3]) {
    unsafe { crate::particle::pose_world_unit(unit, position, angles) }
}

/// # Safety
/// The actor must be a live GU hunter on the game thread.
#[deprecated(note = "use mhgu_sdk::hunter::world_offset or Character::model_world_offset")]
pub unsafe fn world_offset(actor: u32, offset: [f32; 3]) -> ([f32; 3], u16) {
    unsafe { crate::hunter::world_offset(actor, offset) }
}

#[deprecated(note = "use mhgu_sdk::particle::transform_offset")]
pub fn transform_offset(m: &[f32; 16], offset: [f32; 3]) -> [f32; 3] {
    crate::particle::transform_offset(m, offset)
}

/// # Safety
/// The actor must be a live GU hunter or monster on the game thread.
#[deprecated(note = "use Character::from_raw(actor).and_then(Character::particle_parent)")]
pub unsafe fn parent(actor: u32) -> Option<u32> {
    unsafe { Character::from_raw(actor) }?.particle_parent()
}

/// # Safety
/// The actor must be a live quest hunter on the game thread.
#[deprecated(note = "use mhgu_sdk::hunter::weapon_parent or Hunter::weapon_parent")]
pub unsafe fn weapon_parent(actor: u32) -> Option<u32> {
    unsafe { crate::hunter::weapon_parent(actor) }
}

/// # Safety
/// Use the live definition supplied to the `ModelRenderer` callback.
#[deprecated(note = "use mhgu_sdk::particle::model_path_starts_with")]
pub unsafe fn model_path_starts_with(params: u32, prefix: &[u8]) -> bool {
    unsafe { crate::particle::model_path_starts_with(params, prefix) }
}

/// # Safety
/// Call only on the game's particle thread.
#[deprecated(note = "use mhgu_sdk::particle::random_u32")]
pub unsafe fn random_u32() -> u32 {
    unsafe { crate::particle::random_u32() }
}

/// # Safety
/// The actor must be a live GU character. The returned matrix is borrowed for the call.
#[deprecated(note = "use Character::direct_joint_matrix_addr")]
pub unsafe fn joint_matrix(actor: u32, joint: u32) -> Option<u32> {
    unsafe { Character::from_raw(actor) }?.direct_joint_matrix_addr(joint)
}

/// # Safety
/// The actor must be a live GU character with its model initialized.
#[deprecated(note = "use Character::direct_joint_position")]
pub unsafe fn joint_position(actor: u32, joint: u32) -> Option<[f32; 3]> {
    unsafe { Character::from_raw(actor) }?.direct_joint_position(joint)
}

/// # Safety
/// Call with a live quest hunter on the game thread.
#[deprecated(note = "use mhgu_sdk::hunter::weapon_joint_pose or Hunter::weapon_joint_pose")]
pub unsafe fn weapon_joint_pose(actor: u32, joint: u8) -> Option<[f32; 16]> {
    unsafe { crate::hunter::weapon_joint_pose(actor, joint) }
}

/// # Safety
/// The actor must be a live GU character on the game thread.
#[deprecated(note = "use Character::ground_heights")]
pub unsafe fn ground_heights(actor: u32, position: [f32; 3]) -> Option<(f32, Option<f32>)> {
    unsafe { Character::from_raw(actor) }?.ground_heights(position)
}

/// # Safety
/// The actor must be a live GU character in the current scene.
#[deprecated(note = "use Character::ground_heights_with_tolerance")]
pub unsafe fn ground_heights_with_tolerance(
    actor: u32,
    position: [f32; 3],
    depth: f32,
) -> Option<(f32, Option<f32>)> {
    unsafe { Character::from_raw(actor) }?.ground_heights_with_tolerance(position, depth)
}
