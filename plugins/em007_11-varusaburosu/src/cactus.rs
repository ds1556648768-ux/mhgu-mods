//! The em118 type 10 fruit and its three type 9 seedlings belong to em130.
//! Keep them out of the large monster roster and the quest slay counter.
use crate::{
    BASE, MonsterContext,
    actions::*,
    combat,
    particle::{Effect, emit_world, ground_point, joint_world_offset},
    port::*,
    transport::{self, Flight},
    with_state,
};
use mhfz_sdk::effects::ChildClock;
use mhgu_sdk::particle::Anchor;

type Point = [f32; 3];
type Positions = [Option<Point>; 4];

// The action carries the occupancy *before* sowing. Its field snapshots
// may arrive before the guest enters the action or reaches sample 42.
#[derive(Clone, Copy)]
pub struct Planting {
    pub slot: usize,
    pub reported: bool,
}

impl Planting {
    pub fn reserve(action: crate::ActionId, mask: u8) -> Option<Self> {
        if action != attack(50) && action != attack(66) {
            return None;
        }
        let slot = (0..3).find(|&i| mask & (1 << i) == 0)?;
        Some(Self {
            slot,
            reported: false,
        })
    }
}

#[derive(Clone, Copy, Default)]
pub struct Seed {
    pub pos: Point,
    pub remaining: f32,
}

#[derive(Clone, Copy, Default)]
pub struct Plant {
    pub pos: Option<Point>,
    // Vita +3269 is one-based. Zero means the fruit is on the ground.
    pub carrier: u8,
    pub flight: Flight,
    pub fraction: f32,
    pub swallowed: bool,
    pub seeds: [Seed; 3],
}

impl Plant {
    pub fn seed_mask(&self) -> u8 {
        self.seeds
            .iter()
            .enumerate()
            .fold(0, |bits, (i, s)| bits | ((s.remaining > 0.) as u8) << i)
    }

    pub fn available(&self) -> Option<Point> {
        if self.carrier != 0 || self.swallowed {
            return None;
        }
        self.pos
    }
}

#[derive(Default)]
pub struct Visuals {
    stalk: Option<Effect>,
    fruit: Option<Effect>,
    thrown: Option<Effect>,
    trail: ChildClock,
    trail_route: Option<usize>,
    spark: Option<Point>,
    spark_age: f32,
    shoots: [Option<Effect>; 3],
    last: Option<Point>,
    last_fruit: Option<Point>,
    previous: [Option<Point>; 3],
}

fn spawn_point(ctx: &MonsterContext<'_>, first: bool) -> Point {
    let [x, z] = FRUIT_SPAWNS[usize::from(!first)];
    let mut pos = [x, ctx.simulation_position()[1] + 1500., z];
    if let Some(y) = ctx.character().floor_at(pos) {
        pos[1] = y;
        pos
    } else {
        [0., ctx.ground_height(), 0.]
    }
}

// Both 81AC58BE and 81AC5C2E call 8171B126, which clears the
// vertical component before measuring the remaining vector.
pub(super) fn near_xz(a: Point, b: Point, r: f32) -> bool {
    let (x, z) = (a[0] - b[0], a[2] - b[2]);
    x * x + z * z < r * r
}

pub(super) fn near(a: Point, b: Point, r: f32) -> bool {
    let [x, y, z] = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    x * x + y * y + z * z < r * r
}

fn follow(unit: &mut Option<Effect>, route: usize, pos: Option<Point>, angles: [u16; 3]) {
    let Some(pos) = pos else {
        *unit = None;
        return;
    };
    if unit.as_ref().is_none_or(|fx| !fx.is_alive()) {
        *unit = Effect::new(route, Anchor::World(pos, angles[1]));
    }
    if let Some(fx) = unit {
        fx.move_to(pos, angles);
    }
}

