//! Vita 81B378E0 chooses the turn once, against the target bearing at entry.
use crate::{
    lightning::with_tracking,
    network::{self, Entry, Landing},
    port,
};
use mhfz_sdk::monster::target;
use mhgu_sdk::{
    geometry::{Angle, Bearing},
    monster::context::MonsterContext,
    particle::{self, Anchor},
};

#[derive(Clone, Copy)]
pub(super) struct Turn {
    start: Angle,
    target: Angle,
    pub clip: u16,
}

impl Turn {
    pub fn new(yaw: u16, target: Angle) -> Option<Self> {
        let start = Angle::from_units(yaw);
        let delta = target.units().wrapping_sub(yaw);
        let clip = match delta {
            0x0aac..=0x3fff => 9,
            0x4000..=0x7fff => 38,
            0x8000..=0xbfff => 37,
            0xc000..=0xf554 => 8,
            _ => return None,
        };
        Some(Self {
            start,
            target,
            clip,
        })
    }

    pub fn heading(self, frame: f32) -> Angle {
        // 81B361A4, turn profile 82628AC8. A half-turn over MOT frames 10..30.
        let fraction = ((frame - 10.) / 20.).clamp(0., 1.);
        self.start
            .step_toward(self.target, (32768. * fraction) as u16)
    }
}

#[derive(Default)]
pub(super) struct Tracking {
    pub synced: network::Synced,
    pub stream: network::Stream,
    turn: Option<Turn>,
    claw_heading: Option<(Angle, Angle)>,
    pub aimed_jump: Option<Jump>,
    pub opening: Opening,
    waiting_frames: f32,
    trail: Option<Trail>,
    logged_bugs: bool,
    hunter: Option<u8>,
    engaged: bool,
    bursts: alloc::vec::Vec<BugBurst>,
    pub lunge: Option<(Angle, f32)>,
    phase_retreat_yaw: Option<Angle>,
    leap_yaw: Option<Angle>,
    slide_yaw: Option<Angle>,
    turn_198_target: Option<Angle>,
    jump_delay: f32,
    aim_sample: f32,
    aim_accum: f32,
    pub finished: bool,
}

#[derive(Clone, Copy)]
pub(super) struct Jump {
    lead: u16,
    from: [f32; 3],
    yaw: u16,
    target: Option<[f32; 3]>,
    fixed: Option<[f32; 3]>,
}

impl Jump {
    fn new(ctx: &MonsterContext<'_>, lead: u16) -> Self {
        let from = ctx.simulation_position();
        let yaw = ctx.yaw();
        let target = ctx.primary_target_position();
        // 81B3A6F8, 81B3D660 and 81B3EBBC lock the first pass at entry.
        let fixed = if lead == 174 {
            target.and_then(|p| landing_point(ctx, from, yaw, p, -1000.))
        } else {
            None
        };
        Self {
            lead,
            from,
            yaw,
            target,
            fixed,
        }
    }

    fn parameters(self, pass: Option<u8>) -> (f32, i16) {
        match self.lead {
            194 | 127 => (BURST.floats[0], BURST.shorts[0]),
            189 | 126 => (CLAW.floats[0], CLAW.shorts[0]),
            198 if pass == Some(58) => (CLAW.floats[1], CLAW.shorts[0]),
            _ => (-1000., 5),
        }
    }

    pub(super) fn resolve(self, ctx: &MonsterContext<'_>, pass: Option<u8>) -> Landing {
        // 81B3CFBC / 81B3D34E use the cached target, live position and
        // live facing. Pass two after 198 instead takes a fresh target.
        let live = ctx.primary_target_position();
        let Some(target) = (if self.lead == 198 { live } else { self.target }) else {
            return Landing::Miss;
        };
        let preferred = if self.lead == 174 {
            self.fixed
        } else {
            let (standoff, _) = self.parameters(pass);
            landing_point(ctx, ctx.simulation_position(), ctx.yaw(), target, standoff)
        };
        // 81702950 falls back to the live hunter when the destination has
        // no usable floor. Transmit the result of this check, including miss.
        for mut spot in [preferred, Some(live.unwrap_or(target))]
            .into_iter()
            .flatten()
        {
            if let Some(y) = ctx.character().floor_at(spot) {
                spot[1] = y;
                return Landing::Point(spot);
            }
        }
        Landing::Miss
    }
}

