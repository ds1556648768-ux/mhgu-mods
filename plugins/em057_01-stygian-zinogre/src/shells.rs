//! uShell046 (856900, C8A754, C892F0, C8A1FC, C8A4EC). The two
//! parameters passed to C8A1FC are speeds. It returns distance / speed.
use crate::{
    audio::BANK,
    effects::{Effect, on_floor},
    port,
};
use alloc::vec::Vec;
use mhgu_sdk::{
    geometry::{Angle, world_offset},
    monster::{ActionId, context::MonsterContext, world::WorldAttack},
    particle::Anchor,
};

type Point = [f32; 3];

#[derive(Clone, Copy)]
struct Path {
    start: Point,
    bend: Point,
    end: Point,
    speed: [f32; 2],
    life: f32,
    curve: f32,
}

// D27970 initializes only the coordinates. 856900 selects the remaining
// parameters from the same 72-byte rows by rank, volley and side.
#[rustfmt::skip]
const PATHS: [Path;26] = [
    // FEBC18, high
    Path { start: [-400., 300., -300.], bend: [-1000., 250., -500.], end: [-550., 150., 900.], speed: [4., 50.], life: 600., curve: -300. },
    Path { start: [-200., 200., -100.], bend: [-400., 200., -300.], end: [-150., 150., 700.], speed: [2., 50.], life: 600., curve: -500. },
    Path { start: [400., 300., -300.], bend: [1000., 250., -500.], end: [650., 150., 900.], speed: [25., 35.], life: 600., curve: 300. },
    Path { start: [200., 200., -100.], bend: [400., 200., -300.], end: [200., 150., 700.], speed: [20., 35.], life: 600., curve: 500. },
    // FEBD38, high crossfire
    Path { start: [-200., 200., 100.], bend: [-250., 200., 800.], end: [-300., 170., 2000.], speed: [70., 7.], life: 300., curve: 500. },
    Path { start: [-200., 200., 100.], bend: [-700., 200., 600.], end: [-1300., 170., 2000.], speed: [70., 15.], life: 300., curve: 500. },
    Path { start: [200., 200., 100.], bend: [250., 200., 800.], end: [300., 170., 2000.], speed: [70., 7.], life: 300., curve: 500. },
    Path { start: [200., 200., 100.], bend: [700., 200., 600.], end: [1300., 170., 2000.], speed: [70., 15.], life: 300., curve: 500. },
    // FEBE58, G
    Path { start: [-400., 300., -300.], bend: [-1000., 250., -500.], end: [-550., 150., 900.], speed: [6., 35.], life: 600., curve: -300. },
    Path { start: [-200., 200., -100.], bend: [-400., 200., -300.], end: [-150., 150., 700.], speed: [3., 35.], life: 600., curve: -500. },
    Path { start: [400., 300., -300.], bend: [1000., 250., -500.], end: [650., 150., 900.], speed: [6., 35.], life: 600., curve: 300. },
    Path { start: [200., 200., -100.], bend: [400., 200., -300.], end: [200., 150., 700.], speed: [3., 35.], life: 600., curve: 500. },
    // FEBF78, G crossfire
    Path { start: [-200., 200., 100.], bend: [-250., 200., 800.], end: [-300., 170., 2000.], speed: [4.2, 7.], life: 800., curve: 500. },
    Path { start: [-200., 200., 100.], bend: [-700., 200., 600.], end: [-1300., 170., 2000.], speed: [4.5, 15.], life: 800., curve: 500. },
    Path { start: [200., 200., 100.], bend: [250., 200., 800.], end: [300., 170., 2000.], speed: [2.1, 7.], life: 900., curve: 500. },
    Path { start: [200., 200., 100.], bend: [700., 200., 600.], end: [1300., 170., 2000.], speed: [2.25, 15.], life: 900., curve: 500. },
    // FEC098, G follow-ups
    Path { start: [-350., 250., 250.], bend: [-100., 150., 450.], end: [-100., 0., 1300.], speed: [4., 55.], life: 600., curve: -300. },
    Path { start: [-400., 350., 100.], bend: [-550., 250., 350.], end: [-100., 0., 1300.], speed: [2.8, 55.], life: 600., curve: -500. },
    Path { start: [350., 250., 250.], bend: [100., 150., 450.], end: [100., 0., 1300.], speed: [4., 55.], life: 600., curve: 300. },
    Path { start: [400., 350., 100.], bend: [550., 250., 350.], end: [100., 0., 1300.], speed: [2.8, 55.], life: 600., curve: 500. },
    Path { start: [-300., 250., -400.], bend: [-400., 150., -500.], end: [-1300., 0., -500.], speed: [2.6, 55.], life: 600., curve: 300. },
    Path { start: [-450., 350., -150.], bend: [-550., 250., -50.], end: [-1300., 0., -500.], speed: [2., 55.], life: 600., curve: 500. },
    Path { start: [0., 250., 450.], bend: [100., 150., 800.], end: [100., 0., 1700.], speed: [4.5, 55.], life: 600., curve: -300. },
    Path { start: [-200., 350., 300.], bend: [-400., 250., 650.], end: [100., 0., 1700.], speed: [3.8, 55.], life: 600., curve: -500. },
    Path { start: [50., 150., -450.], bend: [200., 150., -650.], end: [-100., 0., -1300.], speed: [3.5, 55.], life: 600., curve: -300. },
    Path { start: [-250., 150., -450.], bend: [-400., 150., -650.], end: [-100., 0., -1300.], speed: [3.5, 55.], life: 600., curve: -500. },
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Aim {
    Fixed,
    AtBend,
    PastHunter,
    Delayed,
}

// C8A754 saves the targeted hunter, not the monster's cached aim point.
// Keep only the roster slot between callbacks and revalidate it at the bend.
fn hunter_position(ctx: &MonsterContext<'_>, slot: u8) -> Option<Point> {
    ctx.hunters_in_area()[usize::from(slot)].filter(|p| p.iter().all(|v| v.is_finite()))
}

fn elevated([x, y, z]: Point) -> Point {
    [x, if y <= 0. { y + 150. } else { y.max(150.) }, z]
}

fn difference(a: Point, b: Point) -> Point {
    core::array::from_fn(|i| a[i] - b[i])
}
fn length([x, y, z]: Point) -> f32 {
    libm::sqrtf(x * x + y * y + z * z)
}
fn along(a: Point, b: Point, t: f32) -> Point {
    core::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

// C8A334 only runs on untargeted bugs in the second leg. Use the
// synchronized action seed so this secondary movement never draws from GU's AI RNG.
struct Drift {
    offset: [f32; 2],
    speed: [f32; 2],
    rate: f32,
    random: u32,
}

impl Drift {
    fn new(row: usize, seed: u16) -> Self {
        let rate = if row < 4 { 50. } else { 3. };
        Self {
            offset: [0.; 2],
            speed: [rate, 0.],
            rate,
            random: (u32::from(seed) << 8) | (row as u32 + 1),
        }
    }

    // Keep the two projections separate. Combining their stores produces
    // VSHLL.I32 #32, which MHGURecomp's ARM interpreter cannot execute.
    #[inline(never)]
    fn project(offset: [f32; 2], radius: f32, length: f32) -> [f32; 2] {
        offset.map(|x| length * x / radius)
    }

    fn advance(&mut self, dt: f32) {
        if dt <= 0. {
            return;
        }
        self.random = self.random.wrapping_mul(1664525).wrapping_add(1013904223);
        if self.random >> 28 == 0 {
            let turn = if self.random & 0x2000 != 0 {
                4096
            } else {
                -4096
            };
            let (sin, cos) = Angle::from_units(0).offset(turn).sin_cos();
            let [x, y] = self.speed;
            self.speed = [x * cos - y * sin, x * sin + y * cos];
        }
        for (x, v) in self.offset.iter_mut().zip(self.speed) {
            *x += v * dt;
        }
        let [x, y] = self.offset;
        let radius = libm::sqrtf(x * x + y * y);
        if radius > 50. {
            self.speed = Self::project(self.offset, radius, -self.rate);
            self.offset = Self::project(self.offset, radius, 50.);
        }
    }
}

struct Flight {
    drift: Option<Drift>,
    path: Path,
    aim: Aim,
    hunter: Option<u8>,
    pos: Point,
    velocity: Point,
    normal: Point,
    time: f32,
    travel: f32,
    stage: u8,
}

impl Flight {
    fn new(ctx: &MonsterContext<'_>, row: usize, aim: Aim, yaw: Angle) -> Self {
        let origin = ctx.simulation_position();
        let mut path = PATHS[row];
        if aim == Aim::Delayed {
            // 855FE4 raises point 2 and clears parameter +60 on both rows.
            path.bend[1] += 300.;
            path.curve = 0.;
        }
        path.start = world_offset(origin, yaw, path.start);
        path.bend = world_offset(origin, yaw, path.bend);
        path.end = world_offset(origin, yaw, path.end);
        let hunter = match aim {
            Aim::Fixed => None,
            Aim::Delayed => {
                if let Some(goal) = ctx
                    .primary_hunter()
                    .and_then(|slot| hunter_position(ctx, slot))
                {
                    path.end = elevated(goal);
                }
                None
            }
            Aim::AtBend | Aim::PastHunter => ctx
                .primary_hunter()
                .filter(|&slot| hunter_position(ctx, slot).is_some()),
        };
        let travel = length(difference(path.bend, path.start)) / path.speed[0];
        Self {
            drift: (aim == Aim::Fixed).then(|| Drift::new(row, ctx.action_seed())),
            path,
            aim,
            hunter,
            pos: path.start,
            velocity: [0.; 3],
            normal: [0.; 3],
            time: 0.,
            travel,
            stage: 0,
        }
    }

    fn point(&self) -> Point {
        let Some(drift) = &self.drift else {
            return self.pos;
        };
        let [x, y] = drift.offset;
        [
            self.pos[0] + x * self.normal[0],
            self.pos[1] + y,
            self.pos[2] + x * self.normal[2],
        ]
    }

    fn turn(&mut self, ctx: &MonsterContext<'_>) {
        if let Some(goal) = self.hunter.and_then(|slot| hunter_position(ctx, slot)) {
            self.path.end = elevated(goal);
        }
        // C892F0 type 3 extends the goal along the monster-to-target
        // direction. The projectile still approaches from its own bend.
        if self.aim == Aim::PastHunter {
            let dir = difference(self.path.end, ctx.simulation_position());
            let distance = length(dir);
            if distance >= f32::EPSILON {
                for (end, axis) in self.path.end.iter_mut().zip(dir) {
                    *end += axis / distance * 600.;
                }
            }
        }
        let [x, _, z] = difference(self.path.end, self.path.bend);
        let radial = libm::sqrtf(x * x + z * z).max(0.001);
        self.normal = [z / radial, 0., -x / radial];
        self.travel = length(difference(self.path.end, self.path.bend)) / self.path.speed[1];
        self.time = 0.;
        self.stage = 2;
    }

    // Consume at most one source tick or one segment. Never sweep across a
    // turn in one capsule, even when GU supplies multiple frames at once.
    fn step(&mut self, dt: f32, ctx: &MonsterContext<'_>) -> f32 {
        let dt = dt.min(2.);
        if self.stage == 3 {
            for i in 0..3 {
                self.pos[i] += self.velocity[i] * dt;
            }
            return dt;
        }
        let step = (self.travel - self.time).min(dt).max(0.);
        self.time += step;
        let u = if self.travel > 0. {
            (self.time / self.travel).min(1.)
        } else {
            1.
        };
        match self.stage {
            0 => {
                self.pos = along(self.path.start, self.path.bend, u);
                if u >= 1. {
                    if self.aim == Aim::Delayed {
                        self.stage = 1;
                        self.travel = 30.;
                        self.time = 0.;
                    } else {
                        self.turn(ctx);
                    }
                }
            }
            1 => {
                if u >= 1. {
                    self.turn(ctx);
                }
            }
            _ => {
                let base = along(self.path.bend, self.path.end, u);
                let delta = libm::sinf(core::f32::consts::PI * u) * self.path.curve;
                let pos = core::array::from_fn(|i| base[i] + self.normal[i] * delta);
                if step > 0.0001 {
                    self.velocity = difference(pos, self.pos).map(|d| d / step);
                }
                self.pos = pos;
                if u >= 1. {
                    self.stage = 3;
                }
            }
        }
        step
    }
}

struct Bug {
    id: u32,
    flight: Flight,
    buzz: f32,
    glow: Effect,
    area: u8,
    age: f32,
}
struct Bolt {
    id: u32,
    area: u8,
    age: f32,
    position: Point,
    telegraph: Effect,
}

#[derive(Default)]
pub struct Swarm {
    bugs: Vec<Bug>,
    bolts: Vec<Bolt>,
}

impl Swarm {
    fn emit(&mut self, ctx: &mut MonsterContext<'_>, row: usize, aim: Aim, yaw: Angle) {
        let flight = Flight::new(ctx, row, aim, yaw);
        let Some(id) = ctx.spawn_world_attack(&WorldAttack {
            row: port::HDE_DRACOPHAGE,
            yaw: yaw.units(),
            position: flight.pos,
            scale: 1.,
            delay: 0.,
            elapsed: 0.,
            damage_flags: 0,
        }) else {
            return;
        };
        let glow = Effect::new(
            ctx,
            port::FX_DRACOPHAGE,
            Anchor::World(flight.pos, yaw.units()),
        );
        self.bugs.push(Bug {
            id,
            flight,
            buzz: 0.,
            glow,
            area: ctx.character().area(),
            age: 0.,
        });
    }

    fn bolt(&mut self, ctx: &mut MonsterContext<'_>, position: Point) {
        let Some(position) = on_floor(ctx, position) else {
            return;
        };
        let Some(id) = ctx.spawn_world_attack(&WorldAttack {
            row: port::HDE_DRAGON_BOLT,
            yaw: ctx.yaw(),
            position,
            scale: 1.,
            delay: 0.,
            elapsed: 0.,
            damage_flags: 0,
        }) else {
            return;
        };
        BANK.play_monster_cue_at(ctx, 217, position);
        // C87F10 type 3: bank 58, slot 25 (em049_020). The table
        // index is not the numeric suffix of the EFL filename.
        let telegraph = Effect::new(ctx, port::FX_EM049_020, Anchor::World(position, 0));
        self.bolts.push(Bolt {
            id,
            area: ctx.character().area(),
            age: 0.,
            position,
            telegraph,
        });
    }

    pub fn volley(
        &mut self,
        ctx: &mut MonsterContext<'_>,
        id: ActionId,
        second: bool,
        charged: bool,
        yaw: Angle,
    ) {
        let cross = matches!(id.slot, 61..=63 | 213);
        let g_rank = crate::g_rank();
        let base = usize::from(g_rank) * 8 + usize::from(cross) * 4 + usize::from(second) * 2;
        // 84C280: G rank or mode 5. Charged pairs use type 3 then type 2.
        let tracking = g_rank || matches!(id.slot, 211..=213);
        if charged {
            self.emit(
                ctx,
                base,
                if tracking {
                    Aim::PastHunter
                } else {
                    Aim::Fixed
                },
                yaw,
            );
        }
        let aim = if tracking { Aim::AtBend } else { Aim::Fixed };
        self.emit(ctx, base + usize::from(charged), aim, yaw);
    }

    pub fn extra(
        &mut self,
        ctx: &mut MonsterContext<'_>,
        clip: u16,
        charged: bool,
        crossed: impl Fn(f32) -> bool,
    ) {
        if !crate::g_rank() {
            return;
        }
        // 857BA8 -> 855FE4. These delayed shots use the hunter at release.
        let (frame, first) = match clip {
            527 => (117., 18),
            530 => (117., 16),
            536 => (6., 20),
            538 => (72., 22),
            542 => (89., 24),
            549 => (138., 16),
            550 => (138., 18),
            _ => return,
        };
        if crossed(frame) {
            let yaw = Angle::from_units(ctx.yaw());
            self.emit(ctx, first, Aim::Delayed, yaw);
            if charged {
                self.emit(ctx, first + 1, Aim::Delayed, yaw);
            }
        }
    }

    pub fn discharge(
        &mut self,
        ctx: &mut MonsterContext<'_>,
        action: ActionId,
        clip: u16,
        crossed: impl Fn(f32) -> bool,
    ) {
        // 846EC4, 84516C. The simultaneous left and right strikes have
        // independent HDE serials, even if both gates cross on one GU frame.
        let offsets: &[(u16, i16, i16)] = match (action.group, action.slot, clip) {
            (1, 6 | 28, 19) => &[
                (64, 0, 500),
                (128, 400, 200),
                (128, -400, 200),
                (182, 400, -300),
                (182, -400, -300),
            ],
            (2, 40, 3) => &[
                (40, 0, 800),
                (90, 400, 500),
                (90, -400, 500),
                (140, 400, 0),
                (140, -400, 0),
            ],
            (2, 40, 4) => &[(30, 0, 800), (78, 400, 200), (78, -400, 200)],
            _ => &[],
        };
        for &(frame, x, z) in offsets {
            if crossed(frame.into()) {
                self.bolt(ctx, ctx.world_offset([x.into(), 0., z.into()]));
            }
        }
        if action.group == 7 && matches!(action.slot, 113 | 115) && clip == 20 {
            // 84DD44, polar offsets in E0D144 rows 1 and 3.
            let pattern = if action.slot == 113 {
                [
                    (1300, 350),
                    (600, 40),
                    (1000, 260),
                    (500, 180),
                    (800, 190),
                    (950, 245),
                    (1000, 315),
                    (900, 30),
                    (500, 270),
                    (500, 90),
                    (1200, 130),
                    (1200, 150),
                ]
            } else {
                [
                    (1300, 135),
                    (900, 170),
                    (1500, 30),
                    (1300, 275),
                    (1400, 55),
                    (1000, 225),
                    (1200, 325),
                    (950, 180),
                    (800, 290),
                    (1450, 190),
                    (1300, 0),
                    (1200, 85),
                ]
            };
            for ((distance, angle), frame) in pattern
                .into_iter()
                .zip([66, 106, 136, 156, 176, 186, 196, 206, 216, 226, 236, 246])
            {
                if crossed(frame as f32) {
                    let yaw = Angle::from_units(ctx.yaw()).offset((angle * 65536 + 180) / 360);
                    self.bolt(
                        ctx,
                        world_offset(ctx.simulation_position(), yaw, [0., 0., distance as f32]),
                    );
                }
            }
        }
    }

    pub fn advance(&mut self, ctx: &MonsterContext<'_>, dt: f32, dead: bool) {
        let area = ctx.character().area();
        self.bugs.retain_mut(|bug| {
            let mut remaining = dt;
            let f = &mut bug.flight;
            let mut alive = !dead && bug.area == area;
            // C892F0 starts the flight sound immediately, repeats every
            // 22 scene frames, then cues the change of direction once.
            bug.buzz -= dt;
            if alive && bug.buzz <= 0. && dt > 0. {
                BANK.play_monster_cue_at(ctx, 215, f.point());
                bug.buzz = 22.;
            }
            while alive && remaining > 0. {
                let before = f.point();
                let phase = f.stage;
                let step = f.step(remaining, ctx);
                if phase >= 2
                    && let Some(drift) = &mut f.drift
                {
                    drift.advance(step);
                }
                if phase < 2 && f.stage == 2 {
                    BANK.play_monster_cue_at(ctx, 224, f.point());
                }
                remaining -= step;
                bug.age += step;
                // C892F0 checks lifetime before terrain. Only contact plays 216.
                let point = f.point();
                let expired = bug.age >= f.path.life;
                if expired || ctx.terrain_blocks_path(before, point) == Some(true) {
                    if ctx.in_active_area() {
                        let route = if expired {
                            port::FX_BUG_FADE
                        } else {
                            BANK.play_monster_cue_at(ctx, 216, point);
                            port::FX_BUG_IMPACT
                        };
                        unsafe { port::EFFECTS.emit(route, Anchor::World(point, 0)) };
                    }
                    alive = false;
                } else {
                    alive = ctx.sustain_world_attack_swept(bug.id, point);
                }
            }
            if !alive {
                ctx.cancel_world_attack(bug.id);
            } else if !ctx.in_active_area() {
                bug.glow = Effect::default();
            } else if bug.glow.live() {
                bug.glow.follow(f.point());
            } else {
                bug.glow = Effect::new(ctx, port::FX_DRACOPHAGE, Anchor::World(f.point(), 0));
            }
            alive
        });
        self.bolts.retain_mut(|bolt| {
            if dead || bolt.area != area {
                ctx.cancel_world_attack(bolt.id);
                return false;
            }
            let was = bolt.age;
            bolt.age += dt;
            if !ctx.in_active_area() {
                bolt.telegraph = Effect::default();
            } else if was < 50. && bolt.age >= 50. {
                // 9A9A3C, case 3: stop the warning and fire slot 24 once.
                // The strike's particles outlive the ten-frame hit window.
                bolt.telegraph = Effect::default();
                BANK.play_monster_cue_at(ctx, 218, bolt.position);
                unsafe { port::EFFECTS.emit(port::FX_EM049_019, Anchor::World(bolt.position, 0)) };
            } else if bolt.age < 50. && !bolt.telegraph.live() {
                bolt.telegraph =
                    Effect::new(ctx, port::FX_EM049_020, Anchor::World(bolt.position, 0));
            }
            bolt.age < 60.
        });
    }
}
