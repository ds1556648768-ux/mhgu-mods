//! Custom hunter styles. ID zero always means GU's equipped native style.
pub mod action;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
#[deprecated(note = "use mhgu_sdk::archive")]
pub mod archive;
pub mod guard;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub mod feedback;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub mod hud;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
#[deprecated(note = "use mhgu_sdk::hunter")]
pub mod hunter;

#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub mod input;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub mod movement;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub mod part_motion;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
#[deprecated(note = "use mhgu_sdk::particle")]
pub mod particle;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub mod physical;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub mod preload;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub mod remote;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub mod rules;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
#[deprecated(note = "use mhgu_sdk::sound")]
pub mod sound;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub mod world_contact;

/// Return this from a motion callback to let GU handle the request.
pub const PASS: u32 = u32::MAX;

/// Return this from an action request callback to accept the native weapon slot.
pub const NATIVE_ACTION: u32 = u32::MAX - 1;

/// Receives the hunter being animated and either the decimal request (encode) or the
/// packed bank/slot (decode). The actor is borrowed only for this call.
/// An encoder can return [`action::NO_MOTION`] to reject an owned motion
/// request. [`PASS`] lets GU resolve the request normally.
pub type Motion = unsafe extern "C" fn(u32, u32) -> u32;

/// GU's command banks, after bindings, combination buffering and weapon mapping.
/// Command IDs are the arguments to 285E2C (common) and 285E78 (weapon).
#[repr(C)]
pub struct Input {
    pub common: [u32; 4],
    pub weapon: [u32; 4],
    pub stick_angle: u16,
    pub stick_strength: i16,
    /// Extra right shoulder, resolved by GU's binding query (65FA04).
    pub auxiliary_pressed: u32,
}
impl Input {
    pub fn command(&self, id: u8) -> bool {
        self.common[usize::from(id / 32)] & (1 << (id % 32)) != 0
    }
    pub fn weapon_command(&self, id: u8) -> bool {
        self.weapon[usize::from(id / 32)] & (1 << (id % 32)) != 0
    }
}

/// An action route already accepted by GU's input and movement controllers.
#[repr(C)]
pub struct ActionRequest {
    pub group: u16,
    pub slot: u16,
    pub flags: u16,
    pub draw_route: bool,
}

/// Return a registered style move ID (0–255), NATIVE_ACTION to accept a stock
/// weapon request, or PASS to decline. A declined draw route stays with GU.
pub type Request = unsafe extern "C" fn(u32, *const ActionRequest) -> u32;

/// Immutable process-lifetime descriptor. Custom IDs are global and range from 10 to 65535.
/// `weapon` uses GU's equipment byte.
#[repr(C)]
pub struct Style {
    pub id: u32,
    pub weapon: u32,
    pub encode: Option<Motion>,
    pub decode: Option<Motion>,
    /// Use a neutral native style index. With a controller, own weapon-specific
    /// evade input even when GU routes it through the common action group.
    pub independent: bool,
    pub art_slots: u8,
    /// Equipment-selected member of a controller group. Passive styles may omit it.
    #[cfg(all(target_arch = "arm", target_endian = "little"))]
    pub controls: Option<&'static super::controller::HunterController>,
    pub request: Option<Request>,
    pub actions: action::Actions,
    pub guard: Option<guard::Policy>,
    pub commands: Option<action::command::Bind>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum RegisterError {
    Invalid,
    Conflict,
}

#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub mod registry;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub mod manual;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
#[doc(hidden)]
pub use registry::{ServiceV4, publish};
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub use registry::{StyleRegistry, selected};