pub(super) fn choose(ctx: &mut MonsterContext<'_>) -> Option<(u16, u8)> {
    let entering = ctx.entering_action();
    let choice = with_tracking(ctx, |s| {
        if entering {
            s.turn = ctx
                .target_yaw()
                .and_then(|target| Turn::new(ctx.yaw(), target));
        }
        s.turn
    })
    .flatten()?;
    if !entering && ctx.character().motion_sample() >= 10. {
        ctx.set_yaw(choice.heading(ctx.character().motion_sample()));
    }
    Some((choice.clip, if choice.clip < 10 { 2 } else { 0 }))
}

pub(super) fn active_phase_turn(ctx: &MonsterContext<'_>) -> Option<u16> {
    with_tracking(ctx, |s| s.synced.phase_turn.map(|t| t.clip)).flatten()
}

/// A peer can take over after the last clip has already ended.
pub(super) fn completed(ctx: &MonsterContext<'_>, ended: bool) -> bool {
    let owned = ctx.locally_owned();
    with_tracking(ctx, |s| {
        s.finished |= ended;
        owned && core::mem::take(&mut s.finished)
    })
    .unwrap_or(ended && owned)
}

pub(super) fn steer_phase_turn(ctx: &mut MonsterContext<'_>) {
    if let Some(turn) = with_tracking(ctx, |s| s.synced.phase_turn).flatten()
        && ctx.character().motion_sample() >= 10.
    {
        ctx.set_yaw(turn.heading(ctx.character().motion_sample()));
    }
}

#[derive(Default, Clone, Copy)]
pub(super) enum Opening {
    #[default]
    New,
    Waiting {
        trigger: [f32; 3],
        from: [f32; 3],
    },
    Delay(Entry),
    Attack(Entry),
    Burst,
    Done,
}

impl Tracking {
    pub(super) fn changed_area(&mut self) {
        // The waiting waypoint belongs to its map. A completed intro stays completed.
        let opening = if matches!(self.opening, Opening::Waiting { .. } | Opening::Delay(_)) {
            Opening::New
        } else {
            self.opening
        };
        *self = Self {
            opening,
            synced: self.synced.next_area(),
            stream: self.stream.next_area(),
            ..Self::default()
        };
    }
}

pub(super) fn offset(from: [f32; 3], angle: Angle, travel: f32) -> [f32; 3] {
    let (sin, cos) = angle.sin_cos();
    [from[0] + travel * sin, from[1], from[2] + travel * cos]
}

// Shell 9 in 0:19 / 3:43 / 3:44. One world-space emitter at each 300
// units along the locked path, at most one new point per source logical tick.
struct Trail {
    from: [f32; 3],
    direction: [f32; 3],
    distance: f32,
    yaw: Option<u16>,
    index: u32,
    extra: f32,
    frames: f32,
}
impl Trail {
    fn new(from: [f32; 3], to: [f32; 3], yaw: u16) -> Self {
        let delta: [f32; 3] = core::array::from_fn(|k| to[k] - from[k]);
        // 8171B126 counts by XZ distance. 81003500 normalizes the XYZ
        // direction independently, then 81E18230 takes Y from the floor.
        let distance = libm::hypotf(delta[0], delta[2]);
        let length = libm::hypotf(distance, delta[1]);
        Self {
            from,
            direction: if length > 0. {
                delta.map(|v| v / length)
            } else {
                [0.; 3]
            },
            distance,
            yaw: Some(yaw),
            index: 0,
            extra: 0.,
            frames: 2.,
        }
    }
    fn next(&mut self, current_yaw: u16) -> Option<([f32; 3], u16, f32, f32)> {
        if self.frames < 2.
            || self.distance <= 0.
            || self.index >= ((self.distance + self.extra) / 300.) as u32
        {
            return None;
        }
        let travel = 300. * self.index as f32;
        let p = core::array::from_fn(|k| self.from[k] + self.direction[k] * travel);
        self.index += 1;
        self.frames -= 2.;
        Some((
            p,
            self.yaw.unwrap_or(current_yaw),
            2. * ((150 + self.index) / 2) as f32,
            self.frames,
        ))
    }
}
struct BugBurst {
    _effect: crate::lightning::OwnedEffect,
    position: [f32; 3],
    yaw: u16,
    remaining: f32,
    children: mhfz_sdk::effects::ChildClock,
    lifetime: f32,
    area: u8,
}

