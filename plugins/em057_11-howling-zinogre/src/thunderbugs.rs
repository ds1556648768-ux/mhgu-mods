//! Flying thunderbugs, clip 178 scatter and world-space child emitters.
use super::{ACTORS, OwnedEffect, fx, port, state};
use alloc::vec::Vec;
use mhfz_sdk::effects::{ChildClock, ChildEmitter};
use mhgu_sdk::monster::world::WorldAttack;
use mhgu_sdk::{geometry::Angle, monster::context::MonsterContext, particle::Anchor};

const PAIR_INTERVAL: i16 = port::EMD[193].shorts[0];
const _: () = assert!(PAIR_INTERVAL > 0);

#[derive(Default)]
pub(super) struct Swarm {
    shots: Vec<Shot>,
    scatter: Vec<ScatterBug>,
    clouds: Vec<Cloud>,
    launch_queued: bool,
}

impl Swarm {
    pub(super) fn flight_position(&self) -> Option<[f32; 3]> {
        self.shots.first().map(|shot| shot.position)
    }
}

struct Shot {
    particles: OwnedEffect,
    contact: Option<u32>,
    swept: bool,
    position: [f32; 3],
    heading: u16,
    horizontal_step: [f32; 2],
    vertical: f32,
    turn: i16,
    turn_basis: [f32; 2],
    ticks_left: u16,
    ticks: u16,
    remainder: f32,
}

impl Shot {
    fn advance(
        &mut self,
        ctx: &MonsterContext<'_>,
        delta: f32,
        impact: &mut Option<[f32; 3]>,
    ) -> bool {
        self.remainder += delta;
        while self.remainder >= 2. {
            if self.ticks_left == 0 {
                return false;
            }
            if ctx
                .character()
                .floor_at(self.position)
                .is_some_and(|y| self.position[1] < y)
            {
                // 81E19708 uses the pre-integration position. Discard old sounds on catch-up.
                if self.remainder < 4. {
                    impact.get_or_insert(self.position);
                }
                return false;
            }
            self.remainder -= 2.;
            self.ticks_left -= 1;
            self.ticks += 1;
            // 81E18C98 rotates the initial velocity. 81E19708 rotates it again
            // by the SDT row-7 turn before 8183EBA8 integrates each tick.
            self.heading = self.heading.wrapping_add_signed(self.turn);
            let [sin, cos] = self.turn_basis;
            let [x, z] = self.horizontal_step;
            self.horizontal_step = [x * cos + z * sin, z * cos - x * sin];
            self.position[0] += self.horizontal_step[0];
            self.position[1] += self.vertical;
            self.position[2] += self.horizontal_step[1];
            if self.swept
                && let Some(id) = self.contact
            {
                if !ctx.sustain_world_attack_swept(id, self.position) {
                    ctx.sustain_world_attack(id, self.position);
                }
            }
        }
        self.ticks_left > 0
    }
}

// 81B3FA6A creates shell 2. This visual path never allocates a contact.
struct ScatterBug {
    particles: OwnedEffect,
    position: [f32; 3],
    direction: [f32; 2],
    speed: f32,
    acceleration: f32,
    remaining: u16,
    remainder: f32,
}

impl ScatterBug {
    fn advance(&mut self, delta: f32) -> bool {
        self.remainder += delta;
        while self.remainder >= 2. {
            self.remainder -= 2.;
            self.remaining -= 1;
            if self.remaining == 0 {
                return false;
            }
            // 81E194FA clamps deceleration before 8183EBA8 integrates velocity.
            if self.speed.abs() < 5. * self.acceleration.abs() {
                self.acceleration = 0.;
            }
            self.speed += self.acceleration;
            self.position[0] += self.direction[0] * self.speed;
            self.position[2] += self.direction[1] * self.speed;
        }
        true
    }
}

