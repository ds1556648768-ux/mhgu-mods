//! Motion-indexed PAC effects (81F4A8D2) and the two normal discharge
//! controllers (81FF6B00, 81FF6E36). Neither controls damage windows.
use crate::{combat::at_floor, port::*, with_state};
use mhgu_sdk::{
    geometry::Bearing,
    monster::context::MonsterContext,
    particle::{self, Anchor},
    scene::random_u32,
};

#[derive(Default)]
pub struct Effects {
    cursor: usize,
    burst: Option<Burst>,
}

pub fn update(ctx: &MonsterContext<'_>, clip: u16, frames: f32) {
    let rows = motion_effects(clip);
    let sample = ctx.character().motion_sample();
    let (due, burst) = with_state(ctx, |s| {
        let state = &mut s.effects;
        if ctx.entering_action() {
            *state = Effects::default();
            return (&rows[..0], None);
        }
        let start = state.cursor;
        while state.cursor < rows.len() && sample >= f32::from(rows[state.cursor].frame) {
            state.cursor += 1;
        }
        (&rows[start..state.cursor], state.burst.take())
    });
    if !ctx.in_active_area() || ctx.health().0 == 0 {
        return;
    }
    for row in due {
        let MotionEffect {
            joint,
            offset,
            flags,
            route,
            ..
        } = *row;
        let anchor = if flags & 2 != 0 {
            // 81F4D5BC keeps sampling the joint for these short definitions.
            let Some(parent) = ctx.character().particle_parent() else {
                continue;
            };
            Anchor::Joint {
                parent,
                joint: joint as i16,
                offset: Some(offset),
            }
        } else {
            let Some(m) = ctx.character().joint_transform(joint) else {
                continue;
            };
            let mut pos = particle::transform_offset(&m, offset);
            if flags & 8 != 0 {
                pos = at_floor(ctx, pos);
            }
            if flags & 0x20 != 0 {
                let dir = Bearing::between_xz((0., 0.), (m[8], m[10]));
                let pitch = Bearing::between_xz((0., 0.), (-m[9], dir.distance)).yaw;
                Anchor::RotatedWorld(pos, [pitch.units(), dir.yaw.units(), 0])
            } else {
                Anchor::World(pos, 0)
            }
        };
        unsafe { EFFECTS.emit(route, anchor) };
    }
    if let Some(burst) = burst {
        burst.update(ctx, frames);
    }
}

fn angle() -> u16 {
    (((unsafe { random_u32() } % 360) * 65536 + 180) / 360) as u16
}

fn jitter(width: u32) -> f32 {
    (unsafe { random_u32() } % width) as f32 - (width / 2) as f32
}

fn draw<const N: usize>(routes: [usize; N], position: [f32; 3], angles: [u16; 3], scale: f32) {
    let index = if N == 1 {
        0
    } else {
        (unsafe { random_u32() }) as usize % N
    };
    unsafe {
        EFFECTS.emit(
            routes[index],
            Anchor::ScaledWorld {
                position,
                angles,
                scale,
            },
        )
    };
}

struct Burst {
    origin: [f32; 3],
    age: f32,
    next: u8,
}

const FLAT: [u16; 3] = [0xc000, 0, 0];

pub fn begin(ctx: &MonsterContext<'_>, elapsed: f32) {
    if !ctx.in_active_area() {
        return;
    }
    let origin = ctx.simulation_position();
    let [x, y, z] = origin;
    // 81D57A0E adds 50 before selector 21 adds another 50.
    draw(FX_COMMON_BLAST_21, [x, y + 100., z], FLAT, 7.5);
    let mut floor = at_floor(ctx, origin);
    floor[1] += 10.;
    draw(FX_COMMON_BLAST_93, floor, FLAT, 1.2);
    Burst {
        origin,
        age: 0.,
        next: 0,
    }
    .update(ctx, elapsed);
}

impl Burst {
    fn update(mut self, ctx: &MonsterContext<'_>, frames: f32) {
        self.age += frames;
        while self.next < 10 && 2. * f32::from(self.next) <= self.age {
            self.step(ctx, self.next);
            self.next += 1;
        }
        if self.next < 10 {
            with_state(ctx, |s| s.effects.burst = Some(self));
        }
    }

    fn step(&self, ctx: &MonsterContext<'_>, tick: u8) {
        // 81FF6E36 stays at the original actor position. 81FF6B00
        // independently reads the live joint every 30 Hz tick.
        match tick {
            0 => {
                draw(FX_COMMON_BLAST_20, self.origin, [0; 3], 1.5);
                draw(FX_COMMON_BLAST_14, self.origin, [0, 0, angle()], 1.5);
            }
            3 => {
                draw(FX_COMMON_BLAST_18, self.origin, [0; 3], 1.5);
                draw(FX_COMMON_BLAST_19, self.origin, [0, angle(), 0], 1.5);
                draw(FX_COMMON_BLAST_22, self.origin, [0; 3], 1.5);
            }
            _ => {}
        }
        let Some(pos) = ctx.character().joint_position(JOINT_24 as u16) else {
            return;
        };
        match tick {
            0 => {
                draw(FX_COMMON_BLAST_38, pos, [0; 3], 2.);
                draw(FX_COMMON_BLAST_39, pos, [0; 3], 2.);
                draw(FX_COMMON_BLAST_43, pos, [0; 3], 2.);
                let ground = at_floor(ctx, pos);
                for scale in [2., 2.5, 1.5] {
                    draw(FX_COMMON_BLAST_89, ground, FLAT, scale);
                }
                draw(FX_COMMON_BLAST_90, ground, FLAT, 2.);
            }
            2 => {
                draw(FX_COMMON_BLAST_35, pos, [0, angle(), 0], 2.);
                draw(FX_COMMON_BLAST_36, pos, [angle(), angle(), angle()], 2.);
                draw(FX_COMMON_BLAST_37, pos, [0; 3], 2.);
                draw(FX_COMMON_BLAST_41, pos, [0, 0, angle()], 2.);
            }
            4 => draw(FX_COMMON_BLAST_40, pos, FLAT, 2.),
            5..=9 => {
                for _ in 0..4 {
                    let p = pos.map(|x| x + jitter(2400));
                    draw(FX_COMMON_BLAST_42, p, [0, 0, angle()], 2.);
                }
            }
            _ => {}
        }
        for _ in 0..4 {
            let [x, y, z] = pos;
            let [x, h, z] = at_floor(ctx, [x + jitter(1600), y, z + jitter(1600)]);
            draw(
                FX_COMMON_BLAST_87,
                [x + jitter(400), h, z + jitter(400)],
                [0, 0, angle()],
                2.,
            );
        }
    }
}
