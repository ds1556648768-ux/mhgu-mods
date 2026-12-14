#![no_std]
extern crate alloc;

use crate::target::Target;
use alloc::{collections::BTreeMap, vec::Vec};
use mhfz_sdk::monster::target::{Targeting, Tracking};
use mhfz_sdk::monster::{self, MonsterPort};
use mhfz_sdk::sound::{MonsterAudio, play_monster_event};
use mhgu_sdk::{
    combat::collision::{hurt::MonsterSpawn, scene_frames},
    geometry::{Angle, Bearing},
    monster::{
        ActionId, BehaviorEvent, MonsterSelector, TransitionMode,
        behavior::BehaviorHooks,
        context::{MonsterContext, MotionSegment},
        hit,
        species::{SpeciesDefinition, SpeciesIcon, SpeciesName},
    },
    particle::Anchor,
    scene::random_u32,
    sound::Bank,
    sync::Shared,
};

mod actions;
mod appearance;
mod aura;
mod ball;
mod combat;
mod control;
mod discharge;
mod flight;
mod lightning;
mod network;
mod particle;
#[path = "../target/assets/bindings.rs"]
mod port;
mod storm;
mod tail;
mod target;

const IDLE: ActionId = ActionId::new(3, 128);
const COLLAPSE: ActionId = ActionId::new(3, 240);
const WAKE_WAIT: ActionId = ActionId::new(3, 241);
const WAKE: ActionId = ActionId::new(3, 242);
const TURN: ActionId = ActionId::new(3, 129);
const PAUSE: ActionId = ActionId::new(3, 130);
const STORM: ActionId = ActionId::new(3, 131 + 63);
const FLIGHT: ActionId = ActionId::new(3, 131 + 65);
const AIR_LAND: ActionId = ActionId::new(3, 243);
const AWAKE_RAGE_MIN: f32 = 2000.;

static SPECIES: SpeciesDefinition = SpeciesDefinition {
    alerts_hunters: Some(true),
    on_create: Some(created),
    ..SpeciesDefinition::custom(
        port::SPECIES,
        port::RESOURCES,
        SpeciesName::Localized([
            None,
            Some(c"Supremacy Doragyurosu"),
            None,
            None,
            None,
            None,
            None,
            Some(c"霸種冥雷龍"),
            Some(c"霸种冥雷龙"),
        ]),
        SpeciesIcon::Texture {
            code: 10095,
            path: c"GUI\\frontier\\species\\em110_09",
        },
    )
};
static SELECTOR: MonsterSelector = MonsterSelector::for_species(port::SPECIES);
static HOOKS: BehaviorHooks = BehaviorHooks {
    on_spawn: Some(spawned),
    on_action_tick: Some(tick),
    on_event: Some(event),
    ..BehaviorHooks::EMPTY
};
// 8169FD78 rejects capture for the source quest's variant 9.
static AILMENTS: mhgu_sdk::monster::ailments::AilmentRules =
    mhgu_sdk::monster::ailments::AilmentRules {
        allow_capture: false,
        on_reaction_enter: Some(control::enter),
        ..monster::EMD_AILMENTS
    };
static PORT: MonsterPort = MonsterPort {
    ailments: Some(&AILMENTS),
    hooks: Some((&SELECTOR, &HOOKS)),
    directions: Some(&port::ATTACK_DIRECTIONS),
    ..MonsterPort::new(&SPECIES)
};
static BASE: Bank = Bank::new(port::SOUND_BASE);
static PLUS: Bank = Bank::new(port::SOUND_PLUS);

