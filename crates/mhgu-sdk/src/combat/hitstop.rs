//! Attack hitstop on the GU scene clock.

const PRECISE: u8 = 0x80;
const PROFILED: u8 = 0x90;
const MAX_UNITS: u8 = 15;

/// Request exact stop time in GU scene frames when the native contact stops
/// the attacker. Durations round up to an even value and are capped at 30.
pub const fn exact_frames(frames: u8) -> u8 {
    encode(PRECISE, frames)
}

/// Supply a base duration to the style's hitzone rule at contact settlement.
pub const fn profiled_frames(frames: u8) -> u8 {
    encode(PROFILED, frames)
}

const fn encode(mode: u8, frames: u8) -> u8 {
    if frames == 0 {
        0
    } else {
        let units = frames.div_ceil(2);
        mode | if units > MAX_UNITS { MAX_UNITS } else { units }
    }
}

#[doc(hidden)]
pub const fn is_profiled(value: u8) -> bool {
    value > PROFILED && value <= (PROFILED | MAX_UNITS)
}

#[doc(hidden)]
pub const fn frames(value: u8) -> Option<f32> {
    if (value > PRECISE && value <= (PRECISE | MAX_UNITS)) || is_profiled(value) {
        Some(((value & MAX_UNITS) * 2) as f32)
    } else {
        None
    }
}

#[doc(hidden)]
pub const fn native_factor(value: u8) -> u8 {
    match frames(value) {
        Some(frames) => (frames as u8 + 1) / 3,
        None => value,
    }
}

/// How a style contact updates the attacker's already active timers.
#[repr(u32)]
#[derive(Clone, Copy)]
pub enum Mode {
    /// Keep active timers and clear full stop queued during this update.
    Preserve,
    /// Replace the slow phase. It starts once the active full stop expires.
    Slow,
    /// Set the full stop to add on the next hunter update.
    AddFull,
}

/// A timing request in GU scene frames.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Response {
    pub mode: Mode,
    pub frames: f32,
}

/// Receives the contact's base duration and GU's effective physical hitzone.
/// A forced hard contact has a hitzone of zero.
pub type Rule = extern "C" fn(base_frames: f32, hitzone: f32) -> Response;

#[cfg(all(target_arch = "arm", target_endian = "little"))]
const SERVICE: crate::service::Endpoint<Service> =
    crate::service::Endpoint::new(c"mhgu::AttackHitstopV1", *b"AHS1");

#[cfg(all(target_arch = "arm", target_endian = "little"))]
#[doc(hidden)]
#[repr(C)]
pub struct Service(pub extern "C" fn(u32, Rule) -> bool);

/// Register the hitzone rule for this style on the game thread.
#[cfg(all(target_arch = "arm", target_endian = "little"))]
#[deprecated(note = "use combat::hit::HitHooks::hitstop")]
pub fn bind(style: u32, rule: Rule) -> bool {
    unsafe { SERVICE.find_on_game_thread() }.is_some_and(|api| (api.0)(style, rule))
}

/// # Safety
/// Call on the game thread.
#[cfg(all(target_arch = "arm", target_endian = "little"))]
#[doc(hidden)]
pub unsafe fn contact_value(value: u8) -> u8 {
    if frames(value).is_some() && unsafe { SERVICE.find() }.is_none() {
        return native_factor(value);
    }
    value
}

/// # Safety
/// Publish on the game thread after installing the contact hooks.
#[cfg(all(target_arch = "arm", target_endian = "little"))]
#[doc(hidden)]
pub unsafe fn publish(api: &'static Service) -> bool {
    unsafe { SERVICE.publish(api) }
}