pub(super) fn advance_bug_bursts(ctx: &mut MonsterContext<'_>) {
    let Some(mut bursts) = with_tracking(ctx, |s| core::mem::take(&mut s.bursts)) else {
        return;
    };
    if bursts.is_empty() {
        return;
    }
    let delta = mhgu_sdk::combat::collision::scene_frames();
    bursts.retain_mut(|burst| {
        if ctx.character().area() != burst.area || ctx.health().0 <= 0 {
            return false;
        }
        if !ctx.in_active_area() {
            burst._effect = crate::lightning::OwnedEffect::default();
        }
        burst
            .children
            .advance(delta, port::PLANTED_BUG_CHILDREN, burst.lifetime, |child| {
                bug_sparks(ctx, child.route, burst.position, burst.yaw);
            });
        burst.remaining -= delta;
        if burst.remaining > 0. {
            return true;
        }
        let late = -burst.remaining;
        let mut position = burst.position;
        // 81E19878 queries the owner's floor when the planted point becomes a bolt.
        position[1] = ctx
            .character()
            .floor_at(ctx.simulation_position())
            .unwrap_or(ctx.ground_height());
        ctx.world_attack_at(
            port::ATTACK_THUNDERBUG_BOLT.0,
            position,
            port::shell_scale(port::ATTACK_THUNDERBUG_BOLT),
            0.,
            late,
        );
        if late < 2. {
            crate::sound::plus(ctx, 33, position);
            if ctx.in_active_area() {
                unsafe {
                    port::EFFECTS.emit(port::FX_1231_7, Anchor::World(position, burst.yaw));
                }
            }
        }
        false
    });
    with_tracking(ctx, |s| s.bursts = bursts);
}

// 81F4B76E dispatches the invisible short definition's child keys. In
// 1231:13 track 9 repeats selector 14 every ten frames until shell 9 retires.
fn bug_sparks(ctx: &MonsterContext<'_>, route: usize, position: [f32; 3], yaw: u16) {
    if !ctx.in_active_area() {
        return;
    }
    unsafe {
        port::EFFECTS.emit(route, Anchor::World(position, yaw));
    }
}

fn bugs(ctx: &mut MonsterContext<'_>) {
    if ctx.health().0 == 0 {
        with_tracking(ctx, |s| s.trail = None);
        return;
    }
    let delta = mhgu_sdk::combat::collision::scene_frames();
    with_tracking(ctx, |s| {
        if let Some(t) = &mut s.trail
            && t.index != 0
        {
            // The transition itself emits point zero. Accumulate subsequent ticks once.
            t.frames += delta;
        }
    });
    while let Some((point, yaw, delay, late)) =
        with_tracking(ctx, |s| s.trail.as_mut().and_then(|t| t.next(ctx.yaw()))).flatten()
    {
        let mut p = point;
        // The dash callbacks (including 81B3EBBC) use owner +1800 for SDT 9.
        p[1] = ctx.ground_height();
        ctx.world_attack_at(
            port::ATTACK_THUNDERBUG.0,
            p,
            port::shell_scale(port::ATTACK_THUNDERBUG),
            0.,
            late,
        );
        if late < 2. {
            crate::sound::plus(ctx, 31, p);
        }
        if late >= delay {
            p[1] = ctx
                .character()
                .floor_at(ctx.simulation_position())
                .unwrap_or(ctx.ground_height());
            ctx.world_attack_at(
                port::ATTACK_THUNDERBUG_BOLT.0,
                p,
                port::shell_scale(port::ATTACK_THUNDERBUG_BOLT),
                0.,
                late - delay,
            );
            continue;
        }
        let (effect, units) = if ctx.in_active_area() {
            crate::lightning::OwnedEffect::emit(port::PLANTED_BUG_CORE, Anchor::World(p, yaw))
        } else {
            (Default::default(), 0)
        };
        let mut children = mhfz_sdk::effects::ChildClock::default();
        children.advance(late, port::PLANTED_BUG_CHILDREN, delay, |child| {
            bug_sparks(ctx, child.route, p, yaw);
        });
        with_tracking(ctx, |s| {
            s.bursts.push(BugBurst {
                _effect: effect,
                position: p,
                yaw,
                remaining: delay - late,
                children,
                lifetime: delay,
                area: ctx.character().area(),
            });
            if ctx.in_active_area() && !s.logged_bugs {
                forge::log::prelude::info!(
                    "em057_11 thunderbugs bank=1231 selector=13 accepted={units}"
                );
                s.logged_bugs = true;
            }
        });
    }
}

