//! 81F4A8D2 dispatches PAC type-2 events. The clip virtuals additionally
//! allocate joint effects via 81E1832C. Their lifetimes use the scene clock.
use super::{OwnedEffect, port::*, state};
use alloc::vec::Vec;
use mhfz_sdk::effects::ChildClock;
use mhgu_sdk::{
    combat::collision::scene_frames,
    geometry::Bearing,
    monster::context::MonsterContext,
    particle::{self, Anchor},
};

#[derive(Default)]
pub(super) struct Lights {
    clip: u16,
    next: u32,
    end: Option<u32>,
    active: Vec<Light>,
}

struct Light {
    _unit: OwnedEffect,
    remaining: f32,
    lifetime: f32,
    joint: i16,
    children: ChildClock,
    tracks: &'static [ChildEmitter],
}

impl Light {
    fn advance(&mut self, ctx: &MonsterContext<'_>, delta: f32) -> bool {
        if !self.tracks.is_empty() {
            // Reacquire the live parent on a pulse. Never retain its pointer across updates.
            let mut parent = None;
            self.children
                .advance(delta, self.tracks, self.lifetime, |child| {
                    let Some(parent) =
                        *parent.get_or_insert_with(|| ctx.character().particle_parent())
                    else {
                        return;
                    };
                    unsafe {
                        EFFECTS.emit(
                            child.route,
                            Anchor::Joint {
                                parent,
                                joint: self.joint,
                                offset: Some(child.offset),
                            },
                        );
                    }
                });
        }
        self.remaining -= delta;
        self.remaining > 0.
    }
}

pub(crate) fn begin_lights(ctx: &MonsterContext<'_>, clip: u16, first: u32, end: Option<u32>) {
    state(ctx, |s| {
        s.lights.clip = clip;
        s.lights.next = first;
        s.lights.end = end;
    });
}

pub(crate) fn advance_lights(ctx: &MonsterContext<'_>) {
    let delta = scene_frames();
    let Some(mut active) = state(ctx, |s| core::mem::take(&mut s.lights.active)) else {
        return;
    };
    if active.is_empty() || !ctx.in_active_area() {
        return;
    }
    active.retain_mut(|light| light.advance(ctx, delta));
    state(ctx, |s| s.lights.active = active);
}

