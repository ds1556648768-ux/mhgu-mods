//! Optional weapon-style service. The provider owns registrations and preferences.
pub use super::RegisterError;
use super::{Style, action::Attack};
use crate::service;
use core::{
    ffi::{CStr, c_char},
    marker::PhantomData,
    num::NonZeroU32,
};

const SERVICE: service::Endpoint<ServiceV4> =
    service::Endpoint::new(c"mhgu::StyleRegistryV4", *b"SRG4");

/// The process-lifetime style registry ABI.
#[doc(hidden)]
#[repr(C)]
pub struct ServiceV4 {
    pub register: unsafe extern "C" fn(*const Style, *const c_char, *const c_char) -> u32,
    pub selected: extern "C" fn(u32) -> u32,
    pub attack: unsafe extern "C" fn(u32, *const Attack) -> u32,
    pub take_guard: unsafe extern "C" fn(u32) -> u32,
}

/// # Safety
/// Provider only, on the serialized Forge init thread. NROs must remain loaded.
#[doc(hidden)]
pub unsafe fn publish(api: &'static ServiceV4) -> bool {
    unsafe { SERVICE.publish(api) }
}

// Forge can initialize content before the registry. The first such NRO hosts
// the process-wide queue and owns its allocation until startup completes.
service::startup_queue!(
    SERVICE,
    c"mhgu::StyleStartupV4",
    b"SSI4",
    "Run a content NRO's complete setup once the registry and its hooks are ready.\nCall once from the weapon's serialized Forge entry point.",
    "# Safety\nProvider only. Call after installing every runtime service on the init thread."
);

/// A handle to the published registry, restricted to GU's initialized game thread.
pub struct StyleRegistry(&'static ServiceV4, PhantomData<*const ()>);

impl StyleRegistry {
    pub fn current() -> Option<Self> {
        Some(Self(
            unsafe { SERVICE.find_on_game_thread() }?,
            PhantomData,
        ))
    }

    /// Register a process-lifetime definition with UTF-8 labels.
    pub fn register(
        &self,
        style: &'static Style,
        name: &'static CStr,
        details: &'static CStr,
    ) -> Result<(), RegisterError> {
        match unsafe { (self.0.register)(style, name.as_ptr(), details.as_ptr()) } {
            0 => Ok(()),
            2 => Err(RegisterError::Conflict),
            _ => Err(RegisterError::Invalid),
        }
    }

    /// The player's selection. Use hunter::party::Member::style for a specific actor.
    pub fn selected(&self, weapon: u8) -> Option<u32> {
        NonZeroU32::new((self.0.selected)(weapon.into())).map(NonZeroU32::get)
    }
}

pub(super) unsafe fn submit_attack(actor: u32, attack: &Attack) -> bool {
    StyleRegistry::current()
        .is_some_and(|registry| unsafe { (registry.0.attack)(actor, attack) != 0 })
}

pub(super) unsafe fn take_guard(actor: u32) -> u32 {
    StyleRegistry::current().map_or(0, |registry| unsafe { (registry.0.take_guard)(actor) })
}

pub fn selected(weapon: u8) -> Option<u32> {
    StyleRegistry::current()?.selected(weapon)
}
