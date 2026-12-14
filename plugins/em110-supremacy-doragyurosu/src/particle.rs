//! A released GU particle slot can be reused before its owner stops moving.
use crate::port::EFFECTS;
use alloc::{collections::BTreeMap, vec::Vec};
use core::sync::atomic::{AtomicU32, Ordering};
use mhgu_sdk::{
    particle::{self, Anchor},
    sync::Shared,
};

static LIVE: Shared<BTreeMap<u32, u32>> = Shared::new(BTreeMap::new());
static NEXT: AtomicU32 = AtomicU32::new(1);

extern "C" fn release(unit: u32) {
    LIVE.with(|live| live.remove(&unit));
}

pub struct Effect {
    units: Vec<u32>,
    id: u32,
}

impl Effect {
    pub fn new(route: usize, anchor: Anchor) -> Option<Self> {
        Self::follow(route, anchor, u32::MAX)
    }

    /// Submit all layers once. Only layers in the mask follow the moving shell.
    pub fn follow(route: usize, anchor: Anchor, mask: u32) -> Option<Self> {
        if !particle::observe_release(release) {
            return None;
        }
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let mut units = Vec::new();
        unsafe {
            EFFECTS.emit_layers(route, anchor, u32::MAX, |layer, unit| {
                if mask & (1 << layer) != 0 {
                    LIVE.with(|live| live.insert(unit, id));
                    units.push(unit);
                }
            });
        }
        (!units.is_empty()).then_some(Self { units, id })
    }

    pub fn move_to(&self, position: [f32; 3], angles: [u16; 3]) {
        for &unit in &self.units {
            if LIVE.with(|live| live.get(&unit).copied()) == Some(self.id) {
                unsafe { particle::pose_world_unit(unit, position, angles) };
            }
        }
    }
}

impl Drop for Effect {
    fn drop(&mut self) {
        for &unit in &self.units {
            let owned = LIVE.with(|live| {
                if live.get(&unit) != Some(&self.id) {
                    return false;
                }
                live.remove(&unit);
                true
            });
            if owned {
                unsafe { particle::stop_unit(unit) };
            }
        }
    }
}
