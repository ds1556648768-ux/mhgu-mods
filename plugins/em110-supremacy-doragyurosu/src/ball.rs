//! Independent clip-110 projectile, from Vita 81E59578 / 81E596E0.

use crate::particle::Effect;
use crate::{BASE, port::*};
use mhgu_sdk::{
    geometry::Angle,
    monster::{context::MonsterContext, world::WorldAttack},
    particle::Anchor,
    scene::random_u32,
};

pub struct Ball {
    contact: Option<u32>,
    launch: [f32; 3],
    angles: [u16; 3],
    velocity: [f32; 2],
    age: f32,
    ticks: u16,
    offset: [f32; 2],
    effect: Option<Effect>,
}

impl Ball {
    pub fn launch(ctx: &mut MonsterContext<'_>, elapsed: f32) {
        if !ctx.in_active_area() {
            return;
        }
        let (sin, cos) = Angle::from_units(ctx.yaw()).sin_cos();
        let claws = [JOINT_12, JOINT_22].map(|joint| ctx.character().joint_position(joint as u16));
        for position in claws.into_iter().flatten() {
            let floor = crate::combat::at_floor(ctx, position);
            unsafe { EFFECTS.emit(FX_COMMON_BALL_LAUNCH, Anchor::World(floor, 0)) };
        }
        for (i, (claw, turn, scale)) in [
            (0, -727, 11.),
            (1, 728, 11.),
            (0, 182, 8.),
            (1, -181, 8.),
            (0, -2730, 10.),
            (1, 2731, 10.),
        ]
        .into_iter()
        .enumerate()
        {
            let Some(mut launch) = claws[claw] else {
                continue;
            };
            launch[0] += 40. * cos;
            launch[2] -= 40. * sin;
            let angles = [
                ctx.pitch().wrapping_add(546),
                ctx.yaw().wrapping_add(turn as u16),
                0,
            ];
            let contact = ctx.spawn_world_attack(&WorldAttack {
                row: ATTACK_LIGHTNING_BALL.0,
                yaw: angles[1],
                position: launch,
                scale: 1.,
                delay: 0.,
                elapsed: 0.,
                damage_flags: 0,
            });
            let velocity = [
                13. + 0.1 * (crate::network::roll(ctx, 2 * i as u32) % 40) as f32,
                177.6 + (crate::network::roll(ctx, 2 * i as u32 + 1) % 10) as f32,
            ];
            let effect = Effect::new(
                FX_COMMON_41,
                Anchor::ScaledWorld {
                    position: launch,
                    angles,
                    scale,
                },
            );
            let mut ball = Self {
                contact,
                launch,
                angles,
                velocity,
                age: 0.,
                ticks: 0,
                offset: [0.; 2],
                effect,
            };
            if ball.advance(ctx, elapsed, false) {
                crate::with_state(ctx, |s| s.balls.push(ball));
            }
        }
    }

    pub fn update(&mut self, ctx: &mut MonsterContext<'_>, frames: f32) -> bool {
        self.advance(ctx, frames, true)
    }

    fn advance(&mut self, ctx: &mut MonsterContext<'_>, frames: f32, swept: bool) -> bool {
        self.age += frames;
        let due = (self.age * 0.5) as u32 + 1;
        let (p_sin, p_cos) = Angle::from_units(self.angles[0]).sin_cos();
        let (y_sin, y_cos) = Angle::from_units(self.angles[1]).sin_cos();
        while u32::from(self.ticks) < due {
            if self.ticks == 120 {
                if let Some(id) = self.contact {
                    ctx.cancel_world_attack(id);
                }
                return false;
            }
            self.ticks += 1;
            // 81E597AC adds each adjusted velocity to the local displacement at +280.
            let t = 0.2 * f32::from(self.ticks);
            self.offset[0] += self.velocity[0] - t * t;
            self.offset[1] += (self.velocity[1] - t * t).max(0.);
            let [vertical, depth] = self.offset;
            let forward = depth * p_cos + vertical * p_sin;
            let mut position = [
                self.launch[0] + forward * y_sin,
                self.launch[1] + vertical * p_cos - depth * p_sin,
                self.launch[2] + forward * y_cos,
            ];
            if let Some(floor) = ctx.character().floor_at(position)
                && position[1] < floor
            {
                position[1] = floor;
                let yaw = unsafe { random_u32() } as u16;
                unsafe {
                    EFFECTS.emit(FX_COMMON_74, Anchor::World(position, yaw));
                    EFFECTS.emit(FX_COMMON_139, Anchor::World(position, yaw));
                }
                BASE.play_monster_at(ctx, 54, position);
                if let Some(id) = self.contact {
                    ctx.cancel_world_attack(id);
                }
                return false;
            }
            if let Some(id) = self.contact
                && !(swept && ctx.sustain_world_attack_swept(id, position))
            {
                ctx.sustain_world_attack(id, position);
            }
            if let Some(effect) = &self.effect {
                let spin = self.ticks.wrapping_mul(1820);
                effect.move_to(position, [self.angles[0], self.angles[1], spin]);
            }
        }
        true
    }
}