#[derive(Default)]
struct State {
    actor: u32,
    spawn: Option<MonsterSpawn>,
    replica: network::Replica,
    awake: bool,
    charge: u8,
    charge_frames: f32,
    wake_frames: Option<f32>,
    flash_frames: [f32; 4],
    awake_clock: f32,
    aura_clock: f32,
    body_clock: f32,
    aura_count: u32,
    rage_zones: bool,
    death_started: bool,
    part_hits: [u8; 8],
    part_four_hit_yaw: u16,
    reaction: &'static [MotionSegment<'static>],
    reaction_hold: f32,
    audio: MonsterAudio,
    motion: actions::Motion,
    control: control::Control,
    effects: discharge::Effects,
    rage_damage: u16,
    requests: &'static [(u8, u8)],
    targeting: Tracking,
    turn_target: Option<Angle>,
    turn_clip: u16,
    turn_elapsed: f32,
    ground_bolts: Vec<combat::GroundBolt>,
    balls: Vec<ball::Ball>,
    attached: Vec<u32>,
    orb: Option<storm::Orb>,
    debris: Vec<storm::Shard>,
    beam: Option<lightning::Beam>,
    flight: flight::Flight,
    air_death: bool,
    air_flinch: bool,
}

fn wake_health((hp, max): (u32, u32)) -> bool {
    hp > 0 && max > 0 && u64::from(hp) * 100 / u64::from(max) <= 40
}

impl State {
    // Each of the three quests starts at full health. A rebuilt, already
    // awakened individual can resume at low HP without replaying the rise.
    fn rebind(&mut self, ctx: &MonsterContext<'_>) {
        let spawn = ctx.spawn();
        let mut next = State {
            actor: ctx.actor_address(),
            spawn: Some(spawn),
            ..State::default()
        };
        if self.awake
            && !self.death_started
            && wake_health(ctx.health())
            && self
                .spawn
                .is_some_and(|old| old.kind == spawn.kind && old.set_id == spawn.set_id)
        {
            next.awake = true;
            next.charge = self.charge;
            next.charge_frames = self.charge_frames;
            next.part_hits = self.part_hits;
            next.targeting.resume_from(&self.targeting);
        }
        *self = next;
    }

    fn awaken(&mut self) {
        if !self.awake {
            self.awake = true;
            self.charge = 120;
            self.charge_frames = 0.;
        }
    }
}

static STATES: Shared<BTreeMap<u16, State>> = Shared::new(BTreeMap::new());

// Game-thread callbacks use the state briefly, then release it before calling GU.
fn with_state<R>(ctx: &MonsterContext<'_>, f: impl FnOnce(&mut State) -> R) -> R {
    STATES.with(|states| {
        let spawn = ctx.spawn();
        let state = states.entry(spawn.set_id).or_default();
        if state.actor != ctx.actor_address() || state.spawn != Some(spawn) {
            state.rebind(ctx);
        }
        f(state)
    })
}

fn action_for(ctx: &MonsterContext<'_>, group: u8, slot: u8) -> ActionId {
    match (group, slot) {
        (0, 5) => PAUSE,
        (1, 2) => TURN,
        port::AIR_REQUEST => AIR_LAND,
        (3, _) => actions::request(ctx, slot),
        _ => IDLE,
    }
}

// 76154 sends netEmAction only for modes 0 and 5. Preserve the offline
// forced transitions, but let GU replicate AI decisions in a linked quest.
fn request(ctx: &mut MonsterContext<'_>, action: ActionId) -> bool {
    let mode = if ctx.network_controller().is_some() {
        TransitionMode::Normal
    } else {
        TransitionMode::Force
    };
    ctx.request_action(action, mode)
}

fn advance(ctx: &mut MonsterContext<'_>) {
    let next = with_state(ctx, |state| {
        let (&(group, slot), rest) = state.requests.split_first()?;
        state.requests = rest;
        Some((group, slot))
    });
    match next.map(|(group, slot)| action_for(ctx, group, slot)) {
        Some(next) if next != ctx.current_action() => {
            request(ctx, next);
        }
        Some(_) => ctx.resume_emc(),
        None => ctx.schedule_emc(),
    }
}

