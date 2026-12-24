//! Physical power adjustments for a registered hunter style.
use crate::service;

const SERVICE: service::Endpoint<Service> =
    service::Endpoint::new(c"mhgu::StylePhysicalPowerV1", *b"SPP1");
pub type Adjust = unsafe extern "C" fn(actor: u32, raw: i32) -> i32;

#[repr(u32)]
#[derive(Clone, Copy)]
pub enum Scope {
    BladeSlots,
    WeaponContacts,
}

#[repr(C)]
pub struct Rule {
    pub scope: Scope,
    pub adjust: Adjust,
}

#[doc(hidden)]
#[repr(C)]
pub struct Service(pub unsafe extern "C" fn(u32, *const Rule) -> bool);

/// # Safety
/// Called once by the registry during Forge initialization.
#[doc(hidden)]
pub unsafe fn publish(api: &'static Service) -> bool {
    unsafe { SERVICE.publish(api) }
}

/// # Safety
/// Call during style registration. The rule and its callback must remain loaded.
#[deprecated(note = "use combat::hit::HitHooks::physical")]
pub unsafe fn bind(id: u32, rule: &'static Rule) -> bool {
    unsafe { SERVICE.find_on_game_thread() }.is_some_and(|api| unsafe { (api.0)(id, rule) })
}
