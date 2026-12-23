//! Engine bindings for MHGU 1.4 (Switch ARM32). Value types also work in host tools.
#![no_std]

extern crate alloc;

pub mod amulet;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub mod archive;
pub mod armor;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub mod character;
pub mod combat;
pub mod entity;
pub mod equipment;
#[doc(hidden)]
#[allow(deprecated)]
pub use equipment::legacy::{equipment_effect, equipment_trait};
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub mod gather;
pub mod geometry;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub mod hunter;
pub mod item;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
mod memory;
pub mod monster;
pub mod motion;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub mod particle;
pub mod quest;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub(crate) mod resource;
pub mod scene;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
#[doc(hidden)]
pub mod service;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub mod sound;
pub mod stage;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub mod sync;
pub mod weapon;
