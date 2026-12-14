//! Deprecated compatibility shim; use [`crate::archive`].

pub use crate::archive::{Route, Service};

/// Register a directory route on the game thread before its first resource load.
#[deprecated(note = "use mhgu_sdk::archive::bind")]
pub fn bind(route: Route) -> bool {
    crate::archive::bind(route)
}

/// # Safety
/// Publish once during SDK initialization on the game thread.
#[doc(hidden)]
#[deprecated(note = "use mhgu_sdk::archive::publish")]
pub unsafe fn publish(api: &'static Service) -> bool {
    unsafe { crate::archive::publish(api) }
}
