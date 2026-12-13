//! Native MHXR Accel Axe VFX playback (`effect\xr_ax\particles` PEL and EFLs).
//! Author / Credit: knivesphere (Bilibili / B站ID: knivesphere)
use mhgu_sdk::weapon::style::particle::{self, Anchor, Bank, TrackedUnits};

// Both files come from the same converter pass as the PEL.
include!("../target/assets/routes.rs");
const ROUTES: &[u8] = include_bytes!("../target/assets/routes.bin");
static FX: Bank = Bank::new(cr"effect\xr_ax\particles", ROUTES);
static LOOP_UNITS: TrackedUnits<8> = TrackedUnits::new();

extern "C" fn on_unit_released(unit: u32) {
    LOOP_UNITS.forget(unit);
}

pub fn bind(style_id: u32) -> bool {
    LOOP_UNITS.bind(style_id, on_unit_released)
}

pub unsafe fn preload() {
    unsafe { FX.preload() };
}

/// Resolve GU's native `MtObject` particle attachment parent (`cModel` proxy) for `actor`.
/// For weapon-nozzle burner VFX (`acaxe_000`), anchors to live weapon root `joint 0` (`actor + 9120`)
/// so the 3 nozzle flames stay locked 1:1 to the open axe head in every frame.
unsafe fn resolve_anchor(actor: u32, route: Route) -> Option<Anchor> {
    let nozzle = matches!(route, Route::BurnerNormal | Route::BurnerFullAccel);
    let (parent, resolved_joint) =
        if nozzle && let Some(parent) = unsafe { particle::weapon_parent(actor) } {
            (parent, 0)
        } else {
            (unsafe { particle::parent(actor)? }, -1)
        };
    Some(Anchor::JointPose {
        parent,
        joint: resolved_joint,
        offset: None,
    })
}

/// Emit a one-shot MHXR Accel Axe VFX attached to the hunter's scene root (`joint -1`) with full facing.
pub unsafe fn emit(actor: u32, route: Route) {
    let Some(anchor) = (unsafe { resolve_anchor(actor, route) }) else {
        return;
    };
    unsafe { FX.emit(route as usize, anchor) };
}

/// Reuse a tracked slot only after releasing its previous particle.
unsafe fn tracked(actor: u32, route: Route, slot: usize) -> bool {
    let Some(anchor) = (unsafe { resolve_anchor(actor, route) }) else {
        return false;
    };
    unsafe {
        LOOP_UNITS.stop_slots(slot..slot + 1);
        LOOP_UNITS.emit_layers(&FX, route as usize, anchor, 1, slot) == 0
    }
}

/// A staggered X+A can replace a neutral opener before its generators fire.
/// Track it until the action changes, without retiming ordinary attacks.
pub unsafe fn emit_opener(actor: u32, route: Route, from_neutral: bool) {
    if from_neutral {
        unsafe { tracked(actor, route, 0) };
    } else {
        unsafe { emit(actor, route) };
    }
}

/// Local effects use slots 0..4. Peer slots begin at 4.
pub unsafe fn start_loop(actor: u32, route: Route, slot: usize) -> bool {
    slot < 4 && unsafe { tracked(actor, route, slot) }
}

pub unsafe fn start_peer_loop(actor: u32, route: Route, peer_index: usize) {
    if peer_index < 4 {
        unsafe { tracked(actor, route, 4 + peer_index) };
    }
}

pub unsafe fn stop_peer_loops(peer_index: usize) {
    if peer_index < 4 {
        let slot = 4 + peer_index;
        unsafe { LOOP_UNITS.stop_slots(slot..slot + 1) };
    }
}

/// Immediately stop all active LOCAL tracked looping VFX (slots `0..4`, preserving remote peers!).
pub unsafe fn stop_loops() {
    unsafe { LOOP_UNITS.stop_slots(0..4) };
}

/// Stop ALL tracked looping VFX across both local player and all multiplayer peers (hunt start/exit).
pub unsafe fn stop_all_loops() {
    unsafe { LOOP_UNITS.stop() };
}
