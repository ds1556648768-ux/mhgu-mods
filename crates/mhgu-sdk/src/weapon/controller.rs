//! Per-hunter control. Equipment and independent modes compete for one update
//! callback. Compose shared behavior inside that callback, not as a second owner.
pub use super::style::registry::when_ready;
use super::style::{Input, input};
use crate::service;

const SERVICE: service::Endpoint<Service> =
    service::Endpoint::new(c"mhgu::ControllerManagerV1", *b"HCM1");

/// End a mode. If its slot is still current the manager restores the next owner.
pub const FINISH: u32 = u32::MAX - 2;
/// Re-enter a mode's reserved slot after allowing a native transition.
pub const RETURN_TO_SLOT: u32 = u32::MAX - 3;

#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExitReason {
    Finished,
    Rejected,
    Interrupted,
    AreaChanged,
    Fainted,
    /// The hunter is no longer safe to dereference. Use the address only as a key.
    Retired,
    Replaced,
    Ineligible,
}

#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupEvent {
    Enter,
    Suspend,
    Resume,
    Exit,
}

/// Check the local environment, including while a member is suspended.
pub type Matches = unsafe extern "C" fn(actor: u32) -> bool;
/// Optional automatic selection. Return a member ID and set its entry value,
/// or zero to decline. An explicit start does not require a selector.
pub type Select = unsafe extern "C" fn(actor: u32, value: &mut u16) -> u32;
/// Group notifications do not repeat when switching members. On exit the
/// hunter may be retired. Do not read hunter memory from the exit notification.
pub type Notify = unsafe extern "C" fn(actor: u32, event: GroupEvent);

/// A stable, nonzero ID identifies a group across NROs. Its definition must
/// agree in every registration. Higher priority wins, then lower group ID.
/// Priority zero is reserved for the equipped member selected by GU.
#[repr(C)]
pub struct ControllerGroup {
    pub id: u32,
    pub priority: u32,
    pub matches: Option<Matches>,
    pub select: Option<Select>,
    pub notify: Option<Notify>,
}

impl ControllerGroup {
    pub const fn new(id: u32, priority: u32) -> Self {
        Self {
            id,
            priority,
            matches: None,
            select: None,
            notify: None,
        }
    }
}

/// Start after GU accepts the slot. False rejects the entry without suspending
/// the existing owner. Resume receives the last synchronized value.
pub type Enter = unsafe extern "C" fn(actor: u32, peer: bool, value: u16) -> bool;
/// Player and simulated inputs are borrowed for one update. Peers of independent modes
/// receive neutral input. Equipment uses its own registered peer playback.
/// Return style::PASS for native dispatch, zero to consume, or a mode command.
pub type Update = unsafe extern "C" fn(actor: u32, input: &Input) -> u32;
/// Release transient effects and input without resetting persistent resources.
pub type Suspend = unsafe extern "C" fn(actor: u32);
pub type Exit = unsafe extern "C" fn(actor: u32, reason: ExitReason);
/// Retain ownership while GU runs this native action. Forced actions, area
/// changes, death and retirement always take precedence.
pub type KeepNative = unsafe extern "C" fn(actor: u32, group: u16, slot: u16) -> bool;
/// Apply a newer value on an already running peer without re-entering the slot.
pub type Receive = unsafe extern "C" fn(actor: u32, value: u16);
/// Return the vertical displacement to apply to the eye and target.
pub type CameraOffset = unsafe extern "C" fn(actor: u32, elapsed: f32, eye: *const [f32; 3]) -> f32;
/// Return the desired horizontal view angle in GU units, or -1 for stock behavior.
pub type CameraYaw = unsafe extern "C" fn(actor: u32) -> i32;
/// Ordinary quest orbit before the native collision pass. Heights are relative to the hunter.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct CameraLens {
    /// Field of view in degrees.
    pub fov: f32,
    /// Horizontal distance between the camera eye and target.
    pub radius: f32,
    pub eye_height: f32,
    pub target_height: f32,
}
/// Adjust the current orbit geometry and lens once per camera update.
pub type CameraLensUpdate = unsafe extern "C" fn(actor: u32, elapsed: f32, lens: &mut CameraLens);
/// Predicate deciding whether GU's native hunter shell effect dispatcher may spawn `effect`.
pub type ShellEffectFilter = unsafe extern "C" fn(actor: u32, effect: u32) -> bool;