fn scatter(ctx: &MonsterContext<'_>, late: f32) {
    if !ctx.in_active_area() {
        return;
    }
    let Some(mut origin) = ctx.character().joint_position(port::JOINT_1 as u16) else {
        return;
    };
    origin[1] = ctx
        .character()
        .floor_at([origin[0], 1000., origin[2]])
        .unwrap_or(ctx.ground_height())
        + 150.;
    let yaw = ctx.yaw();
    let mut bugs = Vec::with_capacity(port::SCATTER_FLIGHTS.len());
    for &(offset, speed, acceleration, remaining) in port::SCATTER_FLIGHTS {
        let (sin, cos) = Angle::from_units(yaw.wrapping_add(offset)).sin_cos();
        let mut bug = ScatterBug {
            particles: OwnedEffect::default(),
            position: origin,
            direction: [sin, cos],
            speed,
            acceleration,
            remaining,
            remainder: 0.,
        };
        // 81E1B136 enters 81EC71DA on the creation tick.
        if bug.advance(late + 2.) {
            bug.particles = OwnedEffect::emit_routes(
                &port::SCATTER_PARTICLES,
                Anchor::World(bug.position, offset),
            )
            .0;
            bugs.push(bug);
        }
    }
    state(ctx, |s| s.bugs.scatter.append(&mut bugs));
}

pub(super) struct Cloud {
    tracks: &'static [ChildEmitter],
    center: [f32; 3],
    clock: ChildClock,
    death: bool,
}

impl Cloud {
    pub(super) fn new(center: [f32; 3], tracks: &'static [ChildEmitter], death: bool) -> Self {
        Self {
            tracks,
            center,
            clock: ChildClock::default(),
            death,
        }
    }

    pub(super) fn advance(&mut self, ctx: &MonsterContext<'_>, delta: f32) -> bool {
        self.clock
            .advance(delta, self.tracks, f32::INFINITY, |child| {
                fx(ctx, child.route, child.world_position(self.center), 1.);
            })
    }
}

pub(super) fn stationary(
    ctx: &MonsterContext<'_>,
    tracks: &'static [ChildEmitter],
    center: [f32; 3],
    age: f32,
) {
    if tracks.is_empty() || !ctx.in_active_area() {
        return;
    }
    let mut cloud = Cloud::new(center, tracks, ctx.health().0 == 0);
    if cloud.advance(ctx, age) {
        state(ctx, |s| s.bugs.clouds.push(cloud));
    }
}

pub(crate) fn update(ctx: &mut MonsterContext<'_>) {
    // Read the old area before state() replaces it. Use no engine calls while
    // the actor-state lock is held, including the effect release callback.
    let Some(slot) = ctx.roster_slot() else {
        return;
    };
    let Some((mut bugs, area)) = ACTORS.with(|actors| {
        let actor = actors[slot].as_mut()?;
        (actor.actor == ctx.actor_address()).then(|| (core::mem::take(&mut actor.bugs), actor.area))
    }) else {
        return;
    };
    if bugs.shots.is_empty() && bugs.clouds.is_empty() && bugs.scatter.is_empty() {
        return;
    }
    // 81E1854A creates shells with mode 8. 81EC71DA only checks the
    // owner's action or clip on mode bits 2 and 4 respectively.
    let delta = mhgu_sdk::combat::collision::scene_frames();
    let dead = ctx.health().0 == 0;
    if ctx.character().area() == area && ctx.in_active_area() {
        bugs.clouds
            .retain_mut(|cloud| cloud.death == dead && cloud.advance(ctx, delta));
    } else {
        bugs.clouds.clear();
    }
    if dead || ctx.character().area() != area {
        for shot in bugs.shots {
            if let Some(id) = shot.contact {
                ctx.cancel_world_attack(id);
            }
        }
        if !bugs.clouds.is_empty() {
            state(ctx, |s| s.bugs.clouds = bugs.clouds);
        }
        return;
    }
    bugs.launch_queued = false;
    let mut impact = None;
    bugs.shots.retain_mut(|shot| {
        let before = shot.ticks;
        if !shot.advance(ctx, delta, &mut impact) {
            if let Some(id) = shot.contact {
                ctx.cancel_world_attack(id);
            }
            return false;
        }
        if !ctx.in_active_area() {
            shot.particles = OwnedEffect::default();
        } else if shot.ticks != before {
            // Vita 81E1978E turns the shell that owns the 1230:3 effect and its attached 1230:4 child.
            shot.particles.move_to(shot.position, Some(shot.heading));
        }
        if shot.ticks != before
            && let Some(id) = shot.contact
            && !shot.swept
        {
            ctx.sustain_world_attack(id, shot.position);
        }
        true
    });
    if let Some(position) = impact
        && ctx.in_active_area()
    {
        crate::sound::plus(ctx, 14, position);
    }
    bugs.scatter.retain_mut(|bug| {
        if !ctx.in_active_area() || !bug.advance(delta) {
            return false;
        }
        bug.particles.move_to(bug.position, None);
        true
    });
    state(ctx, |s| s.bugs = bugs);
}

