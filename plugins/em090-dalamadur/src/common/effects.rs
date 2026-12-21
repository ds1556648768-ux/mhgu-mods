//! MH4U `MEF v9` + `LMT` group-2 particle span playback for Dalamadur body & tail.
use super::encounter::transform_point;
use mhgu_sdk::{
    geometry::{Angle, world_offset},
    monster::context::MonsterContext,
    particle::{self, Anchor},
    sync::Shared,
};

use alloc::{collections::BTreeMap, vec::Vec};
use core::sync::atomic::{AtomicU32, Ordering};

// GU can release a generator early and reuse its address for another shell.
static LIVE: Shared<BTreeMap<u32, u32>> = Shared::new(BTreeMap::new());
static NEXT: AtomicU32 = AtomicU32::new(1);

extern "C" fn released(unit: u32) {
    LIVE.with(|live| live.remove(&unit));
}

pub struct Effect {
    unit: u32,
    generation: u32,
}

impl Effect {
    /// Particle units are owned by the displayed scene, unlike world attacks.
    pub fn spawn(ctx: &MonsterContext<'_>, route: usize, anchor: Anchor) -> Option<Self> {
        let pair = crate::pair(ctx);
        if !ctx.in_active_area() {
            return None;
        }
        let mut fx = None;
        unsafe {
            if !particle::observe_release(released) {
                return None;
            }
            pair.assets
                .effects
                .emit_layers(route, anchor, 1, |_, unit| {
                    let generation = NEXT.fetch_add(1, Ordering::Relaxed);
                    LIVE.with(|live| live.insert(unit, generation));
                    fx = Some(Self { unit, generation });
                });
        }
        fx
    }

    pub fn live(&self) -> bool {
        LIVE.with(|live| live.get(&self.unit).copied()) == Some(self.generation)
    }

    pub fn pose(&self, pos: [f32; 3], angles: [u16; 3]) -> bool {
        if !self.live() {
            return false;
        }
        unsafe { particle::pose_world_unit(self.unit, pos, angles) };
        true
    }

    pub fn follow(&self, pos: [f32; 3]) {
        if self.live() {
            unsafe { particle::move_world_unit(self.unit, pos) };
        }
    }
}

impl Drop for Effect {
    fn drop(&mut self) {
        let owned = LIVE.with(|live| {
            if live.get(&self.unit) != Some(&self.generation) {
                return false;
            }
            live.remove(&self.unit);
            true
        });
        if owned {
            unsafe { particle::stop_unit(self.unit) };
        }
    }
}

// 76E050 / 76C7B4 post a world-space filter at the instant of the
// reaction. 3E3B14 owns the rest of its life, independent of the motion.
pub(super) struct Roar {
    filter: particle::RadialBlur,
    bias: f32,
    phase: u8,
}

impl Roar {
    pub(super) fn update(
        state: &mut Option<Self>,
        ctx: &MonsterContext<'_>,
        action: mhgu_sdk::monster::ActionId,
        window: super::playback::Window,
        dt: f32,
    ) {
        if !ctx.in_active_area() {
            *state = None;
            return;
        }
        if let Some(blur) = state
            && !blur.tick(dt)
        {
            *state = None;
        }
        if !matches!((action.group, action.slot), (1, 3..=11) | (2, 0..=5)) {
            return;
        }
        let marker = match window.clip {
            2 => 168.,
            22 => 228.,
            42 => 208.,
            _ => return,
        };
        if window.prev < marker
            && window.sample >= marker
            && let Some(center) = ctx.character().joint_position(5)
            && let Some(filter) = particle::RadialBlur::world(center, 10000., 0.35, 4, 20000)
        {
            *state = Some(Self {
                filter,
                bias: 0.,
                phase: 0,
            });
        }
    }

    fn tick(&mut self, dt: f32) -> bool {
        match self.phase {
            0 => {
                self.bias += 0.005 * dt;
                if self.bias >= 0.035 {
                    self.bias = 0.035;
                    self.phase = 1;
                }
            }
            1 => {
                self.bias -= 0.0002 * dt;
                if self.bias <= 0.025 {
                    self.phase = 2;
                }
            }
            _ => {
                self.bias -= 0.0015 * dt;
                if self.bias <= 0. {
                    return false;
                }
            }
        }
        // GU samples backward from mBlurStart = 1 towards the center.
        self.filter.set_width(-self.bias)
    }
}

