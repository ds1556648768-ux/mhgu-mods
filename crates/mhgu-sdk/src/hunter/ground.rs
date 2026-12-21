//! Optional moving support for the quest hunter's normal ground pass.
//! No general ray, projectile, monster or camera queries are changed.
use super::Hunter;
use crate::service;

#[derive(Clone, Copy)]
#[repr(C)]
pub struct Sample {
    /// Translate before the ray, independently of where the next step lands.
    pub displacement: [f32; 3],
    /// Set to true for an additional surface above the stage.
    pub contact: bool,
    pub height: f32,
    pub normal: [f32; 3],
    /// Follow downward motion beyond GU's automatic snap distance.
    pub follow: bool,
}

impl Sample {
    pub const EMPTY: Self = Self {
        displacement: [0.; 3],
        contact: false,
        height: 0.,
        normal: [0., 1., 0.],
        follow: false,
    };
}

#[repr(C)]
pub struct Provider {
    /// Return false to leave this hunter's pass entirely to GU. The second
    /// argument is GU's airborne locomotion state (2E846C).
    pub sample: extern "C" fn(&Hunter<'_>, bool, &mut Sample) -> bool,
    /// Called only for the chosen provider. True if GU accepted the sample
    /// in place of the underlying terrain.
    pub resolved: extern "C" fn(&Hunter<'_>, bool),
}

#[doc(hidden)]
#[repr(C)]
pub struct Service(pub extern "C" fn(&'static Provider) -> bool);
const SERVICE: service::Endpoint<Service> =
    service::Endpoint::new(c"mhgu::HunterGroundV1", *b"HGR1");

/// # Safety
/// Only the resident SDK can publish the service during game initialization.
#[doc(hidden)]
pub unsafe fn publish(service: &'static Service) -> bool {
    unsafe { SERVICE.publish(service) }
}

/// First matching provider wins. Keep gameplay rules in the provider.
pub fn register(provider: &'static Provider) -> bool {
    unsafe { SERVICE.find_on_game_thread() }.is_some_and(|s| (s.0)(provider))
}