// The cue at a cut belongs to the new clip. Do not replay earlier effects
// when the same clip starts at a nonzero pose or a sample repeats.
pub(crate) fn sample_lights(ctx: &MonsterContext<'_>, frame: f32) {
    if !frame.is_finite() || frame < 0. {
        return;
    }
    let Some((clip, first, end)) = state(ctx, |s| {
        let lights = &mut s.lights;
        let first = lights.next;
        let end = (frame as u32)
            .saturating_add(1)
            .min(lights.end.unwrap_or(u32::MAX));
        lights.next = first.max(end);
        (lights.clip, first, end)
    }) else {
        return;
    };
    if first >= end || !ctx.in_active_area() {
        return;
    }
    let rows = motion_effects(clip);
    for row in rows
        .iter()
        .filter(|r| (first..end).contains(&u32::from(r.frame)))
    {
        if let Some(anchor) = anchor(ctx, row) {
            unsafe { EFFECTS.emit(row.route, anchor) };
        }
    }
    // No per-frame scan of long poses or GU's terminal sample sentinel.
    let effect = |stamp: u32, route: usize, joint: i16, offset: Option<[f32; 3]>, ticks: u16| {
        if !(first..end).contains(&stamp) {
            return;
        }
        let Some(parent) = ctx.character().particle_parent() else {
            return;
        };
        let anchor = Anchor::Joint {
            parent,
            joint,
            offset,
        };
        if ticks == 0 {
            unsafe { EFFECTS.emit(route, anchor) };
            return;
        }
        let lifetime = 2. * f32::from(ticks);
        let elapsed = (frame - stamp as f32) / crate::combat::clip_speed(clip);
        if elapsed < lifetime {
            let (unit, n) = OwnedEffect::emit(route, anchor);
            if n != 0 {
                let mut light = Light {
                    _unit: unit,
                    remaining: lifetime,
                    lifetime,
                    joint,
                    children: ChildClock::default(),
                    tracks: child_tracks(route),
                };
                light.advance(ctx, elapsed);
                state(ctx, |s| s.lights.active.push(light));
            }
        }
    };
    match clip {
        156 | 164 | 178 => {
            // 81B4448A / 81B44914 / 81B4630A. The two discharges on
            // bone 4 have different intervals and offsets.
            let (arcs, flashes, wing) = match clip {
                156 => (10..=82, 20..=80, 64),
                164 => (2..=56, 2..=52, 30),
                _ => (72..=144, 80..=140, 140),
            };
            if clip == 156 {
                for stamp in [4, 20] {
                    effect(stamp, FX_1230_5, JOINT_4, None, 30);
                }
            }
            for stamp in arcs.step_by(18) {
                effect(stamp, FX_1230_11, JOINT_4, Some([0., 150., 100.]), 30);
            }
            for stamp in flashes.step_by(10) {
                effect(stamp, FX_1230_12, JOINT_4, Some([0., 100., 100.]), 30);
            }
            let (left, right) = if clip == 178 {
                (FX_1230_7, FX_1230_9)
            } else {
                (FX_1230_6, FX_1230_8)
            };
            for (delay, route) in [(0, left), (10, FX_1230_7), (10, right), (20, FX_1230_9)] {
                effect(wing + delay, route, JOINT_26, None, 30);
            }
        }
        126 | 127 | 174 | 189 | 194 | 199 => {
            let stamp = match clip {
                126 => 32,
                127 => 38,
                174 => 60,
                199 => 260,
                _ => 30,
            };
            let leading = if clip == 194 { JOINT_8 } else { JOINT_15 };
            for joint in [JOINT_8, JOINT_15, JOINT_37, JOINT_43] {
                let life = if matches!(clip, 174 | 199) {
                    150
                } else if joint == leading {
                    40
                } else {
                    21
                };
                effect(stamp, FX_1231_9, joint, None, life);
            }
        }
        183 => {
            for stamp in (130..=200).step_by(10) {
                effect(stamp, FX_1231_21, JOINT_21, Some([0., -50., 100.]), 0);
            }
        }
        // 81B43A04 is specific to death. A monster in a pitfall
        // can also use clip 115 during a control reaction.
        113 | 115 if ctx.current_action().group == 11 => {
            let (flash, burst, route) = if clip == 115 {
                (24, 182, FX_1232_8)
            } else {
                (4, 180, FX_1232_4)
            };
            effect(flash, FX_1232_12, JOINT_4, Some([0., 150., 0.]), 150);
            if (first..end).contains(&burst)
                && let Some(mut p) = super::joint_at_simulation_root(ctx, JOINT_26)
            {
                p[1] = ctx
                    .character()
                    .floor_at(ctx.simulation_position())
                    .unwrap_or_else(|| ctx.ground_height());
                super::fx(ctx, route, p, 1.);
                super::thunderbugs::stationary(ctx, child_tracks(route), p, 0.);
            }
        }
        _ => {}
    }
}

fn anchor(ctx: &MonsterContext<'_>, row: &MotionEffect) -> Option<Anchor> {
    if row.flags & 2 != 0 {
        let parent = ctx.character().particle_parent()?;
        return Some(Anchor::Joint {
            parent,
            joint: row.joint as i16,
            offset: Some(row.offset),
        });
    }
    if row.flags == 8 && row.joint == JOINT_0 as u16 && row.offset == [0.; 3] {
        let [x, _, z] = ctx.simulation_position();
        return Some(Anchor::World([x, ctx.ground_height(), z], 0));
    }
    let m = ctx.character().joint_transform(row.joint)?;
    let mut pos = particle::transform_offset(&m, row.offset);
    if row.flags & 8 != 0 {
        pos[1] = ctx
            .character()
            .floor_at(pos)
            .unwrap_or_else(|| ctx.ground_height());
    }
    // 0x80 derives direction from the joint's forward axis at birth.
    let dir = Bearing::between_xz((0., 0.), (m[8], m[10]));
    let pitch = Bearing::between_xz((0., 0.), (-m[9], dir.distance)).yaw;
    Some(Anchor::RotatedWorld(
        pos,
        [pitch.units(), dir.yaw.units(), 0],
    ))
}