// 0x774AA8 indexes 0xFDC898 by packed motion and 0x7731A4 stage progress.
// 0x391A18 checks the bit for each nonzero MEF gate.
fn motion_mask(pair: &super::Pair, clip: u16) -> u16 {
    let stages = match clip {
        62 => [0x7ff, 0x7d9, 0x7d9, 0x7d9],
        63 => [0x7ff, 0x7ff, 0x7ff, 0x3ab],
        64 => [0x7ff, 0x6fd, 0x6fd, 0x661],
        66 => [0x7ff, 0x7ff, 0x5ff, 0x5ff],
        _ => return u16::MAX,
    };
    stages[pair.encounter.with(|e| e.stage_progress()) as usize]
}

pub struct SpanTracker {
    active: Vec<(u16, u16, Effect)>,
    last_clip: u16,
    last_sample: f32,
    hidden: bool,
}

impl SpanTracker {
    pub const fn new_const() -> Self {
        Self {
            active: Vec::new(),
            last_clip: u16::MAX,
            last_sample: -1.0,
            hidden: false,
        }
    }

    /// MH4U 0x391B50 tracks mode 1 until the event ends. Mode 0 is an
    /// impulse, often a single frame crossed between two motion samples.
    pub fn update(&mut self, ctx: &MonsterContext<'_>, clip: u16, sample: f32) {
        let pair = crate::pair(ctx);
        if !sample.is_finite() || sample < 0.0 || ctx.character().motion_ended() {
            *self = Self::new_const();
            return;
        }
        if !ctx.in_active_area() {
            self.active.clear();
            self.hidden = true;
            return;
        }
        // On re-entry only resume live intervals. Nothing that fired in
        // another area should be queued up for the hunter's return.
        let returning = core::mem::take(&mut self.hidden);
        let mask = if pair.is_shah() {
            motion_mask(pair, clip) & crate::shah::overheat::motion_mask(ctx, clip)
        } else {
            motion_mask(pair, clip)
        };
        let prev = if !returning && self.last_clip == clip && sample >= self.last_sample {
            self.active.retain(|(end, gate, fx)| {
                mask & *gate != 0 && fx.live() && sample < f32::from(*end)
            });
            self.last_sample
        } else {
            self.active.clear();
            -1.0
        };
        self.last_clip = clip;
        self.last_sample = sample;

        let parent = ctx.character().particle_parent();
        let root_pos = ctx.character().position();
        let yaw = ctx.yaw();

        for span in pair.assets.spans {
            if span.clip != clip {
                continue;
            }
            let gate = 1u16.checked_shl(u32::from(span.gate)).unwrap_or(0);
            if mask & gate == 0 {
                continue;
            }
            let start = f32::from(span.start);
            if (returning && span.mode == 0 && start < sample)
                || start <= prev
                || start > sample
                || (sample >= f32::from(span.end) && (span.mode != 0 || prev < 0.0))
            {
                continue;
            }
            // GU `sub_9B5DF0` -> `vtable+84` (`0xC1628`) remaps logical bone IDs via `actor+1176`.
            let joint = u8::try_from(span.bone)
                .ok()
                .filter(|&id| (pair.assets.physical)(id).is_some());
            let anchor = if span.follow
                && joint.is_some()
                && let Some(parent_ptr) = parent
            {
                Anchor::Joint {
                    parent: parent_ptr,
                    joint: span.bone,
                    offset: Some(span.offset),
                }
            } else {
                let position = joint
                    .and_then(|id| ctx.character().joint_transform(u16::from(id)))
                    .map(|matrix| transform_point(&matrix, span.offset))
                    .unwrap_or_else(|| world_offset(root_pos, Angle::from_units(yaw), span.offset));
                let [x, y, z] = span.angles;
                Anchor::RotatedWorld(position, [x, y.wrapping_add(yaw), z])
            };
            if let Some(fx) = Effect::spawn(ctx, usize::from(span.route), anchor) {
                // Unreleased bursts are still retired on action change or teardown.
                let end = if span.mode == 0 { u16::MAX } else { span.end };
                self.active.push((end, gate, fx));
            }
        }
    }
}
