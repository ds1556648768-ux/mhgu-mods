//! Clip 168. Shell 249 flies from the floor between the claws. Shell 250
//! takes its last position. Both use the same 30 Hz clock as 81E65444.
use crate::{combat::at_floor, particle::Effect, port::*, with_state};
use mhgu_sdk::{
    geometry::Angle,
    monster::{context::MonsterContext, world::WorldAttack},
    particle::Anchor,
    scene::random_u32,
};

pub struct Orb {
    origin: [f32; 3],
    yaw: u16,
    sample: u16,
    contact: Option<u32>,
    effect: Option<Effect>,
}

impl Orb {
    pub fn launch(ctx: &mut MonsterContext<'_>, elapsed: f32) {
        if !ctx.in_active_area() {
            return;
        }
        let (Some(left), Some(right)) = (
            ctx.character().joint_position(JOINT_12 as u16),
            ctx.character().joint_position(JOINT_22 as u16),
        ) else {
            return;
        };
        let origin = at_floor(ctx, core::array::from_fn(|i| (left[i] + right[i]) * 0.5));
        let yaw = ctx.yaw();
        let mut orb = Self {
            origin,
            yaw,
            sample: 116,
            contact: None,
            effect: None,
        };
        let position = orb.position(116);
        orb.contact = ctx.spawn_world_attack(&WorldAttack {
            row: ATTACK_STORM_COLUMN.0,
            position,
            yaw,
            scale: 1.,
            delay: 0.,
            elapsed,
            damage_flags: 0,
        });
        // Only the first definition (mesh 47) is the long-lived shell.
        orb.effect = Effect::follow(FX_164_10, Anchor::World(origin, yaw), 1);
        orb.advance(ctx);
        with_state(ctx, |s| s.attacks.orb = Some(orb));
    }

    fn position(&self, sample: u16) -> [f32; 3] {
        // The first integration is on the launch tick. Gravity is applied
        // before movement. 230 switches rows before the next integration.
        let ticks = 1. + f32::from((sample - 116) / 2);
        let (speed, gravity) = STORM_MOTION;
        let (down, forward) = Angle::from_units(0xc38f).sin_cos();
        let distance = speed * forward * ticks;
        let height = ticks * (-speed * down + gravity * (ticks + 1.) * 0.5);
        let (sin, cos) = Angle::from_units(self.yaw).sin_cos();
        let [x, y, z] = self.origin;
        [x + sin * distance, y + height, z + cos * distance]
    }

    fn advance(&mut self, ctx: &MonsterContext<'_>) {
        let sample = (ctx.character().motion_sample() as u16).min(228);
        while self.sample + 2 <= sample {
            self.sample += 2;
            crate::combat::move_sphere(ctx, self.contact, self.position(self.sample), false);
        }
        if let Some(fx) = &self.effect {
            fx.move_to(self.position(self.sample), [0, self.yaw, 0]);
        }
    }

    pub fn update(ctx: &MonsterContext<'_>, active: bool) {
        let Some(mut orb) = with_state(ctx, |s| s.attacks.orb.take()) else {
            return;
        };
        if !active || ctx.entering_action() || !ctx.in_active_area() || ctx.health().0 == 0 {
            if let Some(id) = orb.contact {
                ctx.cancel_world_attack(id);
            }
            return;
        }
        orb.advance(ctx);
        with_state(ctx, |s| s.attacks.orb = Some(orb));
    }

    pub fn finish(ctx: &MonsterContext<'_>) {
        let Some(orb) = with_state(ctx, |s| s.attacks.orb.take()) else {
            return;
        };
        if let Some(id) = orb.contact {
            ctx.cancel_world_attack(id);
        }
        let anchor = Anchor::World(orb.position(228), orb.yaw);
        drop(orb);
        unsafe { EFFECTS.emit(FX_164_11, anchor) };
    }
}

// 81FA57EC initializes ten instances per claw. 81FA36BE advances each
// instance independently, including after a motion change.
pub struct Shard {
    effect: Effect,
    position: [f32; 3],
    velocity: [f32; 3],
    angles: [u16; 3],
    spin: u16,
    bounces: u32,
    age: f32,
    ticks: u8,
}

impl Shard {
    pub fn update(&mut self, ctx: &MonsterContext<'_>, frames: f32) -> bool {
        self.age += frames;
        while 2. * f32::from(self.ticks) <= self.age {
            if self.ticks >= 150 {
                return false;
            }
            self.ticks += 1;
            for (pos, v) in self.position.iter_mut().zip(self.velocity) {
                *pos += v;
            }
            self.velocity[1] -= 9.8;
            self.angles[2] = self.angles[2].wrapping_add(self.spin);
            let [x, y, z] = self.position;
            let floor = ctx
                .character()
                .floor_at([x, y + 500., z])
                .unwrap_or_else(|| ctx.ground_height());
            if y <= floor {
                if self.bounces == 0 {
                    return false;
                }
                self.bounces -= 1;
                self.position[1] = floor;
                self.velocity[1] *= -0.5;
            }
        }
        self.effect.move_to(self.position, self.angles);
        true
    }
}

pub fn dust(ctx: &MonsterContext<'_>, position: [f32; 3], elapsed: f32) {
    let roll = || unsafe { random_u32() };
    for i in 0..10 {
        let bounces = roll() % 3;
        let scale = 3. * (1. + (roll() & 1023) as f32 * 0.001);
        let side = if i < 5 { 80. } else { 160. };
        let horizontal = || side * ((roll() & 1023) as f32 - 512.) * 0.001;
        let velocity = [
            horizontal(),
            2. * (100. + 70. * (roll() & 1023) as f32 * 0.001) / scale,
            horizontal(),
        ];
        let angles = core::array::from_fn(|_| roll() as u16);
        let spin = ((roll() & 4095) as i32 - 2047) as u16;
        let Some(effect) = Effect::new(
            FX_COMMON_73,
            Anchor::ScaledWorld {
                position,
                angles,
                scale,
            },
        ) else {
            continue;
        };
        let mut shard = Shard {
            effect,
            position,
            velocity,
            angles,
            spin,
            bounces,
            age: 0.,
            ticks: 0,
        };
        if shard.update(ctx, elapsed) {
            with_state(ctx, |s| s.attacks.debris.push(shard));
        }
    }
}
