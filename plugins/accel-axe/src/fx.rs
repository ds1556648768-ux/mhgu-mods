//! Native MHXR Accel Axe VFX playback (`effect\xr_ax\particles` PEL and EFLs).
//! Author / Credit: knivesphere (Bilibili / B站ID: knivesphere)
use mhgu_sdk::{
    character::Character,
    hunter,
    particle::{Anchor, Bank, TrackedUnits},
};

// Both files come from the same converter pass as the PEL.
include!("../target/assets/routes.rs");
const ROUTES: &[u8] = include_bytes!("../target/assets/routes.bin");
static FX: Bank = Bank::new(cr"effect\xr_ax\particles", ROUTES);
static ACTION_UNITS: TrackedUnits<20> = TrackedUnits::new();

extern "C" fn on_unit_released(unit: u32) {
    ACTION_UNITS.forget(unit);
}

pub fn bind(style_id: u32) -> bool {
    ACTION_UNITS.bind(style_id, on_unit_released)
}

pub unsafe fn preload() {
    unsafe { FX.preload() };
}

/// Charge uses the three dorsal vents on the weapon root.
unsafe fn resolve_anchor(actor: u32, route: Route) -> Option<Anchor> {
    let (parent, resolved_joint) = match route {
        Route::BurnerNormal | Route::BurnerFullAccel => {
            (unsafe { hunter::weapon_parent(actor)? }, 0)
        }
        _ => (unsafe { Character::from_raw(actor)?.particle_parent()? }, -1),
    };
    Some(Anchor::JointPose {
        parent,
        joint: resolved_joint,
        offset: None,
    })
}

/// One-shot routes can contain many delayed generators. The fourth
/// slot belongs to this action, alongside its three sustained layers.
pub unsafe fn emit(actor: u32, route: Route) {
    unsafe { tracked(actor, route, 3) };
}

/// Reuse a tracked slot only after releasing its previous particle.
unsafe fn tracked(actor: u32, route: Route, slot: usize) -> bool {
    let Some(anchor) = (unsafe { resolve_anchor(actor, route) }) else {
        return false;
    };
    unsafe {
        ACTION_UNITS.stop_slots(slot..slot + 1);
        ACTION_UNITS.emit_layers(&FX, route as usize, anchor, 1, slot) == 0
    }
}

/// Inner to outer. Retain the age of each surviving generator on slowdown.
/// Owner 0 is local, 1..=4 are remote hunters. Retry only failed emissions.
pub unsafe fn wake(actor: u32, owner: usize, active: u8, wanted: u8) -> u8 {
    if owner > 4 {
        return 0;
    }
    let mut live = active;
    for (layer, route) in [Route::JetCoast, Route::JetWake, Route::JetDashLoop]
        .into_iter()
        .enumerate()
    {
        let bit = 1 << layer;
        let slot = 4 * owner + layer;
        if (active ^ wanted) & bit == 0 {
            continue;
        }
        if wanted & bit == 0 {
            unsafe { ACTION_UNITS.stop_slots(slot..slot + 1) };
            live &= !bit;
        } else if unsafe { tracked(actor, route, slot) } {
            live |= bit;
        }
    }
    live
}

/// The fourth local slot is reserved for one-shot routes.
pub unsafe fn start_loop(actor: u32, route: Route, slot: usize) -> bool {
    slot < 3 && unsafe { tracked(actor, route, slot) }
}

pub unsafe fn start_peer(actor: u32, route: Route, peer_index: usize) {
    if peer_index < 4 {
        unsafe { tracked(actor, route, 4 + 4 * peer_index) };
    }
}

pub unsafe fn stop_peer(peer_index: usize) {
    if peer_index < 4 {
        let slot = 4 + 4 * peer_index;
        unsafe { ACTION_UNITS.stop_slots(slot..slot + 4) };
    }
}

/// Stop only the local action, including deferred emitters.
pub unsafe fn stop_local() {
    unsafe { ACTION_UNITS.stop_slots(0..4) };
}

/// Release every owner when a new hunt begins.
pub unsafe fn stop_all() {
    unsafe { ACTION_UNITS.stop() };
}
