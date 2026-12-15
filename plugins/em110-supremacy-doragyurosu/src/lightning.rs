//! Class 62. 81E5CF94 binds the shell to the current motion. 81E67718
//! advances its length track independently of playback speed.
use crate::{BASE, PLUS, combat::at_floor, particle::Effect, port::*, with_state};
use alloc::vec::Vec;
use mhgu_sdk::{
    geometry::{Angle, Bearing},
    monster::{context::MonsterContext, world::WorldAttack},
    particle::Anchor,
    scene::random_u32,
};

pub struct Beam {
    clip: u16,
    joint: u16,
    pitch: Angle,
    reach: f32,
    grow: bool,
    life: f32,
    age: f32,
    contact: Option<u32>,
    beams: Vec<Effect>,
    sparks: &'static [(u32, usize)],
}

impl Beam {
    pub fn start(ctx: &mut MonsterContext<'_>, clip: u16, elapsed: f32) {
        let awake = with_state(ctx, |s| s.awake);
        let (row, joint, pitch, reach, life, route) = match clip {
            156 => (
                ATTACK_SLIDE_BEAM,
                JOINT_50,
                0x18e4,
                SLIDE_REACH,
                126,
                FX_142_15,
            ),
            163 if !awake => (ATTACK_TRIPLE_BEAM, JOINT_51, 0, TRIPLE_REACH, 20, FX_142_15),
            163 => (ATTACK_STORM_HEAD_AWAKE, JOINT_51, 0, 4000., 20, FX_164_20),
            168 if !awake => (ATTACK_STORM_HEAD, JOINT_51, 0xf8e5, 4000., 18, FX_164_14),
            168 => (
                ATTACK_STORM_HEAD_AWAKE,
                JOINT_51,
                0xf8e5,
                4000.,
                18,
                FX_164_20,
            ),
            _ => return,
        };
        if !ctx.in_active_area() || elapsed >= 2. * life as f32 {
            return;
        }
        let Some(origin) = ctx.character().joint_position(joint as u16) else {
            return;
        };
        let mut beam = Self {
            clip,
            joint: joint as u16,
            pitch: Angle::from_units(pitch),
            reach,
            grow: clip == 156 || clip == 163 && !awake,
            life: 2. * life as f32,
            age: elapsed,
            beams: Vec::new(),
            sparks: if route == FX_164_20 {
                BREATH_SPARKS
            } else {
                &[]
            },
            contact: ctx.spawn_world_attack(&WorldAttack {
                row: row.0,
                position: origin,
                yaw: ctx.yaw(),
                scale: 1.,
                delay: 0.,
                elapsed,
                damage_flags: 0,
            }),
        };
        beam.submit(ctx, origin, true, false, route);
        with_state(ctx, |s| s.attacks.beam = Some(beam));
    }

    fn submit(
        &mut self,
        ctx: &MonsterContext<'_>,
        origin: [f32; 3],
        draw: bool,
        sound: bool,
        route: usize,
    ) {
        let yaw = if self.clip == 156 {
            ctx.character()
                .joint_transform(self.joint)
                .filter(|m| m[8] * m[8] + m[10] * m[10] > f32::EPSILON)
                .map(|m| Bearing::between_xz((0., 0.), (m[8], m[10])).yaw)
                .unwrap_or_else(|| Angle::from_units(ctx.yaw()))
        } else {
            Angle::from_units(ctx.yaw())
        };
        let (sin, cos) = yaw.sin_cos();
        let (down, horizontal) = self.pitch.sin_cos();
        let length = self.reach
            * if self.grow {
                (self.age / 10.).min(1.)
            } else {
                1.
            };
        let end = [
            origin[0] + sin * length * horizontal,
            origin[1] - down * length,
            origin[2] + cos * length * horizontal,
        ];
        if let Some(id) = self.contact {
            // Reset last frame's sweep first. A rotating beam joins the current
            // muzzle and tip, never two successive tip positions.
            ctx.sustain_world_attack(id, origin);
            ctx.sustain_world_attack_swept(id, end);
        }
        // 81E5D7C2 uses the live shell pose. Row 253 has zero extra
        // translation in the offset table at 82774A90.
        let angles = [self.pitch.units(), yaw.units(), 0];
        let anchor = Anchor::RotatedWorld(origin, angles);
        for beam in &self.beams {
            beam.move_to(origin, angles);
        }
        if draw {
            if let Some(effect) = Effect::new(route, anchor) {
                self.beams.push(effect);
            }
            if self.clip == 156 {
                let ground = at_floor(ctx, end);
                if end[1] <= ground[1] {
                    unsafe { EFFECTS.emit(FX_142_16, Anchor::World(ground, yaw.units())) };
                }
            }
        }
        while let Some((&(at, child), tail)) = self.sparks.split_first() {
            if self.age < at as f32 {
                break;
            }
            unsafe { EFFECTS.emit(child, anchor) };
            self.sparks = tail;
        }
        if sound {
            BASE.play_monster_at(ctx, 60, end);
        }
    }

    pub fn cancel(self, ctx: &MonsterContext<'_>) {
        if let Some(id) = self.contact {
            ctx.cancel_world_attack(id);
        }
    }
}

pub fn update(ctx: &mut MonsterContext<'_>, clip: u16, frames: f32) {
    let Some(mut beam) = with_state(ctx, |s| s.attacks.beam.take()) else {
        return;
    };
    beam.age += frames;
    if ctx.entering_action()
        || beam.clip != clip
        || beam.age >= beam.life
        || ctx.health().0 == 0
        || !ctx.in_active_area()
    {
        beam.cancel(ctx);
        return;
    }
    let Some(origin) = ctx.character().joint_position(beam.joint) else {
        beam.cancel(ctx);
        return;
    };
    let clock = with_state(ctx, |s| s.body_clock);
    let crosses = |period| clip == 156 && clock % period + frames >= period;
    beam.submit(ctx, origin, crosses(20.), crosses(12.), FX_142_15);
    with_state(ctx, |s| s.attacks.beam = Some(beam));
}

// 81D5DB92: one expanding cone, with every third native tick skipped.
// Clip 166 has unit playback speed; the marker cursor handles skipped samples.
pub fn fan(ctx: &mut MonsterContext<'_>, stamp: u32, elapsed: f32) {
    if !ctx.in_active_area() {
        return;
    }
    let progress = (stamp - 290) as f32 / 110.;
    let spread = 30. + progress * 80.;
    let roll = (crate::network::roll(ctx, stamp) & 255) as f32 / 255.;
    let yaw = Angle::from_units(ctx.yaw()).offset(((roll - 0.5) * spread * 65536. / 360.) as i32);
    let (sin, cos) = yaw.sin_cos();
    let [x, y, z] = ctx.simulation_position();
    let distance = 500. + progress * 4500.;
    let position = at_floor(ctx, [x + distance * sin, y, z + distance * cos]);
    ctx.world_attack_at(ATTACK_FAN_BOLT.0, position, 3., 0., elapsed);
    let route = [FX_164_3, FX_164_4, FX_164_5][unsafe { random_u32() } as usize % 3];
    unsafe { EFFECTS.emit(route, Anchor::World(position, 0)) };
    if stamp == 290 || stamp == 350 {
        PLUS.play_monster_at(ctx, 13, position);
    }
}
