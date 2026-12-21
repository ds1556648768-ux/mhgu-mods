//! A style's response to an incoming guardable hit and GU's confirmed recoil.

#[derive(Default)]
#[repr(C)]
pub struct GuardResult {
    /// Invulnerability to grant when GU confirms the block, in motion frames.
    pub invulnerability: f32,
    /// Native recoil tier. Tier zero prevents chip damage.
    pub recoil: u32,
    /// Minimum effective power for sharpness loss on ordinary hits, or
    /// [`Self::NO_SHARPNESS_COST`] to waive the cost for every accepted hit.
    pub sharpness_power: u32,
    /// Called once for each settled in-place block while its action is active.
    pub on_block: Option<unsafe extern "C" fn(u32)>,
}

impl GuardResult {
    /// Waive sharpness loss on a precise block, including Guard Up hits.
    pub const NO_SHARPNESS_COST: u32 = 0x8000_0000;
}

#[repr(u32)]
pub enum Decision {
    Native,
    Reject,
    Precise,
    /// Block in the registered style's active action without GU recoil or costs.
    InPlace,
}

/// Fill the result for a precise or in-place block.
/// For in-place blocks the policy can be queried during both collision and
/// damage settlement. Use `GuardResult::on_block` to record a confirmed hit.
pub type Policy = unsafe extern "C" fn(u32, *mut GuardResult) -> Decision;

#[cfg(all(target_arch = "arm", target_endian = "little"))]
mod sharpness {
    use crate::service;
    const SERVICE: service::Endpoint<SharpnessService> =
        service::Endpoint::new(c"mhgu::SharpnessPolicyV1", *b"SHP1");

    /// Return true to waive this GU sharpness loss for the selected style.
    pub type SharpnessPolicy = unsafe extern "C" fn(u32) -> bool;

    #[doc(hidden)]
    #[repr(transparent)]
    pub struct SharpnessService(pub extern "C" fn(u32, SharpnessPolicy) -> bool);

    /// # Safety
    /// Publish during registry initialization on the game thread.
    pub unsafe fn publish_sharpness(api: &'static SharpnessService) -> bool {
        unsafe { SERVICE.publish(api) }
    }

    pub fn bind_sharpness(style: u32, policy: SharpnessPolicy) -> bool {
        unsafe { SERVICE.find_on_game_thread() }.is_some_and(|api| (api.0)(style, policy))
    }
}

#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub use sharpness::{SharpnessPolicy, SharpnessService, bind_sharpness, publish_sharpness};

pub enum Contact {
    Other,
    Monster,
}

/// Whether GU's current incoming hit names a monster (2F643C).
///
/// # Safety
/// Call on the game thread while GU still holds the controlled hunter's incoming hit record.
pub unsafe fn is_monster_contact(actor: u32) -> bool {
    unsafe { ((actor + 12826) as *const u16).read() != 0xffff }
}

/// Consume the precise block confirmed by GU's recoil transition.
///
/// # Safety
/// The actor must be the live controlled hunter during the style controller callback.
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub unsafe fn take(actor: u32) -> Option<Contact> {
    contact(unsafe { super::registry::take_guard(actor) })
}

#[cfg(all(target_arch = "arm", target_endian = "little"))]
const FOLLOWUP_SERVICE: crate::service::Endpoint<FollowupService> =
    crate::service::Endpoint::new(c"mhgu::GuardFollowupV1", *b"GFU1");

#[cfg(all(target_arch = "arm", target_endian = "little"))]
#[doc(hidden)]
#[repr(transparent)]
pub struct FollowupService(pub unsafe extern "C" fn(u32) -> u32);

#[cfg(all(target_arch = "arm", target_endian = "little"))]
#[doc(hidden)]
pub unsafe fn publish_followup(api: &'static FollowupService) -> bool {
    unsafe { FOLLOWUP_SERVICE.publish(api) }
}

/// Consume a confirmed block before playing a style-owned follow-up pose.
/// # Safety
/// Call for the live controlled hunter during its style controller update.
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub unsafe fn take_for_followup(actor: u32) -> Option<Contact> {
    unsafe {
        match FOLLOWUP_SERVICE.find() {
            Some(api) => contact((api.0)(actor)),
            None => take(actor),
        }
    }
}

#[cfg(all(target_arch = "arm", target_endian = "little"))]
fn contact(code: u32) -> Option<Contact> {
    match code {
        1 => Some(Contact::Other),
        2 => Some(Contact::Monster),
        _ => None,
    }
}

#[cfg(all(target_arch = "arm", target_endian = "little"))]
mod impact {
    use crate::service;
    const SERVICE: service::Endpoint<Impact> =
        service::Endpoint::new(c"mhgu::GuardImpactV1", *b"GIP1");
    #[doc(hidden)]
    #[repr(C)]
    pub struct Impact(pub unsafe extern "C" fn(u32, *mut [f32; 3]) -> bool);