// 81B42410 only calls 8169C6C2 on the transition into battle.
// Species 146 uses 1000 in all four direction sectors.
pub(super) fn refresh_engagement(ctx: &mut MonsterContext<'_>, intro: bool) -> u8 {
    if !ctx.locally_owned() || ctx.health().0 <= 0 {
        return 0;
    }
    let Some((engaged, waiting)) = with_tracking(ctx, |s| {
        (
            s.engaged,
            matches!(s.opening, Opening::New | Opening::Waiting { .. }),
        )
    }) else {
        return 0;
    };
    if intro && waiting {
        return 0;
    }
    let hunters = ctx.hunters_in_area();
    let recognized = target::update_native(ctx, &hunters, 1000.);
    let battle = ctx.in_battle();
    if battle != engaged {
        with_tracking(ctx, |s| s.engaged = battle);
        if battle {
            return target::engage_all(ctx, &hunters);
        }
    }
    recognized
}

// Keep GU's hunter or Palico choice across macro boundaries. A cleared
// slot can only be recovered while its hunter is still recognized.
pub(super) fn recover_target(ctx: &mut MonsterContext<'_>, idle: bool, recognized: u8) -> bool {
    if !ctx.locally_owned() {
        return false;
    }
    let current = ctx.primary_hunter();
    if !idle {
        if ctx.entering_action()
            && let Some(slot) = current
        {
            with_tracking(ctx, |s| s.hunter = Some(slot));
        }
        return false;
    }
    let Some(previous) = with_tracking(ctx, |s| s.hunter).flatten() else {
        return false;
    };
    if ctx.primary_target_position().is_some() && current.is_none() {
        ctx.schedule_emc();
        return true;
    }
    let valid = |slot: &u8| recognized & (1 << slot) != 0;
    let Some(slot) = current
        .into_iter()
        .chain([previous])
        .chain(0..4)
        .find(valid)
    else {
        if current.is_some() {
            ctx.clear_primary_target();
        }
        return false;
    };
    with_tracking(ctx, |s| s.hunter = Some(slot));
    ctx.track_hunter(slot);
    ctx.schedule_emc();
    true
}

// 81B3727E tests the 30 Hz clock against a random divisor in [10, 19]
// while waiting at the entry waypoint. Coalesce skipped presentation ticks.
fn waiting_flash(ctx: &MonsterContext<'_>) {
    let tick = with_tracking(ctx, |s| {
        let before = (s.waiting_frames / 2.) as u32;
        s.waiting_frames =
            (s.waiting_frames + mhgu_sdk::combat::collision::scene_frames()) % 131072.;
        let tick = (s.waiting_frames / 2.) as u32;
        (tick != before).then_some(tick)
    })
    .flatten();
    if let Some(tick) = tick {
        let interval = 10 + unsafe { particle::random_u32() } % 10;
        if tick.is_multiple_of(interval) {
            let p = ctx.simulation_position();
            if ctx.in_active_area() {
                unsafe { port::EFFECTS.emit(port::FX_1231_7, Anchor::World(p, ctx.yaw())) };
            }
            crate::sound::one_of(ctx, [42, 43], p);
        }
    }
}

// Entry, paired claw leaps and the charged burst read separate EMD rows.
const ENTRY_STANDOFF: f32 = port::EMD[182].floats[0];
const ENTRY_RADIUS: i16 = port::EMD[182].shorts[0];
const CLAW: port::ActionRow = port::EMD[190];
const BURST: port::ActionRow = port::EMD[195];

// 0:19 doubles the row-195 wait in source ticks. The same GU action covers
// waiting, relocation, the pounce and 177, so an action packet alone cannot
// distinguish a waiting-point correction from an actual encounter.
pub(super) const ENTRY_DELAY: f32 = 4. * BURST.shorts[0] as f32;

impl Entry {
    fn initial_target(self) -> [f32; 3] {
        offset(self.point, Angle::from_units(self.yaw), ENTRY_STANDOFF)
    }

