//! Native MHXR Accel Axe VFX playback (`effect\xr_ax\particles` PEL and EFLs).
//! Author / Credit: knivesphere (Bilibili / B站ID: knivesphere)
use mhgu_sdk::{
    character::Character,
    hunter::{
        self,
        party::{self, HunterStates, PLAYER_COUNT},
    },
    particle::{Anchor, Bank, TrackedUnits},
};

// Both files come from the same converter pass as the PEL.
include!("../target/assets/routes.rs");
const ROUTES: &[u8] = include_bytes!("../target/assets/routes.bin");
static FX: Bank = Bank::new(cr"effect\xr_ax\particles", ROUTES);
static ACTION_UNITS: TrackedUnits<{ 4 * PLAYER_COUNT }> = TrackedUnits::new();

// Retirement can run after GU removed the actor from the manager. A lease
// remembers exactly which four emitters belong to that generation.
struct Emitters(usize);

impl Drop for Emitters {
    fn drop(&mut self) {
        unsafe { ACTION_UNITS.stop_slots(self.0..self.0 + 4) };
    }
}

static EMITTERS: HunterStates<Option<Emitters>> = HunterStates::new(|| None);

fn first(actor: u32) -> Option<usize> {
    let key = party::member(actor)?;
    EMITTERS.try_with(actor, |lease| {
        lease.get_or_insert_with(|| Emitters(4 * key.index())).0
    })
}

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
    if let Some(base) = first(actor) {
        unsafe { tracked(actor, route, base + 3) };
    }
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
pub unsafe fn wake(actor: u32, active: u8, wanted: u8) -> u8 {
    let Some(base) = first(actor) else {
        return 0;
    };
    let mut live = active;
    for (layer, route) in [Route::JetCoast, Route::JetWake, Route::JetDashLoop]
        .into_iter()
        .enumerate()
    {
        let bit = 1 << layer;
        let slot = base + layer;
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

/// The fourth emitter for each hunter is reserved for one-shot routes.
pub unsafe fn start_loop(actor: u32, route: Route, slot: usize) -> bool {
    slot < 3 && first(actor).is_some_and(|base| unsafe { tracked(actor, route, base + slot) })
}

pub fn stop(actor: u32) {
    EMITTERS.remove(actor);
}

pub fn stop_peer(index: usize) {
    EMITTERS.update_peer(index, 0, |_, _| {});
}
