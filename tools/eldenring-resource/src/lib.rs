//! Offline, borrowed views of Elden Ring PC animation resources.
//! All file offsets are local to their containing resource. No game or GU runtime is needed.
#![forbid(unsafe_code)]

pub mod bnd4;
pub mod dcx;
pub mod hkx;
mod layout;
pub mod tae;

pub use layout::Raw;