    fn launch(self, ctx: &mut MonsterContext<'_>) {
        if ctx.locally_owned() {
            // 81B3784A samples again after the wait, independently of the trail.
            if (ctx.primary_target_position().is_none() || ctx.primary_hunter().is_some())
                && ctx.detected_hunters() & (1 << self.hunter) != 0
                && ctx.hunters_in_area()[usize::from(self.hunter)].is_some()
            {
                ctx.track_hunter(self.hunter);
            }
            // Waiting and 195 share one action. GU has no new type-1 target
            // at takeoff. A stationary target is implicit in the entry pose.
            if ctx.network_controller().is_some() {
                if let Some(goal) = ctx.primary_target_position() {
                    with_tracking(ctx, |s| s.synced.opening_target = Some(goal));
                    let [x, _, z] = self.initial_target();
                    if (x, z) != (goal[0], goal[2]) {
                        network::publish_target(ctx, goal);
                    }
                }
                self.publish(ctx);
            }
        }
        with_tracking(ctx, |s| s.opening = Opening::Attack(self));
        opening(ctx);
    }
}

fn start_entry(ctx: &mut MonsterContext<'_>, from: [f32; 3], entry: Entry) {
    let mut trail = Trail::new(from, entry.point, entry.yaw);
    trail.frames += ENTRY_DELAY - entry.remaining;
    with_tracking(ctx, |s| {
        s.trail = Some(trail);
        s.hunter = Some(entry.hunter);
        s.opening = Opening::Delay(entry);
    });
    ctx.set_yaw(Angle::from_units(entry.yaw));
    ctx.set_motion_position(entry.point);
    ctx.track_hunter(entry.hunter);
    entry.publish(ctx);
}

pub(super) fn opening(ctx: &mut MonsterContext<'_>) {
    let Some(stage) = with_tracking(ctx, |s| s.opening) else {
        return;
    };
    match stage {
        Opening::New => {
            let trigger = match with_tracking(ctx, |s| s.synced.landing) {
                Some(Landing::Point(point)) => point,
                _ => ctx.simulation_position(),
            };
            let from = offset(trigger, Angle::from_units(ctx.yaw()), -ENTRY_STANDOFF);
            ctx.set_motion_position(from);
            ctx.play_clip_blended(182, 0, 0.);
            with_tracking(ctx, |s| s.opening = Opening::Waiting { trigger, from });
        }
        Opening::Waiting { trigger, from } => {
            waiting_flash(ctx);
            if let Some(entry) = with_tracking(ctx, |s| s.stream.pending_entry.take()).flatten() {
                start_entry(ctx, from, entry);
                if entry.remaining == 0. {
                    opening(ctx);
                }
                return;
            }
            if !ctx.locally_owned() {
                return;
            }
            let hunters = ctx.hunters_in_area();
            let hunter = hunters.into_iter().enumerate().find_map(|(i, p)| {
                let p = p?;
                let bearing = Bearing::between_xz((trigger[0], trigger[2]), (p[0], p[2]));
                (bearing.distance <= f32::from(ENTRY_RADIUS)).then_some((i as u8, p))
            });
            if let Some((slot, p)) = hunter {
                let heading = Bearing::between_xz((from[0], from[2]), (p[0], p[2])).yaw;
                // If the adapted F6 offset lies outside the playable floor or behind
                // a wall, use the verified encounter point or the hunter's actual floor.
                let preferred = offset(p, heading, -ENTRY_STANDOFF);
                let preferred_clear = ctx.terrain_blocks_path(p, preferred) == Some(false);
                let start = [preferred_clear.then_some(preferred), Some(trigger), Some(p)]
                    .into_iter()
                    .flatten()
                    .find_map(|mut spot| {
                        spot[1] = ctx.character().floor_at(spot)?;
                        Some(spot)
                    })
                    .unwrap_or_else(|| {
                        forge::log::prelude::warn!(
                            "em057_11 opening floor_at missed; falling back to trigger y={}",
                            p[1] as i32
                        );
                        [trigger[0], p[1], trigger[2]]
                    });
                target::engage_all(ctx, &hunters);
                let engaged = ctx.in_battle();
                with_tracking(ctx, |s| s.engaged = engaged);
                start_entry(
                    ctx,
                    from,
                    Entry {
                        point: start,
                        yaw: heading.units(),
                        hunter: slot,
                        remaining: ENTRY_DELAY,
                    },
                );
                forge::log::prelude::info!(
                    "em057_11 entry hunter={slot} start={:?}",
                    start.map(|v| v as i32)
                );
            }
        }
        Opening::Delay(mut entry) => {
            bugs(ctx);
            let before = entry.remaining;
            entry.remaining = (before - mhgu_sdk::combat::collision::scene_frames()).max(0.);
            if entry.remaining > 0. {
                if libm::ceilf(before / 10.) != libm::ceilf(entry.remaining / 10.) {
                    entry.publish(ctx);
                }
                with_tracking(ctx, |s| s.opening = Opening::Delay(entry));
            } else {
                entry.launch(ctx);
            }
        }
        Opening::Attack(_) | Opening::Burst => {
            let clip = if matches!(stage, Opening::Attack(_)) {
                195
            } else {
                177
            };
            update(ctx, Some(clip));
            crate::lightning::update(ctx, Some(clip));
            crate::combat::tick(ctx, 195, BURST.shorts[1] as u32, 0, 4, true, None);
        }
        Opening::Done => crate::resume(ctx),
    }
}

