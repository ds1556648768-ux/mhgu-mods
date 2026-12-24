#![allow(deprecated)]
//! Deprecated compatibility shim; use [`crate::combat::hitstop`].

pub use crate::combat::hitstop::{Mode, Response, Rule};
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub use crate::combat::hitstop::Service;

#[deprecated(note = "use mhgu_sdk::combat::hitstop::exact_frames")]
pub const fn exact_frames(frames: u8) -> u8 {
    crate::combat::hitstop::exact_frames(frames)
}

#[deprecated(note = "use mhgu_sdk::combat::hitstop::profiled_frames")]
pub const fn profiled_frames(frames: u8) -> u8 {
    crate::combat::hitstop::profiled_frames(frames)
}

#[doc(hidden)]
#[deprecated(note = "use mhgu_sdk::combat::hitstop::is_profiled")]
pub const fn is_profiled(value: u8) -> bool {
    crate::combat::hitstop::is_profiled(value)
}

#[doc(hidden)]
#[deprecated(note = "use mhgu_sdk::combat::hitstop::frames")]
pub const fn frames(value: u8) -> Option<f32> {
    crate::combat::hitstop::frames(value)
}

#[doc(hidden)]
#[deprecated(note = "use mhgu_sdk::combat::hitstop::native_factor")]
pub const fn native_factor(value: u8) -> u8 {
    crate::combat::hitstop::native_factor(value)
}

#[cfg(all(target_arch = "arm", target_endian = "little"))]
#[deprecated(note = "use mhgu_sdk::combat::hit::HitHooks::hitstop")]
pub fn bind(style: u32, rule: Rule) -> bool {
    crate::combat::hitstop::bind(style, rule)
}

#[cfg(all(target_arch = "arm", target_endian = "little"))]
#[doc(hidden)]
#[deprecated(note = "use mhgu_sdk::combat::hitstop::contact_value")]
pub unsafe fn contact_value(value: u8) -> u8 {
    unsafe { crate::combat::hitstop::contact_value(value) }
}

#[cfg(all(target_arch = "arm", target_endian = "little"))]
#[doc(hidden)]
#[deprecated(note = "use mhgu_sdk::combat::hitstop::publish")]
pub unsafe fn publish(api: &'static Service) -> bool {
    unsafe { crate::combat::hitstop::publish(api) }
}
