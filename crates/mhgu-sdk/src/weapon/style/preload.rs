//! Resource preparation for each controlled hunter's selected style.
use crate::service;

const SERVICE: service::Endpoint<Service> =
    service::Endpoint::new(c"mhgu::StylePreloadV1", *b"SPL1");

pub type Prepare = unsafe extern "C" fn(actor: u32);

#[doc(hidden)]
#[repr(C)]
pub struct Service(pub unsafe extern "C" fn(u32, Prepare) -> bool);

/// # Safety
/// Publish once from the registry during Forge initialization.
#[doc(hidden)]
pub unsafe fn publish(api: &'static Service) -> bool {
    unsafe { SERVICE.publish(api) }
}

/// Register a callback to prepare resources after native hunt setup. Queue
/// presentation resources so this callback only waits for gameplay data.
/// GU may initialize several hunters with the same style and may reinitialize one.
/// # Safety
/// Call during style registration. The callback must remain loaded.
pub unsafe fn bind(id: u32, prepare: Prepare) -> bool {
    unsafe { SERVICE.find_on_game_thread() }.is_some_and(|api| unsafe { (api.0)(id, prepare) })
}