pub(super) fn opening_hidden(ctx: &MonsterContext<'_>) -> bool {
    with_tracking(ctx, |s| {
        matches!(
            s.opening,
            Opening::New | Opening::Waiting { .. } | Opening::Delay(_)
        )
    })
    .unwrap_or(false)
}

// 81B3CEE4 stores the target during 194 (or the 127 lead-in from 3:41).
// On entering 182 it places the actor along its heading before requesting 195.
pub(super) fn update(ctx: &mut MonsterContext<'_>, clip: Option<u16>) -> bool {
    let entering = ctx.entering_action();
    let start = port::motion(ctx.current_action()).map_or(0., |m| m.1 as f32);
    let frame = if entering {
        if matches!(clip, Some(195)) {
            f32::from(BURST.shorts[1])
        } else {
            start
        }
    } else {
        ctx.character().motion_sample()
    };
    let Some((landing, hold, aim_step)) = with_tracking(ctx, |s| {
        let mut landing = None;
        if entering {
            s.aim_accum = 0.;
            if clip != Some(177) {
                s.synced.phase_turn = None;
            }
            if !matches!(clip, Some(182 | 190 | 195 | 198 | 183 | 179)) {
                s.trail = None;
            }
            s.claw_heading = if matches!(clip, Some(131 | 132)) {
                ctx.target_yaw()
                    .map(|target| (Angle::from_units(ctx.yaw()), target))
            } else {
                None
            };
            s.lunge = if clip == Some(195) || (clip == Some(173) && start > 0.) {
                s.air_target(ctx)
                    .map(|p| lunge(ctx.simulation_position(), p))
            } else {
                None
            };
            s.turn_198_target = None;
            if !matches!(clip, Some(156 | 164)) {
                s.slide_yaw = None;
            }
            let from_clip27 = port::motion(ctx.previous_action()).is_some_and(|m| m.0 == 27);
            match clip {
                Some(27) => s.leap_yaw = Some(Angle::from_units(ctx.yaw())),
                Some(148) => {
                    if !from_clip27 || s.leap_yaw.is_none() {
                        s.leap_yaw = Some(Angle::from_units(ctx.yaw()));
                    }
                }
                _ => s.leap_yaw = None,
            }
            let previous = s.aimed_jump.take();
            s.jump_delay = 0.;
            match clip {
                Some(lead @ (194 | 127 | 126 | 189 | 174 | 198)) => {
                    s.aimed_jump = Some(Jump::new(ctx, lead));
                }
                Some(182) => {
                    if let Some(jump) = previous {
                        s.jump_delay = 2. * f32::from(jump.parameters(s.synced.pass).1);
                    }
                    landing = Some((previous, s.synced.pass, s.synced.landing));
                }
                _ => {}
            }
        } else if s.jump_delay > 0. {
            s.jump_delay = (s.jump_delay - mhgu_sdk::combat::collision::scene_frames()).max(0.);
        }
        // 3:40..42 during 199 and 3:43 during 127/194 use 816A2FEA with 128 units per Vita tick.
        let step = if let Some((first, end, rate)) = match clip {
            Some(25) => Some((32., 58., 910u16)),
            Some(130 | 165) => Some((28., 50., 1820)),
            Some(179 | 180) => Some((90., 100., 4551)),
            Some(190) => Some((8., 30., 1820)),
            Some(198) => Some((6., 50., 364)),
            _ => None,
        } {
            if !entering || (clip == Some(190) && frame >= first && frame < end) {
                let prev = if entering { frame - 2. } else { s.aim_sample };
                // 81D9711C includes the first pose and excludes the last. At the
                // native two-sample tick, count each eligible callback once.
                let ticks = |f: f32| (f - first + 2.).clamp(0., end - first) as u16 / 2;
                ticks(frame).saturating_sub(ticks(prev)) * rate
            } else {
                0
            }
        } else if matches!(clip, Some(126 | 127 | 189 | 194 | 199)) && !entering {
            let dt = mhgu_sdk::combat::collision::scene_frames();
            if dt.is_finite() && dt > 0. {
                s.aim_accum += dt * 64.;
                let units = s.aim_accum as u16;
                s.aim_accum -= f32::from(units);
                units
            } else {
                0
            }
        } else {
            0
        };
        s.aim_sample = frame;
        (landing, s.jump_delay > 0., step)
    }) else {
        return false;
    };
    if let Some((jump, pass, destination)) = landing {
        let resolved = match (destination, jump) {
            (Landing::Local, Some(jump)) if ctx.locally_owned() => jump.resolve(ctx, pass),
            (other, _) => other,
        };
        if let Landing::Point(point) = resolved {
            let before = ctx.simulation_position();
            ctx.set_motion_position(point);
            // A late join may have missed the windup. Only the trail needs it.
            with_tracking(ctx, |s| {
                s.trail = jump.map(|jump| {
                    let from = if jump.lead == 198 { before } else { jump.from };
                    let yaw = if jump.lead == 174 {
                        jump.yaw
                    } else {
                        ctx.yaw()
                    };
                    let mut trail = Trail::new(from, point, yaw);
                    if jump.lead == 174 && pass == Some(52) {
                        trail.extra = 1000.;
                    }
                    if matches!(pass, Some(52 | 58)) {
                        trail.yaw = None;
                    }
                    trail
                });
            });
        }
    }
    if entering
        && clip == Some(128)
        && port::motion(ctx.previous_action()).is_some_and(|m| m.0 == 148)
    {
        // 3:22 and 3:29 reverse yaw when the aerial motion hands off to landing.
        ctx.set_yaw(Angle::from_units(ctx.yaw()).offset(0x8000));
    }
    if matches!(clip, Some(131 | 132))
        && let Some((start, target)) = with_tracking(ctx, |s| s.claw_heading).flatten()
    {
        // Mode 3, 82628B1C. 81B39CA0 latches the bearing before either paw leads.
        let t = ((frame - 14.) / 26.).clamp(0., 1.);
        ctx.set_yaw(start.step_toward(target, (32768. * t) as u16));
    }
    if aim_step > 0
        && let Some(target) = ctx.target_yaw()
    {
        ctx.set_yaw(Angle::from_units(ctx.yaw()).step_toward(target, aim_step));
    }
    bugs(ctx);
    hold && !entering
}