fn interrupt(ctx: &mut MonsterContext<'_>) -> bool {
    if with_state(ctx, |s| !s.awake) && wake_health(ctx.health()) {
        with_state(ctx, |s| {
            s.requests = &[];
            s.rage_damage = 0;
        });
        return request(ctx, COLLAPSE);
    }
    // 81D4E4DE gives collapse priority over the pending rage entry (3:64).
    if with_state(ctx, |s| s.rage_damage >= port::RAGE_THRESHOLD)
        && ctx.start_enrage(port::RAGE_FRAMES)
    {
        with_state(ctx, |s| {
            s.rage_damage = 0;
            s.requests = &[];
        });
        return request(ctx, actions::request(ctx, 64));
    }
    false
}

fn choose(ctx: &mut MonsterContext<'_>) {
    let Some((bearing, height)) = Target::choose(ctx) else {
        return;
    };
    // 816ABB2E reads 8169C81C's 3D distance at actor +2740.
    let distance_sq = bearing.distance * bearing.distance + height * height;
    let phase = if with_state(ctx, |s| s.awake) {
        2
    } else {
        usize::from(ctx.is_enraged())
    };
    let band = port::DISTANCE_LIMITS.partition_point(|&limit| distance_sq > limit * limit);
    let roll = unsafe { random_u32() } as usize & 31;
    let slot = port::SELECTOR[phase][band][roll];
    let requests = port::requests(
        slot,
        Angle::from_units(ctx.yaw())
            .delta_to(bearing.yaw)
            .unsigned_abs(),
    );
    with_state(ctx, |state| state.requests = requests);
    advance(ctx);
}

fn effect(ctx: &MonsterContext<'_>, route: usize) {
    if ctx.in_active_area() {
        unsafe { port::EFFECTS.emit(route, Anchor::World(ctx.character().position(), ctx.yaw())) };
    }
}

fn motion_speed(ctx: &MonsterContext<'_>, action: ActionId, clip: u16) -> f32 {
    // 81D4DC3A. All species-95 EMD base speeds are 1.0 and the quest-rank row is 1.2.
    let reacting = action.group == 10 || [COLLAPSE, WAKE_WAIT, WAKE].contains(&action);
    if reacting || matches!(clip, 143 | 166..=168) || ctx.health().0 == 0 {
        1.
    } else {
        port::BASE_SPEED
            + if ctx.is_enraged() { 0.2 } else { 0. }
            + if with_state(ctx, |s| s.awake) {
                0.1
            } else {
                0.
            }
    }
}

fn begin_clip(ctx: &MonsterContext<'_>, clip: u16) -> f32 {
    combat::clear_attached(ctx);
    // Even another pass of the same clip (163) owns a new beam.
    if let Some(beam) = with_state(ctx, |s| s.beam.take()) {
        beam.cancel(ctx);
    }
    let previous = with_state(ctx, |s| {
        s.effects = discharge::Effects::default();
        let previous = s.audio.clip;
        s.audio.begin(clip, port::motion_sounds(clip), 0, None);
        previous
    });
    play_clip_audio(ctx, 0.);
    actions::begin(ctx, previous, clip)
}

fn carries_attack_heading(clip: u16) -> bool {
    matches!(clip, 121 | 124 | 145..=154)
}

fn play_clip_audio(ctx: &MonsterContext<'_>, sample: f32) {
    let (clip, first, awake, due) = with_state(ctx, |s| {
        let clip = s.audio.clip;
        let first = s.audio.next_index();
        (
            clip,
            first,
            s.awake,
            s.audio.sample(port::motion_sounds(clip), sample),
        )
    });
    for (offset, &(frame, extra, request, joint)) in due.iter().enumerate() {
        // 81D961DC replaces the plus-program request when +0xCC7 is set and row +12 is positive.
        let parameter = port::motion_sound_parameter(clip, first + offset);
        let cue = if awake && extra && parameter > 0 {
            let Ok(cue) = u8::try_from(parameter) else {
                continue;
            };
            cue
        } else {
            request
        };
        play_monster_event(ctx, (frame, extra, cue, joint), &BASE, &PLUS);
    }
}

