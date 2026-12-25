//! em155 host bindings. No original attack sample is currently qualified.
//! No entry point, species registration, quest, selector, or install path.
#![cfg_attr(not(feature = "build-input"), no_std)]

#[cfg(all(feature = "actor-edge", target_arch = "arm", target_endian = "little"))]
extern crate alloc;
#[cfg(all(feature="actor-edge",target_arch="arm",target_endian="little"))]
pub(crate) use mhgu_sdk::service;

// Historical em148 contact samples were removed from the em155 runtime path.

/// A GU native attached contact is scoped to the actual runtime owner object.
#[cfg(all(feature = "actor-edge", target_arch = "arm", target_endian = "little"))]
pub struct OwnedBodyContact {
    actor: u32,
    spawn: mhgu_sdk::entity::MonsterSpawn,
    attempt: core::num::NonZeroU64,
    handle: u32,
    solo:bool,
}

#[cfg(all(feature = "actor-edge", target_arch = "arm", target_endian = "little"))]
impl OwnedBodyContact {
    /// Cancel only through the same actor's live context; do not retire the
    /// other golden Deviljho's contact on interruption or removal.
    pub fn cancel_if_owner(&self, ctx: &mhgu_sdk::monster::context::MonsterContext<'_>) -> bool {
        let owner=if self.solo{crate::short_lane_trial::admitted_attempt(ctx)}
            else{crate::pair_spawn_host::admitted_attempt(ctx)};
        if ctx.actor_address() != self.actor || ctx.spawn() != self.spawn || owner!=Some(self.attempt) {
            return false;
        }
        #[cfg(feature="source-main")] crate::world_net44::cancel(ctx,self.handle);
        #[cfg(not(feature="source-main"))] crate::ds_sdk::world::cancel_world_attack(ctx,self.handle);
        true
    }
}

// Offline worktree integration. No runtime event source is registered.
pub mod pair_inputs;
pub mod emc_link;
pub mod controller_route;
pub mod target_action;
pub mod source_meter;
pub mod source_rage;
pub mod directional;
pub mod ordinary_branch;
pub mod sector_query;
pub mod source_random;
pub mod m48_flight;

#[cfg(all(feature = "actor-edge", target_arch = "arm", target_endian = "little"))]
pub mod pair_spawn_host;

#[cfg(all(feature = "actor-edge", target_arch = "arm", target_endian = "little"))]
pub mod emc_target;

#[cfg(all(feature = "actor-edge", target_arch = "arm", target_endian = "little"))]
pub mod native_motion;
#[cfg(all(feature="source-main",target_arch="arm",target_endian="little"))] pub(crate) mod common_ground20;
#[cfg(all(feature="actor-edge",target_arch="arm",target_endian="little"))]
#[path="run_profile13.rs"] pub(crate) mod run_profile;
#[cfg(all(feature="source-main",target_arch="arm",target_endian="little"))]
#[path="world_contact/world_contact.rs"] pub mod world_contact;
#[cfg(all(feature="source-main",target_arch="arm",target_endian="little"))] pub mod world_net44;
#[cfg(all(feature="source-main",target_arch="arm",target_endian="little"))]
pub mod fan55917;

#[cfg(all(feature = "actor-edge", target_arch = "arm", target_endian = "little"))]
pub mod short_lane_trial;

#[cfg(all(feature = "actor-edge", target_arch = "arm", target_endian = "little"))]
#[path="../local/dongshu-Frontier-SDK/src/mod.rs"] mod ds_sdk;

#[cfg(all(feature = "actor-edge", target_arch = "arm", target_endian = "little"))]
pub mod species {
    include!("../build/t126-inputs/em155-species/linked/em043_11.bindings.rs");
    #[cfg(feature="native43")]
    include!("../build/t126-inputs/em155-species/native43/bindings.rs");

    #[cfg(not(feature="native43"))]
    pub const ACTIVE_BODY_ROWS:&[(u8,u16,u32)]=BODY_ROWS;

    // Original action keys and SDT identities stay in Frontier space.
    // Translate only at the GU playback, attachment and observer boundary.
    pub const fn motion(clip:u16)->u16 {
        #[cfg(feature="native43")]
        { FRONTIER_BANK | clip }
        #[cfg(not(feature="native43"))]
        { clip }
    }
    pub const fn joint(id:u16)->u16 {
        #[cfg(feature="native43")]
        { FRONTIER_JOINT[id as usize] as u16 }
        #[cfg(not(feature="native43"))]
        { id }
    }
    pub const fn attack(row:u16)->u16 {
        #[cfg(feature="native43")]
        { FRONTIER_ROW[row as usize] }
        #[cfg(not(feature="native43"))]
        { row }
    }
    #[cfg(feature="native43")]
    pub const CONTACT_MOTION:[u8;32]=if cfg!(feature="source-main"){crate::run_profile::RUN_MOTION}else{NATIVE43_MOTION_SHA};
    #[cfg(not(feature="native43"))]
    pub const CONTACT_MOTION:[u8;32]=crate::native_motion::range_contact_batch::MOTION_SHA;

}