pub(super) const fn marked(frame: u32) -> bool {
    matches!(frame, 0 | 26 | 60 | 64 | 72 | 88 | 168)
}

// 81B3FB88 first tests the tick start against [60, 90) (817333AA).
// 81733142 then fires *all* markers crossed by that tick. The 2.5-frame
// step cannot be represented by the integer pose marker track.
pub(crate) fn pairs(ctx: &mut MonsterContext<'_>, first: u32) {
    if ctx.entering_action() {
        state(ctx, |s| s.next_pair = Some(60));
        return;
    }
    let now = ctx.character().motion_sample();
    if !now.is_finite() || now < 60. || ctx.health().0 == 0 {
        return;
    }
    let Some(mut frame) = state(ctx, |s| s.next_pair).flatten() else {
        return;
    };
    let speed = crate::combat::clip_speed(193);
    let step = 2. * speed;
    while frame <= 90 {
        let tick_start = frame as f32 - (frame as f32 - first as f32) % step;
        if tick_start > now {
            break;
        }
        if (60.0..90.0).contains(&tick_start) {
            launch_volley(ctx, 193, frame, (now - tick_start) / speed);
        }
        frame += PAIR_INTERVAL as u32;
    }
    state(ctx, |s| s.next_pair = (frame <= 90).then_some(frame));
}

pub(super) fn marker(ctx: &mut MonsterContext<'_>, clip: u16, frame: u32, late: f32) {
    if ctx.health().0 == 0 || !late.is_finite() || late < 0. {
        return;
    }
    // 81B3A0A2, 81B44518 and 81B44BB4 cache a heading in +86.
    // 193 reads the actor's current heading for each pair.
    if matches!((clip, frame), (151, 0) | (156, 60) | (164, 26)) {
        state(ctx, |s| s.bug_yaw = Some((clip, ctx.yaw())));
        return;
    }
    if (clip, frame) == (177, 148) {
        stationary(ctx, port::CHILDREN_1231_30, ctx.simulation_position(), late);
        return;
    }
    if (clip, frame) == (178, 168) {
        scatter(ctx, late);
        return;
    }
    if matches!((clip, frame), (151, 72) | (156, 88) | (164, 64)) {
        launch_volley(ctx, clip, frame, late);
    }
}