fn wake_wait(ctx: &mut MonsterContext<'_>) {
    let (first, previous, remaining) = with_state(ctx, |state| {
        let first = state.wake_frames.is_none();
        if first {
            state.awaken();
        }
        let previous = state.wake_frames.unwrap_or(120.);
        let remaining = (previous - scene_frames()).max(0.);
        state.wake_frames = Some(remaining);
        (first, previous, remaining)
    });
    if first {
        BASE.play_monster(ctx, 66);
        effect(ctx, port::FX_142_26);
    }
    for (stamp, cue) in [(90., 64), (60., 65), (30., 63), (0., 59), (0., 53)] {
        if previous > stamp && remaining <= stamp {
            BASE.play_monster(ctx, cue);
        }
    }
    if remaining == 0. {
        request(ctx, WAKE);
    }
}

fn turn(ctx: &mut MonsterContext<'_>, elapsed_samples: f32) {
    let heading = Angle::from_units(ctx.yaw());
    let entering = ctx.entering_action();
    let locked_yaw = entering
        .then(|| Target::current(ctx).map(|bearing| bearing.yaw))
        .flatten();
    let clip_for = |delta: i16| match delta {
        ..=-3642 => 5,
        3642.. => 6,
        _ => 4,
    };
    // 816A35A6 snapshots the target once. 816A36CA can start another turn
    // clip at the boundary, including clip 4 for the last few degrees.
    let (clip, target, step, segment_complete) = with_state(ctx, |s| {
        if entering {
            s.turn_target = locked_yaw;
            s.turn_clip = s
                .turn_target
                .map_or(4, |target| clip_for(heading.delta_to(target)));
            s.turn_elapsed = 0.;
        }
        // The converted clips end at samples 58 / 68 (59 / 69 LMT frames).
        let end = if s.turn_clip == 4 { 58. } else { 68. };
        // Advance yaw using elapsed time. GU can expose the previous clip's
        // final sample or report completion before this turn has finished.
        let previous = s.turn_elapsed;
        if !entering {
            s.turn_elapsed = (previous + elapsed_samples).min(end);
        }
        let units = |sample: f32| (sample / end * 16384.) as u16;
        let step = units(s.turn_elapsed) - units(previous);
        (s.turn_clip, s.turn_target, step, s.turn_elapsed >= end)
    });
    let facing = target.map_or(heading, |target| heading.step_toward(target, step));
    if ctx.locally_owned() && facing != heading {
        ctx.set_yaw(facing);
    }
    if !entering && !segment_complete && target.is_some_and(|target| facing != target) {
        return;
    }
    let sequence = [MotionSegment {
        clip,
        markers: &[],
        transition: MotionSegment::ON_END,
    }];
    ctx.tick_motion_sequence_with(0, &sequence, begin_clip, combat::tick, |ctx| {
        if let Some(target) = target
            && target != facing
        {
            let next = clip_for(facing.delta_to(target));
            with_state(ctx, |s| {
                s.turn_elapsed = 0.;
                s.turn_clip = next;
            });
            let blend = begin_clip(ctx, next);
            ctx.play_clip_blended(next, 0, blend);
        } else {
            advance(ctx);
        }
    });
}

unsafe extern "C" fn tick(ctx: &mut MonsterContext<'_>, action: ActionId) {
    let previous = with_state(ctx, |s| s.audio.clip);
    // The legacy 8168D562 handoff reads the world pose of joint 1.
    let attack_heading = if ctx.locally_owned() && carries_attack_heading(previous) {
        ctx.character().joint_transform(1).and_then(|m| {
            let (x, z) = (m[8], m[10]);
            (x.is_finite() && z.is_finite() && (x * x + z * z) > f32::EPSILON)
                .then(|| Bearing::between_xz((0., 0.), (x, z)).yaw)
        })
    } else {
        None
    };
    tick_action(ctx, action);
    let clip = with_state(ctx, |s| s.audio.clip);
    if clip != previous
        && let Some(heading) = attack_heading
    {
        ctx.set_yaw(heading);
    }
    combat::update_charge(ctx, previous, clip);
    appearance::update(ctx, action);
    network::publish(ctx, scene_frames());
    ctx.set_motion_speed(motion_speed(ctx, action, clip));
}