    /// # Safety
    /// Only the registry may publish this service during game-thread initialization.
    pub unsafe fn publish_impact(api: &'static Impact) -> bool {
        unsafe { SERVICE.publish(api) }
    }
    /// # Safety
    /// Call inside the policy for the hunter currently resolving a guard.
    pub unsafe fn impact_position(actor: u32) -> Option<[f32; 3]> {
        let api = unsafe { SERVICE.find() }?;
        let mut position = [0.; 3];
        unsafe { (api.0)(actor, &mut position) }.then_some(position)
    }
}
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub use impact::{Impact, impact_position, publish_impact};

#[cfg(all(target_arch = "arm", target_endian = "little"))]
mod stance {
    use crate::service;
    const SERVICE: service::Endpoint<StanceService> =
        service::Endpoint::new(c"mhgu::GuardStanceV2", *b"GST2");

    /// Which parts of the native guard feedback the callback supplied.
    /// Each false field leaves that part of GU's presentation intact.
    #[repr(C)]
    #[derive(Default)]
    pub struct Feedback {
        pub effect: bool,
        pub sound: bool,
    }

    /// Called at GU's guard effect dispatch with the defender, world contact
    /// point and yaw toward the incoming attack.
    pub type GuardFeedback = unsafe extern "C" fn(u32, &[f32; 3], u16) -> Feedback;

    #[repr(C)]
    pub struct Stance {
        /// Ordinary guard cone in GU angle units. Zero disables the stance.
        pub half_angle: u16,
        /// Optional presentation for both ordinary and in-place blocks.
        pub feedback: Option<GuardFeedback>,
    }

    #[doc(hidden)]
    #[repr(transparent)]
    pub struct StanceService(pub extern "C" fn(u32, &'static Stance) -> bool);

    /// Configure an extension weapon's guard. Ordinary recoil and costs remain native.
    pub fn bind_stance(style: u32, stance: &'static Stance) -> bool {
        unsafe { SERVICE.find_on_game_thread() }.is_some_and(|api| (api.0)(style, stance))
    }
    /// # Safety
    /// Publish on the game thread during registry initialization.
    #[doc(hidden)]
    pub unsafe fn publish_stance(api: &'static StanceService) -> bool {
        unsafe { SERVICE.publish(api) }
    }
}
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub use stance::{Feedback, GuardFeedback, Stance, StanceService, bind_stance, publish_stance};

#[cfg(all(target_arch = "arm", target_endian = "little"))]
mod private_entry {
    use crate::service;

    const SERVICE: service::Endpoint<PrivateGuardEntry> =
        service::Endpoint::new(c"mhgu::PrivateGuardEntryV1", *b"PGE1");

    #[doc(hidden)]
    #[repr(transparent)]
    pub struct PrivateGuardEntry(pub extern "C" fn(u32) -> bool);

    /// Reserve transitions from private actions to the ordinary guard stance
    /// for this style's controller. Native guard reactions are handled separately.
    pub fn own_private_guard_entry(style: u32) -> bool {
        unsafe { SERVICE.find_on_game_thread() }.is_some_and(|api| (api.0)(style))
    }

    /// # Safety
    /// Publish on the game thread during registry initialization.
    #[doc(hidden)]
    pub unsafe fn publish_private_guard_entry(api: &'static PrivateGuardEntry) -> bool {
        unsafe { SERVICE.publish(api) }
    }
}
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub use private_entry::{PrivateGuardEntry, own_private_guard_entry, publish_private_guard_entry};

#[cfg(all(target_arch = "arm", target_endian = "little"))]
mod in_place {
    use crate::service;

    const SERVICE: service::Endpoint<InPlaceService> =
        service::Endpoint::new(c"mhgu::InPlaceGuardV1", *b"IPG1");

    #[repr(C)]
    pub struct InPlaceGuard {
        /// Zero leaves this action to the existing guard policy.
        pub half_angle: u16,
        /// Called on settlement with the absolute angle from the hunter's front,
        /// effective GU guard power and incoming damage. Returns chip damage.
        pub settle: unsafe extern "C" fn(u32, u16, u32, i32) -> i32,
    }

    pub type InPlacePolicy = unsafe extern "C" fn(u32) -> *const InPlaceGuard;

    #[doc(hidden)]
    #[repr(transparent)]
    pub struct InPlaceService(pub extern "C" fn(u32, InPlacePolicy) -> bool);

    /// Register a private stance that owns its recoil, chip damage and costs.
    /// The policy returns null or a static configuration for the current action.
    /// GU still applies its attack exclusions and Guard Up requirements.
    pub fn bind_in_place(style: u32, policy: InPlacePolicy) -> bool {
        unsafe { SERVICE.find_on_game_thread() }.is_some_and(|api| (api.0)(style, policy))
    }

    /// # Safety
    /// Publish on the game thread during registry initialization.
    #[doc(hidden)]
    pub unsafe fn publish_in_place(api: &'static InPlaceService) -> bool {
        unsafe { SERVICE.publish(api) }
    }
}
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub use in_place::{InPlaceGuard, InPlacePolicy, InPlaceService, bind_in_place, publish_in_place};