fn launch_volley(ctx: &mut MonsterContext<'_>, clip: u16, frame: u32, late: f32) {
    let yaw = state(ctx, |s| s.bug_yaw.filter(|(pose, _)| *pose == clip))
        .flatten()
        .map_or(ctx.yaw(), |(_, angle)| angle);

    let joint = if clip == 151 {
        port::JOINT_25
    } else {
        port::JOINT_4
    };
    let Some(mut origin) = ctx.character().joint_position(joint as u16) else {
        return;
    };
    if clip != 151 {
        origin[1] = ctx
            .character()
            .floor_at([origin[0], 1000., origin[2]])
            .unwrap_or(ctx.ground_height())
            + 150.;
    }
    let facing = ctx.yaw();
    // Vita 818DC95A coalesces a source's identical requests within a tick.
    if late < 2.
        && ctx.in_active_area()
        && state(ctx, |s| {
            !core::mem::replace(&mut s.bugs.launch_queued, true)
        }) == Some(true)
    {
        crate::sound::plus(ctx, 12, origin);
    }
    let mut shots = Vec::new();
    let mut impact = None;
    let mut launch = |position, offset: i32, speed, vertical, clockwise, ticks_left| {
        let heading = yaw.wrapping_add(offset as u16);
        if late >= 2. * f32::from(ticks_left) {
            return;
        }
        let (sin, cos) = Angle::from_units(heading).sin_cos();
        // 1.5 degrees from SDT. The Vita adds 0.5 before truncating either sign.
        let turn = ((if clockwise { -1. } else { 1. }) * port::TURN_FLYING_BUG * 65536. / 360.
            + 0.5) as i16;
        let (turn_sin, turn_cos) = Angle::from_units(turn as u16).sin_cos();
        let mut shot = Shot {
            particles: Default::default(),
            contact: None,
            swept: clip == 151,
            position,
            heading,
            horizontal_step: [speed * sin, speed * cos],
            vertical,
            ticks_left,
            ticks: 0,
            turn,
            turn_basis: [turn_sin, turn_cos],
            remainder: 0.,
        };
        // 81E18C98 falls through to 81EC71DA and 81E19708 on the creation tick.
        // Register only live shells, at the current center after catch-up.
        if !shot.advance(ctx, late + 2., &mut impact) {
            return;
        }
        shot.contact = ctx.spawn_world_attack(&WorldAttack {
            row: port::ATTACK_FLYING_BUG.0,
            position: shot.position,
            yaw: shot.heading,
            scale: port::shell_scale(port::ATTACK_FLYING_BUG),
            elapsed: late + 2.,
            delay: 0.,
            damage_flags: 0,
        });
        if ctx.in_active_area() {
            shot.particles = OwnedEffect::emit_routes(
                &port::FLYING_BUG_PARTICLES,
                Anchor::World(shot.position, shot.heading),
            )
            .0;
        }
        shots.push(shot);
    };
    match clip {
        151 => {
            // 81B3F126, vectors at 82C5715C.
            for i in 0..8 {
                let alternate = i % 2 != 0;
                launch(
                    origin,
                    3641 - 1091 * i,
                    200.,
                    if alternate { -5. } else { -3. },
                    alternate,
                    150,
                );
            }
        }
        156 | 164 => {
            // 81B3F39E / 81B3F79A, level 3, variant 11. Each group has its own yaw and origin.
            let right = clip == 164;
            let [_, vertical, speed, _] = if right {
                port::EMD[164]
            } else {
                port::EMD[156]
            }
            .floats;
            let (outer, inner) = if right {
                ([-3640, -6371, -1819, -9101], [-7281, -12742, -3640, -18203])
            } else {
                ([-5460, -8191, -3640, -10922], [-2730, -4004, -1819, -5460])
            };
            for offset in outer {
                launch(origin, offset, speed, vertical, right, 120);
            }
            for offset in inner {
                launch(origin, offset, 2. * speed, vertical, right, 120);
            }
            let (sin, cos) = Angle::from_units(facing).sin_cos();
            origin[0] -= 500. * sin;
            origin[2] -= 500. * cos;
            for offset in inner {
                launch(
                    origin,
                    offset,
                    speed * if right { 1.8 } else { 2.2 },
                    30.,
                    right,
                    120,
                );
            }
        }
        193 => {
            // Keep the original pair index even when the frame-60 pair is skipped.
            let [_, dy, speed, _] = port::EMD[193].floats;
            let pair = ((frame - 60) / PAIR_INTERVAL as u32) as i32;
            for (degrees, vertical) in [(150 - 25 * pair, dy), (162 - 25 * pair, -dy)] {
                let offset = (degrees as f32 * 65536. / 360. + 0.5) as i32;
                launch(origin, offset, speed, vertical, true, 120);
            }
        }
        _ => unreachable!(),
    }
    if let Some(position) = impact
        && ctx.in_active_area()
    {
        crate::sound::plus(ctx, 14, position);
    }
    state(ctx, |s| s.bugs.shots.append(&mut shots));
}