fn tick_action(ctx: &mut MonsterContext<'_>, action: ActionId) {
    let frames = scene_frames();
    if ctx.locally_owned() && ctx.health().0 > 0 {
        Target::update(ctx, frames);
    }
    if ctx.entering_action() {
        // A new action may wait before playing its first motion.
        combat::clear_attached(ctx);
        with_state(ctx, |s| {
            network::begin(s, action);
            s.motion = actions::Motion::default();
            if action != TURN {
                s.requests = &[];
            }
        });
    }
    let clip = with_state(ctx, |s| s.audio.clip);
    tail::update(ctx);
    let (mut bolts, mut balls, mut debris) = with_state(ctx, |s| {
        (
            core::mem::take(&mut s.ground_bolts),
            core::mem::take(&mut s.balls),
            core::mem::take(&mut s.debris),
        )
    });
    if ctx.health().0 != 0 && ctx.in_active_area() {
        bolts.retain_mut(|bolt| bolt.update(ctx, frames));
        debris.retain_mut(|shard| shard.update(ctx, frames));
        balls.retain_mut(|ball| ball.update(ctx, frames));
    } else {
        bolts.clear(); // The world service retires contacts on area change and death.
        balls.clear();
        debris.clear();
    }
    with_state(ctx, |s| {
        s.ground_bolts = bolts;
        s.balls = balls;
        s.debris = debris;
    });
    storm::Orb::update(ctx, action == STORM);
    lightning::update(ctx, clip, frames);
    discharge::update(ctx, clip, frames);
    if action.group == 11 {
        let first = with_state(ctx, |s| {
            let first = !s.death_started;
            s.death_started = true;
            if first {
                s.air_death = s.flight.airborne;
            }
            first
        });
        if first {
            ctx.restart_motion_sequence();
        }
        if with_state(ctx, |s| s.air_death) {
            play_clip_audio(ctx, ctx.character().motion_sample());
            flight::death(ctx, frames);
            return;
        }
        play_clip_audio(ctx, ctx.character().motion_sample());
        ctx.tick_motion_sequence_with(0, actions::DEATH, begin_clip, combat::tick, |ctx| {
            ctx.finish_slain_motion()
        });
        return;
    }
    if !ctx.entering_action() && action != WAKE_WAIT && !control::handles(action) {
        play_clip_audio(ctx, ctx.character().motion_sample());
    }
    // 81D61ACE invokes 8169B0D6 for 4:28 even if collapse began calm.
    if matches!(action, WAKE_WAIT | WAKE) && !with_state(ctx, |s| s.awake) {
        ctx.start_enrage(port::RAGE_FRAMES);
    } else if ctx.locally_owned()
        && !ctx.is_enraged()
        && !ctx.is_fatigued()
        && with_state(ctx, |s| s.awake && s.targeting.has_recognized_hunter())
    {
        // GU can clear rage during disengagement. Extending a stopped
        // timer does nothing. Restore the minimum without refilling charge.
        ctx.start_enrage(AWAKE_RAGE_MIN);
    }
    let enraged = ctx.is_enraged();
    aura::tick(ctx, frames, enraged);
    if action == ActionId::new(3, 131 + 40) || action == ActionId::new(3, 131 + 26) {
        combat::attack_arc(ctx, clip, frames);
    }
    if action == ActionId::new(3, 131 + 40) {
        if ctx.entering_action() {
            BASE.play_monster(ctx, 56);
            BASE.play_monster(ctx, 62);
        } else {
            let elapsed = with_state(ctx, |s| s.motion.charge_elapsed);
            for (stamp, cue) in [(84., 62), (128., 65)] {
                if elapsed < stamp && elapsed + frames >= stamp {
                    BASE.play_monster(ctx, cue);
                }
            }
            with_state(ctx, |s| s.motion.charge_elapsed += frames);
        }
    }
    let (changed, phase) = with_state(ctx, |s| {
        let changed = s.rage_zones != enraged;
        if enraged {
            s.rage_damage = 0;
        }
        s.rage_zones = enraged;
        for timer in &mut s.flash_frames {
            *timer = (*timer - frames).max(0.);
        }
        let mut phase = None;
        if s.awake {
            s.charge_frames += frames;
            let recharge = (s.charge_frames / 30.) as u8;
            s.charge_frames %= 30.;
            if ctx.locally_owned() || !s.replica.following() {
                s.charge = s.charge.saturating_add(recharge).min(120);
            }
            let previous = s.awake_clock;
            s.awake_clock = (previous + frames) % 33300.;
            if enraged {
                // 81D5C864: threshold at 30 Hz, then reset the counter.
                let band = f32::from(s.charge.saturating_sub(1) / 40);
                let interval =
                    (((1. + band - f32::from(s.charge) / 40.) * 24.) as u32).max(1) as f32 * 2.;
                s.aura_clock += frames;
                let aura = (s.aura_clock >= interval).then(|| {
                    s.aura_clock = 0.;
                    let count = s.aura_count;
                    if s.charge <= 80 {
                        s.aura_count += 1;
                    }
                    count
                });
                phase = Some((previous, frames, s.charge, aura));
            }
        }
        (changed, phase)
    });
    if changed {
        ctx.select_alternate_zones(7, enraged);
    }
    if let Some((before, frames, charge, aura)) = phase {
        // Vita 81D4E4DE keeps at least 1000 native ticks while the awake flag is set.
        ctx.extend_enrage(AWAKE_RAGE_MIN);
        let position = ctx.character().position();
        let crosses = |period: f32| (before % period) + frames >= period;
        if crosses(150.) {
            PLUS.play_monster_at(ctx, 12, position);
        }
        if crosses(90.) {
            let cues: &[u8] = match charge {
                101.. => &[9, 10],
                81..=100 => &[9],
                61..=80 => &[8],
                21..=40 => &[7],
                _ => &[],
            };
            for &cue in cues {
                PLUS.play_monster_at(ctx, cue, position);
            }
        }
        if crosses(74.) {
            let cue = match charge {
                111.. => Some(16),
                71..=80 => Some(15),
                31..=40 => Some(14),
                _ => None,
            };
            if let Some(cue) = cue {
                PLUS.play_monster_at(ctx, cue, position);
            }
        }
        if let Some(count) = aura
            && ctx.in_active_area()
            && let Some(joint) = ctx.character().joint_position(port::JOINT_2 as u16)
        {
            let anchor = Anchor::World(joint, ctx.yaw());
            let route = match charge {
                81.. => port::FX_164_16,
                41..=80 => port::FX_164_17,
                _ => port::FX_164_18,
            };
            unsafe {
                port::EFFECTS.emit(route, anchor);
                if (41..=80).contains(&charge) && count % 3 == 0 || charge <= 40 && count % 5 == 0 {
                    port::EFFECTS.emit(port::FX_164_16, anchor);
                }
            }
        }
    }
    if control::tick(ctx, action) {
        return;
    }
    if action == ActionId::new(10, 7) {
        // 81D4E4DE case 12: ordinary ground flinch, or one of the two
        // topple chains for the third stagger on part four (EMD 60 +32).
        const TOPPLE_INTERVAL: i16 = port::EMD[60].shorts[0];
        const _: () = assert!(TOPPLE_INTERVAL > 0 && TOPPLE_INTERVAL <= u8::MAX as i16);
        let yaw = ctx.yaw();
        let track = with_state(ctx, |s| {
            if ctx.entering_action() {
                s.requests = &[];
                s.air_flinch = s.flight.airborne;
                s.reaction_hold = 2. * f32::from(port::EMD[70].shorts[0]);
                let part = ctx.break_reaction_part();
                s.reaction = if part == 4
                    && s.part_hits[4] != 0
                    && s.part_hits[4] % TOPPLE_INTERVAL as u8 == 0
                {
                    // 8168D35A compares the incoming direction to the actor's heading.
                    let delta = s.part_four_hit_yaw.wrapping_sub(yaw).wrapping_add(0x4000);
                    if !(0x1000..0xe000).contains(&delta) {
                        actions::RIGHT_DOWN
                    } else {
                        actions::LEFT_DOWN
                    }
                } else {
                    actions::FLINCH
                };
            }
            s.reaction
        });
        if with_state(ctx, |s| s.air_flinch) {
            flight::flinch(ctx, frames);
            return;
        }
        let mut held;
        let segments = if let [first, middle, last] = track {
            held = [first.clip, middle.clip, last.clip].map(actions::clip);
            let wait = with_state(ctx, |s| {
                if matches!(clip, 70 | 75) && ctx.character().motion_ended() {
                    s.reaction_hold = (s.reaction_hold - frames).max(0.);
                }
                s.reaction_hold > 0.
            });
            if wait {
                held[1].transition = u32::MAX - 1;
            }
            &held[..]
        } else {
            track
        };
        ctx.tick_motion_sequence_with(0, segments, begin_clip, combat::tick, advance);
        return;
    }
    if action == WAKE_WAIT {
        wake_wait(ctx);
        return;
    }
    if action == WAKE {
        // A peer can receive the rise without having simulated the preceding wait.
        with_state(ctx, State::awaken);
        ctx.tick_motion_sequence_with(
            0,
            actions::REAR_UP,
            begin_clip,
            |ctx, clip, stamp, frame| {
                combat::tick(ctx, clip, stamp, frame);
                if let Some(cue) = match stamp {
                    40 => Some(40),
                    56 => Some(58),
                    112 => Some(39),
                    194 => Some(37),
                    _ => None,
                } {
                    BASE.play_monster(ctx, cue);
                }
            },
            advance,
        );
        return;
    }
    if matches!(action, IDLE | TURN | PAUSE)
        && ctx.locally_owned()
        && ctx.health().0 > 0
        && !with_state(ctx, |s| s.flight.airborne)
        && interrupt(ctx)
    {
        return;
    }
    if action == IDLE && ctx.locally_owned() {
        if with_state(ctx, |s| s.flight.airborne) {
            with_state(ctx, |s| s.requests = &[port::AIR_REQUEST]);
            advance(ctx);
            return;
        }
        choose(ctx);
        if ctx.current_action() != action {
            return;
        }
    }
    if action == TURN {
        turn(ctx, frames * motion_speed(ctx, action, clip));
        return;
    }
    if action == FLIGHT {
        flight::tick(ctx, frames);
        return;
    }
    if action == AIR_LAND {
        flight::land(ctx, frames);
        return;
    }
    let variants;
    let single;
    let segments = if action == COLLAPSE {
        actions::DEATH
    } else if action == IDLE {
        actions::WAIT
    } else if action == PAUSE {
        actions::PAUSE
    } else if let Some((slot, index)) = actions::decode(action) {
        if !ctx.entering_action() {
            let speed = motion_speed(ctx, action, clip);
            actions::steer(ctx, clip, frames, speed);
            if clip == 51
                && matches!(slot, 15 | 19)
                && ctx.character().motion_sample() >= if slot == 15 { 30. } else { 10. }
            {
                advance(ctx);
                return;
            }
            if matches!(clip, 119 | 143)
                && ctx.character().motion_ended()
                && with_state(ctx, |s| {
                    s.motion.hold = (s.motion.hold - frames).max(0.);
                    s.motion.hold > 0.
                })
            {
                return;
            }
        }
        if slot == 38 {
            single = [16, 141, 145 + index, 22].map(actions::clip);
            &single[..]
        } else if slot == 67 {
            variants = actions::pivots(index);
            &variants[..]
        } else {
            actions::sequence(slot)
        }
    } else {
        return;
    };
    if !ctx.entering_action()
        && clip == 17
        && actions::decode(action) == Some((15, 0))
        && !with_state(ctx, |s| s.motion.approach_ready)
    {
        if ctx.character().motion_ended() {
            begin_clip(ctx, 17);
            ctx.play_clip(17, 0);
        }
        return;
    }
    ctx.tick_motion_sequence_with(0, segments, begin_clip, combat::tick, |ctx| {
        if action == COLLAPSE {
            request(ctx, WAKE_WAIT);
        } else {
            advance(ctx);
        }
    });
}