impl Visuals {
    fn show(
        &mut self,
        ctx: &MonsterContext<'_>,
        plant: &Plant,
        carry: Option<Point>,
        clip: u16,
        frames: f32,
    ) {
        if !ctx.in_active_area() {
            *self = Self::default();
            return;
        }
        let base = plant
            .available()
            .filter(|_| matches!(plant.flight, Flight::Stem));
        if let Some(old) = self.last
            && base.is_none()
        {
            emit_world(ctx, FX_1142_39, old, 0);
        }
        if let Some(p) = base
            && self.last.is_none()
        {
            emit_world(ctx, FX_1142_39, p, 0);
            BASE.play_monster_at(ctx, 42, p);
        }
        self.last = base;
        follow(&mut self.stalk, FX_1142_5, base, [0; 3]);
        let sample = ctx.character().motion_sample();
        // SDT 95 holds the fruit at joint 20 until 147@100. SDT 105
        // carries it to the mouth along the independent Vita trajectory.
        let thrown = if plant.swallowed && clip == 147 && (100.0..194.0).contains(&sample) {
            let at = (sample - 100.) / 4.;
            let i = at as usize;
            let t = at - i as f32;
            let local = core::array::from_fn(|a| FRUIT[i][a] * (1. - t) + FRUIT[i + 1][a] * t);
            let origin = ctx
                .character()
                .joint_position(0)
                .unwrap_or_else(|| ctx.simulation_position());
            Some(combat::offset(origin, ctx.yaw(), local))
        } else {
            None
        };
        let fruit = if plant.swallowed {
            if matches!(clip, 103 | 136 | 123) || clip == 147 && sample >= 100. {
                None
            } else {
                joint_world_offset(ctx, 20, [30., 30., -15.])
            }
        } else {
            carry.or_else(|| {
                plant.pos.map(|mut p| {
                    p[1] += if base.is_some() {
                        255.
                    } else if plant.carrier == 0 {
                        25.
                    } else {
                        0.
                    };
                    p
                })
            })
        };
        // 81D8D5C2 / 81D8D9EE set state 12 on cooling. SDT 86 at
        // 81DF46FE breaks the fruit once at its last world position.
        if plant.pos.is_none()
            && !plant.swallowed
            && let Some(p) = self.last_fruit
        {
            emit_world(ctx, FX_1142_38, p, 0);
            BASE.play_monster_at(ctx, 35, p);
        }
        self.last_fruit = fruit.filter(|_| !plant.swallowed);
        follow(&mut self.fruit, FX_1142_6, fruit, plant.flight.angles());
        follow(&mut self.thrown, FX_1142_9, thrown, [0; 3]);
        let route = thrown
            .map(|_| FX_1142_9)
            .or_else(|| fruit.map(|_| FX_1142_6));
        if self.trail_route != route {
            self.trail = ChildClock::default();
            self.trail_route = route;
            self.spark = None;
        }
        if let Some(p) = thrown.or(fruit)
            && let Some(route) = route
        {
            // Both tracks emit the same sparkle every two samples. After
            // a skipped interval only the current fruit position is live.
            let mut pulse = None;
            self.trail
                .advance(frames, child_tracks(route), 36000., |child| {
                    pulse = Some(child)
                });
            // GU blends the child additively. Stacking every sample on
            // a stationary load washes out the fruit and the hunter.
            // Retain the full trail in motion and during the feeding arc.
            self.spark_age += frames;
            if let Some(child) = pulse
                && (thrown.is_some()
                    || self.spark_age >= 16.
                    || self.spark.is_none_or(|last| !near(last, p, 36.)))
            {
                emit_world(ctx, child.route, child.world_position(p), 0);
                self.spark = Some(p);
                self.spark_age = 0.;
            }
        }
        for (i, seed) in plant.seeds.iter().enumerate() {
            let pos = (seed.remaining > 0.).then_some(seed.pos);
            if let Some(old) = self.previous[i]
                && pos.is_none()
            {
                emit_world(ctx, FX_1141_12, old, 0);
            }
            self.previous[i] = pos;
            follow(&mut self.shoots[i], FX_1141_11, pos, [0; 3]);
        }
    }
}

// 81AC56D2 emits one type 9 at joint 34. The SDT 85 hit is live only
// for its first 30 frames. The occupied slot lasts EMD 48 seconds.
pub fn sow(ctx: &mut MonsterContext<'_>) {
    let Some(plan) = with_state(ctx, |s| s.synced.planting.take()) else {
        return;
    };
    let lifetime = EMD[48].shorts[0] as f32 * 60.;
    let seed = if plan.reported {
        with_state(ctx, |s| s.synced.plant.seeds[plan.slot])
    } else {
        let pos = ground_point(
            ctx,
            ctx.character()
                .joint_position(34)
                .unwrap_or(ctx.simulation_position()),
            300.,
        );
        let seed = Seed {
            pos,
            remaining: lifetime,
        };
        with_state(ctx, |s| s.synced.plant.seeds[plan.slot] = seed);
        seed
    };
    let elapsed = (lifetime - seed.remaining).max(0.);
    if elapsed < 30. {
        combat::seed_attack(ctx, seed.pos, elapsed);
    }
}

// 81DF3CA6: the revolving shot can uproot a small cactus on its path.
pub fn hit_seed(ctx: &MonsterContext<'_>, pos: Point) -> bool {
    let hit = with_state(ctx, |s| {
        let seed = s
            .synced
            .plant
            .seeds
            .iter_mut()
            .find(|v| v.remaining > 0. && near(v.pos, pos, 500.))?;
        seed.remaining = 0.;
        Some(seed.pos)
    });
    if let Some(pos) = hit {
        emit_world(ctx, FX_1141_14, pos, 0);
        BASE.play_monster_at(ctx, 50, pos);
        return true;
    }
    false
}

pub fn tick(ctx: &MonsterContext<'_>, frames: f32, hunters: &Positions) {
    let (mut plant, hot, first, clip, can_feed, mut grip, mut visuals) = with_state(ctx, |s| {
        (
            s.synced.plant,
            s.synced.heat == 1,
            s.synced.first,
            s.motion.clip,
            !s.synced.intro
                && !s.motion.hidden
                && ctx.current_action() != ROAR
                && ctx.current_action() != REKINDLE
                && ctx.current_action().group != 11,
            s.grip.take(),
            core::mem::take(&mut s.visuals),
        )
    });
    for seed in &mut plant.seeds {
        seed.remaining = (seed.remaining - frames).max(0.);
    }
    let previous = (plant.carrier, plant.swallowed);
    let mut carry = None;
    if hot && !plant.swallowed {
        plant.pos.get_or_insert_with(|| spawn_point(ctx, first));
        carry = transport::tick(ctx, &mut plant, &mut grip, hunters, frames);
        // 81AC5C2E and 81D8D7A4. Pickup wins on an overlapping tick.
        if ctx.locally_owned()
            && can_feed
            && let Some(p) = plant.edible()
            && near_xz(ctx.simulation_position(), p, EMD[41].floats[2])
        {
            plant.swallowed = true;
            plant.pos = None;
            plant.flight = Flight::Stem;
        }
    } else {
        grip = None;
        plant.pos = None;
        plant.carrier = 0;
    }
    visuals.show(ctx, &plant, carry, clip, frames);
    with_state(ctx, |s| {
        if previous != (plant.carrier, plant.swallowed) {
            // Re-run the fruit query before starting another attack chain.
            s.synced.pc = 0;
        }
        s.area = ctx.character().area();
        s.synced.plant = plant;
        s.grip = grip;
        s.visuals = visuals;
    });
}