// 81B452F6 / 81B47850 steer on source ticks in [0, 36), after spawning the shell.
pub(super) const fn air_turn_frame(frame: u32) -> bool {
    frame < 36 && frame % 2 == 0
}

pub(super) fn lunge(from: [f32; 3], goal: [f32; 3]) -> (Angle, f32) {
    let b = Bearing::between_xz((from[0], from[2]), (goal[0], goal[2]));
    (b.yaw, b.distance + port::EMD[173].floats[0])
}

impl Tracking {
    fn air_target(&self, ctx: &MonsterContext<'_>) -> Option<[f32; 3]> {
        if let Opening::Attack(entry) = self.opening
            && ctx.network_controller().is_some()
            && port::source_action(ctx.current_action()) == Some((0, 18))
        {
            Some(
                self.synced
                    .opening_target
                    .unwrap_or_else(|| entry.initial_target()),
            )
        } else {
            ctx.primary_target_position()
        }
    }
}

pub(super) fn steer_air(ctx: &mut MonsterContext<'_>) {
    if let Some([x, _, z]) = with_tracking(ctx, |s| s.air_target(ctx)).flatten() {
        let [px, _, pz] = ctx.simulation_position();
        if (px, pz) != (x, z) {
            let target = Bearing::between_xz((px, pz), (x, z)).yaw;
            ctx.set_yaw(Angle::from_units(ctx.yaw()).step_toward(target, 1820));
        }
    }
}

pub(super) fn advance_lunge(ctx: &mut MonsterContext<'_>) {
    let Some((angle, distance)) = with_tracking(ctx, |s| s.lunge).flatten() else {
        return;
    };
    let from = ctx.simulation_position();
    let to = offset(from, angle, distance / 20.);
    if ctx.terrain_blocks_path(from, to) == Some(false) {
        ctx.set_motion_position(to);
    }
}

pub(super) const fn phase_motion_marker(frame: u32) -> bool {
    frame >= 74 && frame < 168 && frame.is_multiple_of(2)
}