unsafe extern "C" fn spawned(ctx: &mut MonsterContext<'_>) {
    // A received action can already have bound this spawn before ADB3C.
    with_state(ctx, |_| ());
}

unsafe extern "C" fn event(ctx: &mut MonsterContext<'_>, event: BehaviorEvent) {
    if let BehaviorEvent::PartThresholdCrossed { part } = event
        && let Some(index) = (part < 8).then_some(usize::from(part))
    {
        with_state(ctx, |s| {
            s.part_hits[index] = (s.part_hits[index] + 1).min(99);
            if part == 4 {
                s.part_four_hit_yaw = ctx.damage_reaction_yaw().units();
            }
        });
    }
}

extern "C" fn damaged(ctx: &MonsterContext<'_>, _part: u8, amount: i32) {
    let (hp, max) = ctx.health();
    with_state(ctx, |s| {
        if s.awake {
            s.charge = s.charge.saturating_sub(2);
        } else if !ctx.is_enraged() && hp > 0 && max > 0 && amount > 0 {
            // 8168A67C -> 81699828: truncate each hit independently.
            let band = 10 - (10 * u64::from(hp.min(max)) / u64::from(max)) as usize;
            let gain = (amount as f32 * port::RAGE_GAINS[band]) as u16;
            s.rage_damage = s.rage_damage.saturating_add(gain).min(port::RAGE_THRESHOLD);
        }
    });
}

