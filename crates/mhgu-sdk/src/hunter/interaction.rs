//! Game-thread registration for optional hunter interactions with field objects.
//! Providers stay resident. Each capability enables only its own native hooks.
use super::{carry, ground};
use crate::service;

#[doc(hidden)]
#[repr(C)]
pub struct Service {
    pub register_ground: extern "C" fn(&'static ground::Provider) -> bool,
    pub register_peer_carry: extern "C" fn(carry::PeerProvider) -> bool,
}

const SERVICE: service::Endpoint<Service> =
    service::Endpoint::new(c"mhgu::HunterInteractionV1", *b"HIN1");

/// Provide an extra surface during the hunter's ground pass.
/// The first valid sample wins and receives the resolution callback.
pub fn register_ground(provider: &'static ground::Provider) -> bool {
    unsafe { SERVICE.find_on_game_thread() }.is_some_and(|api| (api.register_ground)(provider))
}

/// Identify a remote field carry before GU chooses an inventory model.
/// Local and simulated hunters can use [carry::FieldCarry] without this callback.
pub fn register_peer_carry(provider: carry::PeerProvider) -> bool {
    unsafe { SERVICE.find_on_game_thread() }.is_some_and(|api| (api.register_peer_carry)(provider))
}

/// # Safety
/// Only the resident SDK can publish this table during game initialization.
#[doc(hidden)]
pub unsafe fn publish(api: &'static Service) -> bool {
    unsafe { SERVICE.publish(api) }
}
