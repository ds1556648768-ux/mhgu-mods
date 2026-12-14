//! Private archives registered with GU's resource loader.

use crate::service;
use core::ffi::CStr;

const SERVICE: service::Endpoint<Service> =
    service::Endpoint::new(c"mhgu::ResourceArchiveV1", *b"ARV1");

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(C)]
pub struct Route {
    /// A directory component in a resource's logical path.
    pub namespace: &'static CStr,
    /// GU archive path without an extension.
    pub archive: &'static CStr,
    /// Optional archive that must be loaded first.
    pub dependency: Option<&'static CStr>,
}

#[doc(hidden)]
#[repr(C)]
pub struct Service(pub unsafe extern "C" fn(*const Route) -> bool);

/// Register a directory route on the game thread before its first resource load.
pub fn bind(route: Route) -> bool {
    unsafe { SERVICE.find_on_game_thread() }.is_some_and(|api| unsafe { (api.0)(&route) })
}

/// # Safety
/// Publish once during SDK initialization on the game thread.
#[doc(hidden)]
pub unsafe fn publish(api: &'static Service) -> bool {
    unsafe { SERVICE.publish(api) }
}
