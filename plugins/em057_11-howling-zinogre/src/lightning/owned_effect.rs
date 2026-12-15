use crate::port;
use alloc::vec::Vec;
use mhgu_sdk::{
    particle::{self, Anchor},
    sync::Shared,
};

struct UnitScratch {
    inline: [u32; 8],
    len: usize,
    overflow: Vec<u32>,
}

impl UnitScratch {
    fn new() -> Self {
        Self {
            inline: [0; 8],
            len: 0,
            overflow: Vec::new(),
        }
    }

    fn push(&mut self, unit: u32) {
        if self.len < self.inline.len() && self.overflow.is_empty() {
            self.inline[self.len] = unit;
            self.len += 1;
        } else {
            if self.overflow.is_empty() {
                self.overflow.extend_from_slice(&self.inline[..self.len]);
            }
            self.overflow.push(unit);
            self.len += 1;
        }
    }

    fn as_slice(&self) -> &[u32] {
        if self.overflow.is_empty() {
            &self.inline[..self.len]
        } else {
            &self.overflow
        }
    }
}

struct SlotPool {
    slots: Vec<Vec<u32>>,
    free: Vec<u16>,
    by_unit: Vec<(u32, u16)>,
}

impl SlotPool {
    const fn new() -> Self {
        Self {
            slots: Vec::new(),
            free: Vec::new(),
            by_unit: Vec::new(),
        }
    }

    fn insert(&mut self, units: &[u32]) -> u16 {
        if units.is_empty() {
            return 0;
        }
        let slot_idx = if let Some(idx) = self.free.pop() {
            usize::from(idx)
        } else {
            let Ok(idx) = u16::try_from(self.slots.len()) else {
                return 0;
            };
            if idx == u16::MAX {
                return 0;
            }
            self.slots.push(Vec::new());
            usize::from(idx)
        };
        let slot_u16 = slot_idx as u16;
        let slot = &mut self.slots[slot_idx];
        slot.clear();
        slot.extend_from_slice(units);
        for &unit in units {
            match self.by_unit.binary_search_by_key(&unit, |&(u, _)| u) {
                Ok(idx) => {
                    let prev = self.by_unit[idx].1;
                    if prev != slot_u16 {
                        self.slots[usize::from(prev)].retain(|&u| u != unit);
                    }
                    self.by_unit[idx].1 = slot_u16;
                }
                Err(idx) => self.by_unit.insert(idx, (unit, slot_u16)),
            }
        }
        slot_u16 + 1
    }

    fn remove_unit(&mut self, unit: u32) {
        if let Ok(idx) = self.by_unit.binary_search_by_key(&unit, |&(u, _)| u) {
            let (_, slot_idx) = self.by_unit.remove(idx);
            let slot = &mut self.slots[usize::from(slot_idx)];
            if let Some(pos) = slot.iter().position(|&u| u == unit) {
                slot.swap_remove(pos);
            }
        }
    }

    fn drain_slot(&mut self, id: u16, out: &mut UnitScratch) {
        let Some(slot_u16) = id.checked_sub(1) else {
            return;
        };
        let slot_idx = usize::from(slot_u16);
        let Some(slot) = self.slots.get_mut(slot_idx) else {
            return;
        };
        for &unit in slot.iter() {
            out.push(unit);
            if let Ok(idx) = self.by_unit.binary_search_by_key(&unit, |&(u, _)| u) {
                self.by_unit.remove(idx);
            }
        }
        slot.clear();
        self.free.push(slot_u16);
    }
}

static POOL: Shared<SlotPool> = Shared::new(SlotPool::new());

extern "C" fn released(unit: u32) {
    POOL.with(|pool| pool.remove_unit(unit));
}

#[derive(Default)]
pub(crate) struct OwnedEffect(u16);

impl OwnedEffect {
    pub(crate) fn emit(route: usize, anchor: Anchor) -> (Self, usize) {
        Self::emit_routes(&[route], anchor)
    }

    // A moving shell owns the parent and its repeating child together.
    pub(super) fn emit_routes(routes: &[usize], anchor: Anchor) -> (Self, usize) {
        use core::sync::atomic::{AtomicBool, Ordering};
        static READY: AtomicBool = AtomicBool::new(false);
        if !READY.load(Ordering::Acquire) {
            if !particle::observe_release(released) {
                return (Self(0), 0);
            }
            READY.store(true, Ordering::Release);
        }
        let mut units = UnitScratch::new();
        for &route in routes {
            unsafe {
                port::EFFECTS.emit_tracked(route, anchor, |unit| units.push(unit));
            }
        }
        let slice = units.as_slice();
        let id = POOL.with(|pool| pool.insert(slice));
        if id == 0 && !slice.is_empty() {
            for &unit in slice {
                unsafe { particle::stop_unit(unit) }
            }
            return (Self(0), 0);
        }
        (Self(id), slice.len())
    }

    pub(super) fn move_to(&self, position: [f32; 3], heading: Option<u16>) {
        let Some(slot_u16) = self.0.checked_sub(1) else {
            return;
        };
        POOL.with(|pool| {
            let Some(slot) = pool.slots.get(usize::from(slot_u16)) else {
                return;
            };
            for &unit in slot {
                unsafe {
                    match heading {
                        Some(yaw) => particle::pose_world_unit(unit, position, [0, yaw, 0]),
                        None => particle::move_world_unit(unit, position),
                    }
                };
            }
        });
    }
}

impl Drop for OwnedEffect {
    fn drop(&mut self) {
        if self.0 == 0 {
            return;
        }
        let mut units = UnitScratch::new();
        POOL.with(|pool| pool.drain_slot(self.0, &mut units));
        for &unit in units.as_slice() {
            unsafe { particle::stop_unit(unit) }
        }
    }
}
