//! Vita 81B378E0 chooses the turn once, against the target bearing at entry.
use crate::{lightning::with_tracking, port};
use mhfz_sdk::monster::target;
use mhgu_sdk::{
    geometry::{Angle, Bearing},
    monster::{
        ActionId,
        context::MonsterContext,
        network::{Codec, Words},
    },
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
    turn: Option<Turn>,
    phase_turn: Option<Turn>,
    claw_heading: Option<(Angle, Angle)>,
    aimed_jump: Option<Jump>,
    pub opening: Opening,
    waiting_frames: f32,
    trail: Option<Trail>,
    logged_bugs: bool,
    hunter: Option<u8>,
    engaged: bool,
    bursts: alloc::vec::Vec<BugBurst>,
    lunge: Option<(Angle, f32)>,
    phase_retreat_yaw: Option<Angle>,
    leap_yaw: Option<Angle>,
    slide_yaw: Option<Angle>,
    turn_198_target: Option<Angle>,
    jump_delay: f32,
    aim_sample: f32,
    aim_accum: f32,
    remote_from: Option<[f32; 3]>,
    pending: Option<(ActionId, Words)>,
    pass: Option<u8>,
    extend_trail: bool,
    landing_hint: Option<[f32; 3]>,
}

struct Jump {
    from: [f32; 3],
    yaw: u16,
    target: [f32; 3],
    standoff: f32,
    wait: i16,
    fixed: Option<[f32; 3]>,
    extra_trail: f32,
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

pub(super) static CODEC: Codec = Codec {
    pack,
    unpack,
    snapshot: None,
};

// GU sends the action, but not the EMC leaf that chose it. Latch the
// phase turn on both peers before the target can move across a sector.
extern "C" fn pack(ctx: &MonsterContext<'_>, action: ActionId, out: &mut Words) {
    out[0] = u32::from(source_macro(ctx).unwrap_or(255));
    match port::motion(action).map(|m| m.0) {
        Some(177) => {
            if let Some(target) = ctx.target_yaw() {
                out[1] = 1;
                out[2] = u32::from(ctx.yaw());
                out[3] = u32::from(target.units());
            }
        }
        Some(182) => {
            // CB330 captures the actor before the teleport. The peer can
            // start the row even if no later position sample has arrived.
            if let Some(point) = with_tracking(ctx, |s| s.aimed_jump.as_ref()?.fixed).flatten() {
                out[0] |= 0x100;
                out[1..].copy_from_slice(&point.map(f32::to_bits));
            }
        }
        _ => {}
    }
    unpack(ctx, action, out);
}

extern "C" fn unpack(ctx: &MonsterContext<'_>, action: ActionId, words: &Words) {
    with_tracking(ctx, |s| s.pending = Some((action, *words)));
}

pub(super) fn enter(ctx: &MonsterContext<'_>, action: ActionId) {
    with_tracking(ctx, |s| {
        let data = s
            .pending
            .take()
            .filter(|(id, _)| *id == action)
            .map(|(_, words)| words);
        s.pass = data.map_or_else(|| source_macro(ctx), |words| Some(words[0] as u8));
        s.landing_hint = data.and_then(|[flags, x, y, z]| {
            let point = [x, y, z].map(f32::from_bits);
            (flags & 0x100 != 0 && point.iter().all(|v| v.is_finite())).then_some(point)
        });
        s.phase_turn = None;
        if port::motion(action).is_some_and(|m| m.0 == 177) {
            s.phase_turn = match data {
                Some([_, 1, start, target]) => {
                    Turn::new(start as u16, Angle::from_units(target as u16))
                }
                Some(_) => None,
                None => ctx
                    .target_yaw()
                    .and_then(|target| Turn::new(ctx.yaw(), target)),
            };
        }
    });
}

pub(super) fn active_phase_turn(ctx: &MonsterContext<'_>) -> Option<u16> {
    with_tracking(ctx, |s| s.phase_turn.map(|t| t.clip)).flatten()
}

pub(super) fn steer_phase_turn(ctx: &mut MonsterContext<'_>) {
    if ctx.locally_owned()
        && let Some(turn) = with_tracking(ctx, |s| s.phase_turn).flatten()
        && ctx.character().motion_sample() >= 10.
    {
        ctx.set_yaw(turn.heading(ctx.character().motion_sample()));
    }
}

#[derive(Default, Clone, Copy)]
pub(super) enum Opening {
    #[default]
    New,
    Waiting([f32; 3]),
    Delay(f32),
    Attack,
    Burst,
    Done,
}

impl Tracking {
    pub(super) fn changed_area(&mut self) {
        // The waiting waypoint belongs to its map. A completed intro stays completed.
        let opening = if matches!(self.opening, Opening::Waiting(_) | Opening::Delay(_)) {
            Opening::New
        } else {
            self.opening
        };
        *self = Self {
            opening,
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
                    "em108 thunderbugs bank=1231 selector=13 accepted={units}"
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
            matches!(s.opening, Opening::New | Opening::Waiting(_)),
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

pub(super) fn opening(ctx: &mut MonsterContext<'_>) {
    let Some(stage) = with_tracking(ctx, |s| s.opening) else {
        return;
    };
    match stage {
        Opening::New => {
            let trigger = ctx.simulation_position();
            if ctx.locally_owned() {
                // The Sanctuary has no Frontier F6 waypoints. Use its encounter point
                // as the trigger and wait beyond the arena-side edge on the entry axis.
                let from = offset(trigger, Angle::from_units(ctx.yaw()), -ENTRY_STANDOFF);
                ctx.set_simulation_position(from);
            }
            ctx.play_clip_blended(182, 0, 0.);
            with_tracking(ctx, |s| s.opening = Opening::Waiting(trigger));
        }
        Opening::Waiting(trigger) => {
            waiting_flash(ctx);
            if !ctx.locally_owned() {
                let cur = ctx.simulation_position();
                let bearing = Bearing::between_xz((trigger[0], trigger[2]), (cur[0], cur[2]));
                if bearing.distance >= 300. {
                    with_tracking(ctx, |s| {
                        s.trail = Some(Trail::new(trigger, cur, bearing.yaw.units()));
                        s.opening = Opening::Delay(4. * f32::from(BURST.shorts[0]));
                    });
                }
                return;
            }
            let hunters = ctx.hunters_in_area();
            let hunter = hunters.into_iter().enumerate().find_map(|(i, p)| {
                let p = p?;
                let bearing = Bearing::between_xz((trigger[0], trigger[2]), (p[0], p[2]));
                (bearing.distance <= f32::from(ENTRY_RADIUS)).then_some((i as u8, p))
            });
            if let Some((slot, p)) = hunter {
                let from = ctx.simulation_position();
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
                            "em108 opening floor_at missed; falling back to trigger y={}",
                            p[1] as i32
                        );
                        [trigger[0], p[1], trigger[2]]
                    });
                target::engage_all(ctx, &hunters);
                let engaged = ctx.in_battle();
                with_tracking(ctx, |s| {
                    s.trail = Some(Trail::new(from, start, heading.units()));
                    s.hunter = Some(slot);
                    s.engaged = engaged;
                    // 0:19 doubles the row-195 wait, in 30 Hz source ticks.
                    s.opening = Opening::Delay(4. * f32::from(BURST.shorts[0]));
                });
                ctx.track_hunter(slot);
                ctx.set_yaw(heading);
                ctx.set_simulation_position(start);
                forge::log::prelude::info!(
                    "em108 entry hunter={slot} start={:?}",
                    start.map(|v| v as i32)
                );
            }
        }
        Opening::Delay(remaining) => {
            bugs(ctx);
            let remaining = remaining - mhgu_sdk::combat::collision::scene_frames();
            if remaining > 0. {
                with_tracking(ctx, |s| s.opening = Opening::Delay(remaining));
            } else {
                // 81B3784A samples the target from the landing position
                // after the wait, independently of the entry trail.
                if ctx.locally_owned()
                    && (ctx.primary_target_position().is_none() || ctx.primary_hunter().is_some())
                    && let Some(slot) = with_tracking(ctx, |s| s.hunter).flatten()
                    && ctx.detected_hunters() & (1 << slot) != 0
                    && ctx.hunters_in_area()[usize::from(slot)].is_some()
                {
                    ctx.track_hunter(slot);
                }
                with_tracking(ctx, |s| s.opening = Opening::Attack);
                opening(ctx);
            }
        }
        Opening::Attack | Opening::Burst => {
            let clip = if matches!(stage, Opening::Attack) {
                195
            } else {
                177
            };
            update(ctx, Some(clip));
            crate::lightning::update(ctx, Some(clip));
            crate::combat::tick(ctx, 195, BURST.shorts[1] as u32, 0, 4, true, None);
        }
        Opening::Done => {
            if ctx.locally_owned() {
                crate::resume(ctx);
            }
        }
    }
}

pub(super) fn opening_hidden(ctx: &MonsterContext<'_>) -> bool {
    with_tracking(ctx, |s| {
        matches!(
            s.opening,
            Opening::New | Opening::Waiting(_) | Opening::Delay(_)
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
                s.phase_turn = None;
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
                ctx.primary_target_position().map(|p| {
                    let from = ctx.simulation_position();
                    let b = Bearing::between_xz((from[0], from[2]), (p[0], p[2]));
                    (b.yaw, b.distance + port::EMD[173].floats[0])
                })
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
            if matches!(clip, Some(194 | 127 | 126 | 189 | 174 | 198)) {
                s.remote_from = Some(ctx.simulation_position());
            }
            if matches!(clip, Some(194 | 127 | 126 | 189)) {
                let (standoff, wait) = if matches!(clip, Some(194 | 127)) {
                    (BURST.floats[0], BURST.shorts[0])
                } else {
                    (CLAW.floats[0], CLAW.shorts[0])
                };
                s.aimed_jump = ctx.primary_target_position().map(|target| Jump {
                    from: ctx.simulation_position(),
                    yaw: ctx.yaw(),
                    target,
                    standoff,
                    wait,
                    fixed: None,
                    extra_trail: 0.,
                });
            } else if clip == Some(174) {
                // 81B3A6F8, 81B3D660 and 81B3EBBC lock the destination at entry.
                // Leaf 52 calls 3:45 and extends its first row of bugs past the landing.
                let extra = if s.pass == Some(52) { 1000. } else { 0. };
                s.aimed_jump = dash(ctx, -1000., 5, extra);
            } else if clip == Some(182) {
                let previous_clip = port::motion(ctx.previous_action()).map(|m| m.0);
                s.extend_trail = previous_clip == Some(174) && s.pass == Some(52);
                landing = if previous_clip == Some(198) {
                    // 3:45 repeats the pass. 3:51 closes to EMD[190]+20 for its final 179.
                    if s.pass == Some(58) {
                        dash(ctx, CLAW.floats[1], CLAW.shorts[0], 0.)
                    } else {
                        dash(ctx, -1000., 5, 0.)
                    }
                } else {
                    previous
                };
                if let Some(jump) = &landing {
                    s.jump_delay = 2. * f32::from(jump.wait);
                }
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
    if !ctx.locally_owned() {
        if clip == Some(182) {
            with_tracking(ctx, |s| {
                if let Some(from) = s.remote_from {
                    let mut cur = s.landing_hint.unwrap_or_else(|| ctx.simulation_position());
                    if s.landing_hint.is_some() {
                        cur[1] = ctx.character().floor_at(cur).unwrap_or(cur[1]);
                    }
                    let b = Bearing::between_xz((from[0], from[2]), (cur[0], cur[2]));
                    if b.distance >= 300. || (s.extend_trail && b.distance > 0.) {
                        let mut trail = Trail::new(from, cur, b.yaw.units());
                        if s.extend_trail {
                            trail.extra = 1000.;
                        }
                        if matches!(s.pass, Some(52 | 58)) {
                            trail.yaw = None;
                        }
                        s.trail = Some(trail);
                        s.remote_from = None;
                    }
                }
            });
        }
        bugs(ctx);
        return false;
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
    if let Some(jump) = landing {
        // 81B3CFBC / 81B3D34E take the distance to the point cached at
        // +116. Only the yaw and actor origin are live at the end of the
        // windup. 81702950 falls back to the current hunter if obstructed.
        let live_target = ctx.primary_target_position().unwrap_or(jump.target);
        let live_yaw = ctx.yaw();
        let preferred = jump.fixed.or_else(|| {
            landing_point(
                ctx,
                ctx.simulation_position(),
                live_yaw,
                jump.target,
                jump.standoff,
            )
        });
        let resolved = [preferred, Some(live_target)]
            .into_iter()
            .flatten()
            .find_map(|mut spot| {
                spot[1] = ctx.character().floor_at(spot)?;
                Some(spot)
            });
        if let Some(point) = resolved {
            ctx.set_simulation_position(point);
            let trail_yaw = if jump.fixed.is_some() {
                jump.yaw
            } else {
                live_yaw
            };
            let mut trail = Trail::new(jump.from, point, trail_yaw);
            trail.extra = jump.extra_trail;
            with_tracking(ctx, |s| {
                if matches!(s.pass, Some(52 | 58)) {
                    trail.yaw = None;
                }
                s.trail = Some(trail);
            });
        }
    }
    bugs(ctx);
    hold && !entering
}

// 81B452F6 / 81B47850 steer on source ticks in [0, 36), after spawning the shell.
pub(super) const fn air_turn_frame(frame: u32) -> bool {
    frame < 36 && frame % 2 == 0
}

pub(super) fn steer_air(ctx: &mut MonsterContext<'_>) {
    if ctx.locally_owned()
        && let Some(target) = ctx.target_yaw()
    {
        ctx.set_yaw(Angle::from_units(ctx.yaw()).step_toward(target, 1820));
    }
}

pub(super) fn advance_lunge(ctx: &mut MonsterContext<'_>) {
    if !ctx.locally_owned() {
        return;
    }
    let Some((angle, distance)) = with_tracking(ctx, |s| s.lunge).flatten() else {
        return;
    };
    let from = ctx.simulation_position();
    let to = offset(from, angle, distance / 20.);
    if ctx.terrain_blocks_path(from, to) == Some(false) {
        ctx.set_simulation_position(to);
    }
}

pub(super) const fn phase_motion_marker(frame: u32) -> bool {
    frame >= 74 && frame < 168 && frame.is_multiple_of(2)
}

pub(super) fn phase_motion(ctx: &mut MonsterContext<'_>, frame: u32) {
    if !ctx.locally_owned() || !phase_motion_marker(frame) {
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
            ctx.set_simulation_position(to);
        }
    }
}

pub(super) fn clip_motion(ctx: &mut MonsterContext<'_>, clip: u16, frame: u32) {
    if !ctx.locally_owned() || !frame.is_multiple_of(2) {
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
                ctx.set_simulation_position(to);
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
                    ctx.set_simulation_position(to);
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
                    ctx.set_simulation_position(to);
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

fn source_macro(ctx: &MonsterContext<'_>) -> Option<u8> {
    (ctx.emc_table() == 1)
        .then(|| {
            port::SOURCE_MACROS
                .get(usize::from(ctx.emc_state()))
                .copied()
        })
        .flatten()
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

fn dash(ctx: &MonsterContext<'_>, standoff: f32, wait: i16, extra_trail: f32) -> Option<Jump> {
    let from = ctx.simulation_position();
    let target = ctx.primary_target_position()?;
    let yaw = ctx.yaw();
    Some(Jump {
        from,
        yaw,
        target,
        standoff,
        wait,
        fixed: Some(landing_point(ctx, from, yaw, target, standoff)?),
        extra_trail,
    })
}
