//! Optional behavior supplied by a registered style.
use crate::service;

const SERVICE: service::Endpoint<Service> = service::Endpoint::new(c"mhgu::StyleRulesV4", *b"SRL4");

#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Deflection {
    KeepWindow,
    CloseWindow,
    Recoil,
}

/// A pure rule for a matched blade contact's effective hitzone multiplier.
/// GU's deflection exemptions still apply to `Recoil`.
pub type DeflectionPolicy = extern "C" fn(f32) -> Deflection;
/// Decide whether GU's shared action is waiting for this decoded motion to end.
pub type GroundMotion = extern "C" fn(slot: u16, phase: u8, motion: u32) -> bool;
/// Override status-screen skill applicability (`4D0788`): `> 0` applicable, `0` inapplicable, `< 0` defer to GU.
pub type SkillApplicable = extern "C" fn(skill: u32) -> i8;

#[repr(C)]
pub struct Rules {
    /// Half-angle in GU binary angle units for in-place blocks or a fallback
    /// when GU rejects a precise block. A shared GU guard action uses the
    /// fallback only with its guard flag set and below the native stamina threshold.
    /// Zero disables the custom cone.
    pub guard_half_angle: u16,
    pub ground_motion: Option<GroundMotion>,
    #[deprecated(note = "use combat::hit::HitHooks::deflection")]
    pub deflection: Option<DeflectionPolicy>,
    pub skill_applicable: Option<SkillApplicable>,
}

impl Rules {
    #[allow(deprecated)]
    pub const EMPTY: Self = Self {
        guard_half_angle: 0,
        ground_motion: None,
        deflection: None,
        skill_applicable: None,
    };
}

#[doc(hidden)]
#[repr(C)]
pub struct Service(pub unsafe extern "C" fn(u32, *const Rules) -> bool);

/// # Safety
/// Publish once from the registry on the Forge init thread.
#[doc(hidden)]
pub unsafe fn publish(api: &'static Service) -> bool {
    unsafe { SERVICE.publish(api) }
}

/// Attach a resident rule descriptor after registering the style.
pub fn bind(id: u32, rules: &'static Rules) -> bool {
    unsafe { SERVICE.find_on_game_thread() }.is_some_and(|api| unsafe { (api.0)(id, rules) })
}
