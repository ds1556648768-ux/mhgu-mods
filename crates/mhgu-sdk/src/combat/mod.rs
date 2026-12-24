//! Combat objects shared by different kinds of owners.

/// Retail blade flags (`162891C[0]`) for weapon damage, element/status, and affinity.
pub const WEAPON_MODIFIERS: u32 = 7;

#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub mod collision;
pub mod damage;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub mod hit;
pub mod hitstop;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub mod melee;
