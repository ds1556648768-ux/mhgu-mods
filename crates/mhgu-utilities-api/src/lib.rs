//! Optional client bindings for `mhgu-utilities`.
//!
//! Value types and ABI layouts are available on all targets; runtime MT type-table
//! registration bindings are enabled on Switch ARM32 (`arm`, little-endian).
#![no_std]

extern crate alloc;

pub mod damage_numbers;
