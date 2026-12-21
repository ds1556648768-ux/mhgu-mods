//! Frontier camera presets converted to GU quest-camera requests.
use mhgu_sdk::weapon::style::feedback;

/// # Safety
/// Call on the game thread with a live quest hunter.
pub unsafe fn camera(actor: u32, preset: u16) {
    if unsafe { mhgu_sdk::hunter::local() } != Some(actor) {
        return;
    }
    // FZ 8166E270 applies a vertical displacement within 1000 units.
    // 81677C8E reads durations from 8254C934 in 30 Hz ticks.
    let (peak, frames) = match preset {
        11 => (2., 20.),
        0 => (4., 20.),
        1 => (10., 40.),
        2 => (12., 60.),
        10 => (64., 120.),
        _ => return,
    };
    unsafe { feedback::camera_vertical(actor, frames, |distance| peak * (1. - distance / 1000.)) }
}
