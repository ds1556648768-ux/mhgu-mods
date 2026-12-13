//! Engine bindings for MHGU 1.4 (Switch ARM32). Value types also work in host tools.
#![no_std]

extern crate alloc;

pub mod amulet;
pub mod armor;
pub mod combat;
pub mod entity;
pub mod equipment_effect;
pub mod equipment_trait;
pub mod geometry;
pub mod item;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
mod memory;
pub mod monster;
pub mod motion;
pub mod quest;
pub mod scene;
pub mod stage;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
#[doc(hidden)]
pub mod service;
pub mod weapon;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub mod sync;