pub(super) fn phase_motion(ctx: &mut MonsterContext<'_>, frame: u32) {
    if !phase_motion_marker(frame) {
        return;
    }
    // 81D9724E shifts the 72–110 turn window by two frames. 81B4629C
    // saves the resulting yaw at 82, before the first retreat step.
    if frame <= 110 {
        ctx.set_yaw(Angle::from_units(ctx.yaw()).offset(1725));
    }
    if frame == 82 {
        with_tracking(ctx, |s| {
            s.phase_retreat_yaw = Some(Angle::from_units(ctx.yaw()))
        });
    }
    if frame >= 82
        && let Some(yaw) = with_tracking(ctx, |s| s.phase_retreat_yaw).flatten()
    {
        let from = ctx.simulation_position();
        let to = offset(from, yaw, -1500. / 86.);
        if ctx.terrain_blocks_path(from, to) == Some(false) {
            ctx.set_motion_position(to);
        }
    }
}

pub(super) fn clip_motion(ctx: &mut MonsterContext<'_>, clip: u16, frame: u32) {
    if !frame.is_multiple_of(2) {
        return;
    }
    match clip {
        148 if frame < 38 => {
            let yaw = with_tracking(ctx, |s| s.leap_yaw)
                .flatten()
                .unwrap_or_else(|| Angle::from_units(ctx.yaw()));
            let from = ctx.simulation_position();
            let to = offset(from, yaw, 2500. / 38.);
            if ctx.terrain_blocks_path(from, to) == Some(false) {
                ctx.set_motion_position(to);
            }
        }
        156 if (60..=98).contains(&frame) => {
            if frame == 60 {
                with_tracking(ctx, |s| s.slide_yaw = Some(Angle::from_units(ctx.yaw())));
            }
            if frame < 98
                && let Some(yaw) = with_tracking(ctx, |s| s.slide_yaw).flatten()
            {
                let from = ctx.simulation_position();
                let to = offset(from, yaw, -116. / 38.);
                if ctx.terrain_blocks_path(from, to) == Some(false) {
                    ctx.set_motion_position(to);
                }
            }
            if frame >= 62 {
                ctx.set_yaw(Angle::from_units(ctx.yaw()).offset(517));
            }
        }
        164 if (26..=64).contains(&frame) => {
            if frame == 26 {
                with_tracking(ctx, |s| s.slide_yaw = Some(Angle::from_units(ctx.yaw())));
            }
            if frame < 64
                && let Some(yaw) = with_tracking(ctx, |s| s.slide_yaw).flatten()
            {
                let from = ctx.simulation_position();
                let to = offset(from, yaw, -232. / 38.);
                if ctx.terrain_blocks_path(from, to) == Some(false) {
                    ctx.set_motion_position(to);
                }
            }
            if frame >= 28 {
                ctx.set_yaw(Angle::from_units(ctx.yaw()).offset(-1035));
            }
        }
        183 if (2..=14).contains(&frame) => {
            ctx.set_yaw(Angle::from_units(ctx.yaw()).offset(-4681));
        }
        198 if (2..=14).contains(&frame) => {
            let cur = ctx.yaw();
            let next = if frame == 2 {
                let target = Angle::from_units(cur.wrapping_add(0x8000));
                with_tracking(ctx, |s| s.turn_198_target = Some(target));
                Angle::from_units(cur.wrapping_sub(4681))
            } else if let Some(target) = with_tracking(ctx, |s| s.turn_198_target).flatten() {
                let diff = target.units().wrapping_sub(cur);
                let dist = if diff > 0x8000 {
                    0x10000 - u32::from(diff)
                } else {
                    u32::from(diff)
                };
                if dist < 4681 {
                    target
                } else {
                    Angle::from_units(cur.wrapping_sub(4681))
                }
            } else {
                Angle::from_units(cur.wrapping_sub(4681))
            };
            ctx.set_yaw(next);
        }
        _ => {}
    }
}

fn landing_point(
    ctx: &MonsterContext<'_>,
    from: [f32; 3],
    yaw: u16,
    target: [f32; 3],
    standoff: f32,
) -> Option<[f32; 3]> {
    let distance = Bearing::between_xz((from[0], from[2]), (target[0], target[2])).distance;
    let point = offset(from, Angle::from_units(yaw), distance - standoff);
    ctx.terrain_blocks_path(from, point).map(|blocked| {
        if blocked {
            ctx.primary_target_position().unwrap_or(target)
        } else {
            point
        }
    })
}
