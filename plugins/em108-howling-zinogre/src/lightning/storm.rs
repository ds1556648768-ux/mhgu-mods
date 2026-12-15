//! Detached fan waves, the sustained dome and its falling bolts.
use super::{OwnedEffect, fx, fx_yaw, port, state};
use alloc::vec::Vec;
use mhgu_sdk::{
    geometry::Angle,
    monster::{context::MonsterContext, world::WorldAttack},
    particle::Anchor,
};

const DROP: port::ActionRow = port::EMD[192];
pub(super) const DROP_FRAME: u32 = DROP.shorts[0] as u32;
const FAN: port::ActionRow = port::EMD[199];

#[derive(Clone, Copy)]
pub(super) struct Fan {
    origin: [f32; 3],
    yaw: u16,
    second: bool,
    age: f32,
    next: u32,
}
impl Fan {
    pub(super) fn advance(&mut self, ctx: &mut MonsterContext<'_>, delta: f32) -> bool {
        self.age += delta;
        let fan = *self;
        let [spacing, first_life, second_life, _] = FAN.floats;
        let [rays, interval, _, arc] = FAN.shorts;
        let interval = interval.max(1) as u32;
        let life = if fan.second { second_life } else { first_life } as u32;
        let effective = life.saturating_sub(1);
        let total = effective / interval;
        let first_age = 2 * (effective % interval);
        let end = if fan.age < first_age as f32 {
            0
        } else {
            ((fan.age as u32 - first_age) / (2 * interval) + 1).min(total)
        };
        self.next = end;
        let rays = rays.max(2);
        // 81E19D50 rounds the half-angle and step independently, then
        // accumulates the step in the engine's 16-bit angle units.
        let arc = arc.max(1);
        let units = |degrees: i16| (i32::from(degrees) * 65536 + 180) / 360;
        let start = Angle::from_units(fan.yaw).offset(-units(arc / 2));
        let stride = units(arc / (rays - 1));
        let (row, route, step) = if fan.second {
            (port::ATTACK_FAN_35, port::FX_1233_14, 2.)
        } else {
            (port::ATTACK_FAN_33, port::FX_1233_13, 1.)
        };
        for wave in fan.next..end {
            let fire_age = first_age + 2 * wave * interval;
            let late = fan.age - fire_age as f32;
            if late >= 2. + 2. * row.1 as f32 {
                continue;
            }
            for ray in 0..rays {
                let angle = start.offset(i32::from(ray) * stride);
                let (sin, cos) = angle.sin_cos();
                let distance = spacing * step * wave as f32;
                let mut p = [
                    fan.origin[0] + distance * sin,
                    1000.,
                    fan.origin[2] + distance * cos,
                ];
                if let Some(floor) = ctx.character().floor_at(p) {
                    p[1] = floor;
                    ctx.world_attack_at(row.0, p, port::shell_scale(row), 0., late);
                    if late < 2. {
                        fx_yaw(ctx, route, p, 1., fan.yaw);
                        if fan.second {
                            crate::sound::one_of(ctx, [32, 33], p);
                            crate::sound::one_of(ctx, [37, 34], p);
                        } else {
                            crate::sound::one_of(ctx, [35, 36], p);
                        }
                    }
                }
            }
        }
        end < total
    }
}

#[derive(Default)]
pub(super) struct Storm {
    wall: Vec<u32>,
    dome: Option<(OwnedEffect, super::thunderbugs::Cloud)>,
    center: [f32; 3],
    drops: Vec<FallingBolt>,
}
struct FallingBolt {
    trail: OwnedEffect,
    position: [f32; 3],
    speed: f32,
    wait: u32,
    remainder: f32,
    handle: Option<u32>,
}

