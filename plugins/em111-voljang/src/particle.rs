//! Safe particle handles and pose helpers for Voljang shells and motion effects.
use crate::port::EFFECTS;
use alloc::{collections::BTreeMap, vec::Vec};
use core::sync::atomic::{AtomicU32, Ordering};
use mhgu_sdk::{
    geometry::{Angle, Bearing},
    monster::context::MonsterContext,
    particle::{self, Anchor},
    sync::Shared,
};

static LIVE: Shared<BTreeMap<u32, u32>> = Shared::new(BTreeMap::new());
static NEXT: AtomicU32 = AtomicU32::new(1);

extern "C" fn release(unit: u32) {
    LIVE.with(|live| live.remove(&unit));
}

/// Owned GU particle unit group guarded against slot reuse via `particle::observe_release`.
pub struct Effect {
    units: Vec<u32>,
    id: u32,
}

impl Effect {
    pub fn new(route: usize, anchor: Anchor) -> Option<Self> {
        Self::follow(route, anchor, u32::MAX)
    }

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

    pub fn is_alive(&self) -> bool {
        self.units
            .iter()
            .any(|unit| LIVE.with(|live| live.get(unit).copied()) == Some(self.id))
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

pub fn emit_world(ctx: &MonsterContext<'_>, route: usize, pos: [f32; 3], yaw: u16) {
    if ctx.in_active_area() {
        unsafe { EFFECTS.emit(route, Anchor::World(pos, yaw)) };
    }
}

pub fn emit_rotated(ctx: &MonsterContext<'_>, route: usize, pos: [f32; 3], angles: [u16; 3]) {
    if ctx.in_active_area() {
        unsafe { EFFECTS.emit(route, Anchor::RotatedWorld(pos, angles)) };
    }
}

pub fn emit_joint(
    ctx: &MonsterContext<'_>,
    route: usize,
    joint: i16,
    offset: Option<[f32; 3]>,
) {
    if !ctx.in_active_area() {
        return;
    }
    if let Some(parent) = ctx.character().particle_parent() {
        unsafe {
            EFFECTS.emit(
                route,
                Anchor::Joint {
                    parent,
                    joint,
                    offset,
                },
            );
        }
    }
}

/// Probe the floor below `pos + (0, lift, 0)` (Vita `ground200` uses `lift = 200.0`).
pub fn ground_y(ctx: &MonsterContext<'_>, pos: [f32; 3], lift: f32) -> f32 {
    ctx.character()
        .floor_at([pos[0], pos[1] + lift, pos[2]])
        .unwrap_or_else(|| ctx.ground_height())
}

pub fn ground_point(ctx: &MonsterContext<'_>, pos: [f32; 3], lift: f32) -> [f32; 3] {
    [pos[0], ground_y(ctx, pos, lift), pos[2]]
}

/// Transform a joint-local offset into world space (`Bn(x, y, z)`).
pub fn joint_world_offset(
    ctx: &MonsterContext<'_>,
    joint: u16,
    local: [f32; 3],
) -> Option<[f32; 3]> {
    let m = ctx.character().joint_transform(joint)?;
    Some(particle::transform_offset(&m, local))
}

/// Vita `8116F644`: derive `[pitch, yaw, 0]` from bone matrix forward axis `(m[8], m[9], m[10])`.
pub fn joint_forward_angles(ctx: &MonsterContext<'_>, joint: u16) -> Option<[u16; 3]> {
    let m = ctx.character().joint_transform(joint)?;
    let dir = Bearing::between_xz((0.0, 0.0), (m[8], m[10]));
    let pitch = Bearing::between_xz((0.0, 0.0), (-m[9], dir.distance)).yaw;
    Some([pitch.units(), dir.yaw.units(), 0])
}

/// `F(d, yaw) = Ry(yaw) * (0, 0, d) = (d * sin(yaw), 0, d * cos(yaw))`.
pub fn forward_vec(yaw_u16: u16, dist: f32) -> [f32; 3] {
    let (sin, cos) = Angle::from_units(yaw_u16).sin_cos();
    [dist * sin, 0.0, dist * cos]
}

/// Vita exact angle conversion: `u16(trunc(f32(deg * 65536 / 360) + 0.5))`.
pub fn deg_to_u16(deg: f32) -> u16 {
    let scaled = deg * (65536.0 / 360.0) + 0.5;
    (scaled as i32) as u16
}