/// Return a nonnegative finite factor (including zero), or a negative value to defer.
pub type PhysicalFactor = unsafe extern "C" fn(actor: u32, hit: u32) -> f32;
/// Return a resident GU HDP row or null for the regular lookup.
pub type AttackRow = unsafe extern "C" fn(actor: u32, index: u32) -> *const [u32; 14];
pub type AllowHitstop = unsafe extern "C" fn(actor: u32, hit: u32) -> bool;

/// Resident group member. Bind equipment through Style::controls, or register
/// an independent mode with a unique slot in GU group 16 (0x8100 and above).
#[repr(C)]
pub struct HunterController {
    pub update: Update,
    pub exit: Exit,
    pub group: &'static ControllerGroup,
    /// Nonzero and unique within the group. For equipment use the style ID.
    pub id: u32,
    pub slot: u16,
    /// Zero for local only, otherwise a unique packet group >= 0x8000. Only the player sends.
    pub packet_group: u16,
    pub enter: Option<Enter>,
    pub suspend: Option<Suspend>,
    pub resume: Option<Enter>,
    pub keep_native: Option<KeepNative>,
    pub receive: Option<Receive>,
    pub filter_input: Option<input::Filter>,
    pub camera_yaw: Option<CameraYaw>,
    pub camera_lens: Option<CameraLensUpdate>,
    pub camera_offset: Option<CameraOffset>,
    pub physical_factor: Option<PhysicalFactor>,
    pub attack_row: Option<AttackRow>,
    pub allow_hitstop: Option<AllowHitstop>,
    pub allow_effect: Option<ShellEffectFilter>,
}

impl HunterController {
    pub const fn new(group: &'static ControllerGroup, id: u32, update: Update, exit: Exit) -> Self {
        Self {
            update,
            exit,
            group,
            id,
            slot: 0,
            packet_group: 0,
            enter: None,
            suspend: None,
            resume: None,
            keep_native: None,
            receive: None,
            filter_input: None,
            camera_yaw: None,
            camera_lens: None,
            camera_offset: None,
            physical_factor: None,
            attack_row: None,
            allow_hitstop: None,
            allow_effect: None,
        }
    }

    /// # Safety
    /// Call once from [when_ready] for an independent mode. Keep all code and
    /// descriptors resident. Equipment is registered with its style instead.
    pub unsafe fn register(&'static self) -> bool {
        unsafe {
            SERVICE
                .find_on_game_thread()
                .is_some_and(|api| (api.register)(self))
        }
    }

    /// # Safety
    /// Request a mode for a live controlled quest hunter outside a controller callback.
    pub unsafe fn start(&'static self, actor: u32, value: u16) -> bool {
        unsafe {
            SERVICE
                .find_on_game_thread()
                .is_some_and(|api| (api.start)(self, actor, value))
        }
    }

    /// # Safety
    /// End a live hunter's active or suspended mode outside a controller callback.
    /// Inside update, return [FINISH] instead.
    pub unsafe fn release(&'static self, actor: u32) {
        if let Some(api) = unsafe { SERVICE.find_on_game_thread() } {
            unsafe { (api.release)(self, actor) };
        }
    }

    /// # Safety
    /// Send a value for the player's networked mode. Simulations and peers cannot send.
    /// A receive callback must be present on both sides.
    pub unsafe fn sync(&'static self, actor: u32, value: u16) -> bool {
        unsafe {
            SERVICE
                .find_on_game_thread()
                .is_some_and(|api| (api.sync)(self, actor, value))
        }
    }
}

#[doc(hidden)]
#[repr(C)]
pub struct Service {
    pub register: unsafe extern "C" fn(&'static HunterController) -> bool,
    pub start: unsafe extern "C" fn(&'static HunterController, u32, u16) -> bool,
    pub release: unsafe extern "C" fn(&'static HunterController, u32),
    pub sync: unsafe extern "C" fn(&'static HunterController, u32, u16) -> bool,
}

/// # Safety
/// Publish a resident service on the Forge initialization thread.
#[doc(hidden)]
pub unsafe fn publish(api: &'static Service) -> bool {
    unsafe { SERVICE.publish(api) }
}