extern "C" fn credit_damage(ctx: &MonsterContext<'_>, slot: u8) {
    let flash = with_state(ctx, |s| {
        if slot < 4 {
            s.targeting.credit_hit(slot);
        }
        if !s.awake {
            return false;
        }
        if let Some(timer) = s.flash_frames.get_mut(usize::from(slot)) {
            if *timer > 0. {
                return false;
            }
            *timer = 60.;
        }
        true
    });
    if flash {
        effect(ctx, port::FX_164_23);
    }
}

extern "C" fn attack_rate_bonus(ctx: &MonsterContext<'_>) -> f32 {
    let rage = if ctx.is_enraged() {
        ctx.attack_rate() * (port::RAGE_ATTACK - 1.)
    } else {
        0.
    };
    rage + with_state(ctx, |s| 2. * f32::from(s.charge) / 120.)
}

extern "C" fn created(ctx: &mut MonsterContext<'_>) {
    // A new quest can reuse the previous actor address, set and revision.
    // Rebind on first use, after GU supplies HP for the cart/re-entry check.
    STATES.with(|states| {
        for state in states
            .values_mut()
            .filter(|s| s.actor == ctx.actor_address())
        {
            state.actor = 0;
        }
    });
    appearance::apply(ctx, 1, 0);
    unsafe { port::EFFECTS.preload() };
}

extern "C" fn bind() {
    if let Err(error) = monster::register(&PORT) {
        forge::log::prelude::error!("em110-supremacy-doragyurosu: {error:?}");
    } else {
        if !mhgu_sdk::monster::network::register(port::SPECIES, &network::CODEC) {
            forge::log::prelude::error!("em110 replication needs the SDK network service");
        }
        if !hit::register_damage_queued(port::SPECIES, damaged)
            || !hit::register_damage_credit(port::SPECIES, credit_damage)
            || !hit::register_attack_rate_bonus(port::SPECIES, attack_rate_bonus)
        {
            forge::log::prelude::error!("霸种冥雷龙的受击压制需要新版 MHGU SDK Runtime");
        }
    }
}

#[allow(clippy::not_unsafe_ptr_arg_deref)]
#[forge::entry]
fn start() {
    monster::when_ready(bind);
}