fn ground(ctx: &MonsterContext<'_>, mut p: [f32; 3]) -> Option<[f32; 3]> {
    p[1] = ctx.character().floor_at(p)?;
    Some(p)
}
pub(super) fn marker(ctx: &mut MonsterContext<'_>, clip: u16, frame: u32, late: f32) {
    if clip == 199 && matches!(frame, 110 | 206) {
        // 81B479A2 uses actor+172, which can be ahead of the displayed root.
        let yaw = ctx.yaw();
        let p = crate::turn::offset(
            ctx.simulation_position(),
            Angle::from_units(yaw),
            FAN.floats[3],
        );
        let mut fan = Fan {
            origin: p,
            yaw,
            second: frame == 206,
            age: late,
            next: 0,
        };
        if fan.advance(ctx, 0.) {
            state(ctx, |s| s.fans.push(fan));
        }
    }
    if clip == 191 && frame == 70 {
        let [x, _, z] = ctx.simulation_position();
        let Some(center) = ground(ctx, [x, 500., z]) else {
            return;
        };
        let mut handles = Vec::new();
        for i in 0..36 {
            let yaw = ((i * 65536 + 18) / 36) as u16;
            if let Some(id) = ctx.spawn_world_attack(&WorldAttack {
                row: port::ATTACK_WALL.0,
                yaw,
                position: center,
                scale: port::shell_scale(port::ATTACK_WALL),
                delay: 0.,
                elapsed: late.min(port::DELAY_WALL),
                damage_flags: 0,
            }) {
                handles.push(id);
            }
        }
        let dome = (late < 2. && ctx.in_active_area()).then(|| {
            let (parent, _) = OwnedEffect::emit(
                port::FX_1233_0,
                Anchor::ScaledWorld {
                    position: center,
                    angles: [0; 3],
                    scale: 1.,
                },
            );
            let mut cloud = super::thunderbugs::Cloud::new(center, port::CHILDREN_1233_0, false);
            cloud.advance(ctx, late);
            (parent, cloud)
        });
        let previous = state(ctx, |s| {
            s.storm.dome = dome;
            s.storm.center = center;
            core::mem::replace(&mut s.storm.wall, handles)
        });
        for old in previous.into_iter().flatten() {
            ctx.cancel_world_attack(old);
        }
    }
    if clip == 192 && frame == 20 {
        let previous = state(ctx, |s| {
            s.storm.dome = None;
            core::mem::take(&mut s.storm.wall)
        });
        for old in previous.into_iter().flatten() {
            ctx.cancel_world_attack(old);
        }
    }
    if clip == 192 && frame == DROP_FRAME {
        let origin = ctx.simulation_position();
        let yaw = ctx.yaw();
        let mut drops = Vec::new();
        for (i, (radius, delay)) in port::PLACEMENT_STORM.into_iter().enumerate() {
            let angle = yaw.wrapping_add(((i * 65536 + 5) / 10) as u16);
            let (sin, cos) = Angle::from_units(angle).sin_cos();
            let Some(mut position) = ground(
                ctx,
                [
                    origin[0] + sin * radius as f32,
                    1000.,
                    origin[2] + cos * radius as f32,
                ],
            ) else {
                continue;
            };
            position[1] += DROP.floats[0];
            let mut drop = FallingBolt {
                trail: OwnedEffect::default(),
                position,
                speed: DROP.floats[1],
                wait: delay as u32,
                remainder: 0.,
                handle: None,
            };
            // 81E1B136 dispatches 81E19116 on the creation tick.
            if drop.tick(ctx, late + 2.) {
                drop.handle = ctx.spawn_world_attack(&WorldAttack {
                    row: port::ATTACK_FALLING.0,
                    yaw: angle,
                    position: drop.position,
                    scale: port::shell_scale(port::ATTACK_FALLING),
                    delay: (2. * drop.wait as f32 - drop.remainder).max(0.),
                    elapsed: 0.,
                    damage_flags: 0,
                });
                drop.trail = if ctx.in_active_area() {
                    OwnedEffect::emit_routes(
                        &port::FALLING_PARTICLES,
                        Anchor::ScaledWorld {
                            position: drop.position,
                            angles: [0, angle, 0],
                            scale: 1.,
                        },
                    )
                    .0
                } else {
                    OwnedEffect::default()
                };
                drops.push(drop);
            }
        }
        state(ctx, |s| s.storm.drops.extend(drops));
    }
}
impl FallingBolt {
    fn tick(&mut self, ctx: &mut MonsterContext<'_>, delta: f32) -> bool {
        self.remainder += delta;
        let ticks = (self.remainder / 2.) as u32;
        self.remainder -= 2. * ticks as f32;
        for tick in 0..ticks {
            if self.wait > 0 {
                self.wait -= 1;
                // 81E19C36 integrates the first step as soon as the wait reaches zero.
                if self.wait > 0 {
                    continue;
                }
            }
            self.position[1] += self.speed;
            self.speed += DROP.floats[2];
            let floor = ctx
                .character()
                .floor_at(self.position)
                .unwrap_or(ctx.ground_height());
            if self.position[1] <= floor {
                self.position[1] = floor;
                if let Some(id) = self.handle {
                    ctx.cancel_world_attack(id);
                }
                let late = 2. * (ticks - tick - 1) as f32 + self.remainder;
                ctx.world_attack_at(
                    port::ATTACK_IMPACT.0,
                    self.position,
                    port::shell_scale(port::ATTACK_IMPACT),
                    0.,
                    late,
                );
                if late < 2. {
                    fx(ctx, port::FX_1233_10, self.position, 1.);
                    crate::sound::one_of(ctx, [32, 33], self.position);
                    crate::sound::one_of(ctx, [35, 36], self.position);
                }
                return false;
            }
        }
        if !ctx.in_active_area() {
            self.trail = OwnedEffect::default();
        } else {
            self.trail.move_to(self.position, None);
        }
        if let Some(id) = self.handle {
            ctx.sustain_world_attack(id, self.position);
        }
        true
    }
}
impl Storm {
    pub(super) fn update(
        &mut self,
        ctx: &mut MonsterContext<'_>,
        clip: Option<u16>,
        delta: f32,
    ) -> bool {
        if ctx.health().0 == 0 {
            for id in self
                .wall
                .drain(..)
                .chain(self.drops.drain(..).filter_map(|d| d.handle))
            {
                ctx.cancel_world_attack(id);
            }
            return false;
        }
        let keep_wall = clip == Some(191)
            || (clip == Some(192)
                && (ctx.entering_action() || ctx.character().motion_sample() < 20.));
        if keep_wall {
            if !ctx.in_active_area() {
                self.dome = None;
            } else if let Some((_, cloud)) = &mut self.dome {
                cloud.advance(ctx, delta);
            }
            for &id in &self.wall {
                ctx.sustain_world_attack(id, self.center);
            }
        } else {
            self.dome = None;
            for id in self.wall.drain(..) {
                ctx.cancel_world_attack(id);
            }
        }
        self.drops.retain_mut(|d| d.tick(ctx, delta));
        true
    }
}
