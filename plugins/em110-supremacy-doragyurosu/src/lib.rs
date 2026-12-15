#![no_std]
extern crate alloc;

use crate::target::Target;
use alloc::{collections::BTreeMap, vec::Vec};
use mhfz_sdk::monster::register_port;
use mhfz_sdk::monster::target::{Targeting, Tracking};
use mhfz_sdk::sound::{MonsterAudio, play_monster_event};
use mhgu_sdk::monster::{self, MonsterDefinition, MonsterEntity, Replication};
use mhgu_sdk::{
    combat::collision::{hurt::MonsterSpawn, scene_frames},
    geometry::{Angle, Bearing},
    monster::{
        ActionId, BehaviorEvent, TransitionMode,
        behavior::BehaviorHooks,
        context::MonsterContext,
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
#[rustfmt::skip]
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
        ..mhfz_sdk::monster::EMD_AILMENTS
    };
static DEFINITION: MonsterDefinition = MonsterDefinition {
    entities: &[MonsterEntity {
        ailments: Some(&AILMENTS),
        hooks: Some(&HOOKS),
        directions: Some(&port::ATTACK_DIRECTIONS),
        replication: Some(Replication::Checked(&network::CODEC)),
        on_damage_queued: Some(damaged),
        on_damage_credit: Some(credit_damage),
        attack_rate_bonus: Some(attack_rate_bonus),
        ..MonsterEntity::new(&SPECIES)
    }],
    on_destroy: Some(destroyed),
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
    audio: MonsterAudio,
    motion: actions::Motion,
    control: control::Control,
    effects: discharge::Effects,
    rage_damage: u16,
    requests: &'static [(u8, u8)],
    targeting: Tracking,
    turn_macro: u8,
    turn_target: Option<Angle>,
    turn_clip: u16,
    turn_elapsed: f32,
    attacks: Attacks,
    flight: flight::Flight,
    air_death: bool,
}

// These handles belong to a single GU spawn revision and must not follow
// the actor through a rebind, even when its motion cursor is unchanged.
#[derive(Default)]
struct Attacks {
    ground_bolts: Vec<combat::GroundBolt>,
    balls: Vec<ball::Ball>,
    attached: Vec<u32>,
    orb: Option<storm::Orb>,
    debris: Vec<storm::Shard>,
    beam: Option<lightning::Beam>,
}

fn update_attacks(ctx: &mut MonsterContext<'_>, action: ActionId, clip: u16, frames: f32) {
    let (mut bolts, mut balls, mut debris) = with_state(ctx, |s| {
        (
            core::mem::take(&mut s.attacks.ground_bolts),
            core::mem::take(&mut s.attacks.balls),
            core::mem::take(&mut s.attacks.debris),
        )
    });
    if ctx.health().0 != 0 && ctx.in_active_area() {
        bolts.retain_mut(|bolt| bolt.update(ctx, frames));
        debris.retain_mut(|shard| shard.update(ctx, frames));
        balls.retain_mut(|ball| ball.update(ctx, frames));
    } else {
        // A local hunter can leave while the monster remains in the same
        // area. The SDK still sees a live owner in that case.
        for id in bolts
            .drain(..)
            .filter_map(|b| b.contact)
            .chain(balls.drain(..).filter_map(|b| b.contact))
        {
            ctx.cancel_world_attack(id);
        }
        debris.clear();
    }
    with_state(ctx, |s| {
        s.attacks.ground_bolts = bolts;
        s.attacks.balls = balls;
        s.attacks.debris = debris;
    });
    storm::Orb::update(ctx, action == STORM);
    lightning::update(ctx, clip, frames);
}

fn wake_health((hp, max): (u32, u32)) -> bool {
    hp > 0 && max > 0 && u64::from(hp) * 100 / u64::from(max) <= 40
}

impl State {
    // Each of these three quests starts at full HP. Rebuilding a damaged
    // actor must not undo part progress or rage earned before awakening.
    fn rebind(&mut self, ctx: &MonsterContext<'_>) {
        let spawn = ctx.spawn();
        let mut next = State {
            actor: ctx.actor_address(),
            spawn: Some(spawn),
            ..State::default()
        };
        let (hp, max) = ctx.health();
        if hp > 0
            && hp < max
            && !self.death_started
            && (!self.awake || wake_health((hp, max)))
            && self
                .spawn
                .is_some_and(|old| old.kind == spawn.kind && old.set_id == spawn.set_id)
        {
            if self.actor == next.actor && !ctx.entering_action() {
                // Same live object, same GU action cursor. Retain its clip,
                // movement, marker progress and any pending recovery.
                self.spawn = next.spawn;
                self.replica.revise();
                return;
            }
            next.awake = self.awake;
            next.charge = self.charge;
            next.charge_frames = self.charge_frames;
            next.rage_damage = self.rage_damage;
            next.part_hits = self.part_hits;
            next.part_four_hit_yaw = self.part_four_hit_yaw;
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

// Keep the map lookup and revision change shared across all callbacks.
fn lookup<'a>(
    states: &'a mut BTreeMap<u16, State>,
    ctx: &MonsterContext<'_>,
    retired: &mut Option<Attacks>,
) -> &'a mut State {
    let spawn = ctx.spawn();
    let state = states.entry(spawn.set_id).or_default();
    if state.actor != ctx.actor_address() || state.spawn != Some(spawn) {
        *retired = Some(core::mem::take(&mut state.attacks));
        state.rebind(ctx);
    }
    state
}

// Particle destructors call back into GU. Release them outside the lock.
fn with_state<R>(ctx: &MonsterContext<'_>, f: impl FnOnce(&mut State) -> R) -> R {
    let mut retired = None;
    let result = STATES.with(|states| f(lookup(states, ctx, &mut retired)));
    drop(retired);
    result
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
    with_state(ctx, |s| {
        s.requests = requests;
        s.turn_macro = slot;
    });
    advance(ctx);
}

fn effect(ctx: &MonsterContext<'_>, route: usize) {
    if ctx.in_active_area() {
        unsafe { port::EFFECTS.emit(route, Anchor::World(ctx.character().position(), ctx.yaw())) };
    }
}

fn motion_speed(ctx: &MonsterContext<'_>, action: ActionId, clip: u16) -> f32 {
    // 81D4DC3C: 1165/1166 and 1168 reset speed. The three wing strikes
    // (1167) retain the rank, rage and awakening multipliers.
    let reacting = action.group == 10 || [COLLAPSE, WAKE_WAIT, WAKE].contains(&action);
    if reacting || matches!(clip, 143 | 165 | 166 | 168) || ctx.health().0 == 0 {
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
    if let Some(beam) = with_state(ctx, |s| s.attacks.beam.take()) {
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
    ctx.take_action_entry();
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

fn start_turn(ctx: &mut MonsterContext<'_>, heading: Angle) {
    let clip = with_state(ctx, |s| {
        let delta = s.turn_target.map_or(0, |target| heading.delta_to(target));
        s.turn_clip = match delta {
            ..=-3642 => 5,
            3642.. => 6,
            _ => 4,
        };
        s.turn_elapsed = 0.;
        s.turn_clip
    });
    let blend = begin_clip(ctx, clip);
    ctx.play_clip_blended(clip, 0, blend);
}

fn turn(ctx: &mut MonsterContext<'_>, elapsed_samples: f32) {
    let heading = Angle::from_units(ctx.yaw());
    // 816A35A6 locks the bearing once. A synchronized action already
    // carries the sender's bearing even if the local target has moved.
    if ctx.take_action_entry() {
        let local = Target::current(ctx).map(|b| b.yaw);
        with_state(ctx, |s| s.turn_target = s.turn_target.or(local));
        start_turn(ctx, heading);
        return;
    }
    let (target, step, segment_complete, ended) = with_state(ctx, |s| {
        // Ignore stale final samples left by the previous LMT. Clips 4
        // and 5/6 end at 58 and 68 respectively (59 / 69 LMT frames).
        let end = if s.turn_clip == 4 { 58. } else { 68. };
        let previous = s.turn_elapsed;
        s.turn_elapsed = (previous + elapsed_samples).min(end);
        let units = |sample: f32| (sample / end * 16384.) as u16;
        let step = units(s.turn_elapsed) - units(previous);
        (
            s.turn_target,
            step,
            s.turn_elapsed >= end,
            s.motion.ended_for.is_some(),
        )
    });
    if !ctx.locally_owned() {
        return;
    }
    let facing = target.map_or(heading, |target| heading.step_toward(target, step));
    if facing != heading {
        ctx.set_yaw(facing);
    }
    if !ended {
        return;
    }
    // 816A36CA starts another segment when a quarter turn was insufficient.
    if target.is_none_or(|t| t == facing) {
        advance(ctx);
    } else if segment_complete {
        start_turn(ctx, facing);
    }
}

unsafe extern "C" fn tick(ctx: &mut MonsterContext<'_>, action: ActionId) {
    let previous = with_state(ctx, |s| s.audio.clip);
    // The legacy 8168D562 handoff reads the world pose of joint 1.
    let attack_heading =
        if ctx.locally_owned() && !ctx.entering_action() && carries_attack_heading(previous) {
            ctx.character().joint_transform(1).and_then(|m| {
                let (x, z) = (m[8], m[10]);
                (x.is_finite() && z.is_finite() && (x * x + z * z) > f32::EPSILON)
                    .then(|| Bearing::between_xz((0., 0.), (x, z)).yaw)
            })
        } else {
            None
        };
    tick_action(ctx, action);
    // BF340 snaps mode 0 to the floor. BC8B0 also selects the matching wall
    // probe and damage reaction family on each peer.
    ctx.set_flying(with_state(ctx, |s| s.flight.airborne));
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
                s.turn_macro = 0;
            }
        });
    } else {
        let ended = ctx.character().motion_ended();
        with_state(ctx, |s| {
            if ended || s.motion.ended_for.is_some() {
                *s.motion.ended_for.get_or_insert(0.) += frames;
            }
        });
    }
    let clip = with_state(ctx, |s| s.audio.clip);
    tail::update(ctx);
    update_attacks(ctx, action, clip, frames);
    discharge::update(ctx, clip, frames);
    if action.group == 11 {
        let first = with_state(ctx, |s| {
            let first = !s.death_started;
            s.death_started = true;
            if first {
                s.air_death = s.flight.airborne || matches!(action.slot, 1 | 28);
                s.flight.airborne = s.air_death;
            }
            first
        });
        if first {
            ctx.restart_motion_sequence();
        } else {
            play_clip_audio(ctx, ctx.character().motion_sample());
        }
        if with_state(ctx, |s| s.air_death) {
            flight::death(ctx, frames);
        } else {
            ctx.tick_motion_sequence_with(0, actions::DEATH, begin_clip, combat::tick, |_| {});
            // Sequence completion is owner-only. Each peer needs its own
            // local AC6C4 body point once the death pose finishes.
            ctx.finish_slain_motion();
        }
        return;
    }
    if !ctx.entering_action() && action != WAKE_WAIT {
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
    if control::tick(ctx, action, frames) {
        return;
    }
    if action == WAKE_WAIT {
        wake_wait(ctx);
        return;
    }
    if action == WAKE {
        // A peer can receive the rise without having simulated the preceding wait.
        with_state(ctx, State::awaken);
        actions::play(
            ctx,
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
    let mut charged;
    let mut paused;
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
        }
        if matches!(slot, 17 | 40) {
            let wait = port::EMD[119].shorts[0] * if slot == 40 { 2 } else { 1 };
            charged = [119, 120].map(actions::clip);
            charged[0].transition = actions::after_end(ctx, 119, wait);
            &charged[..]
        } else if slot == 36 {
            paused = [16, 142, 143, 144, 22].map(actions::clip);
            paused[2].transition = actions::after_end(ctx, 143, 3);
            &paused[..]
        } else if slot == 38 {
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
    actions::play(ctx, segments, begin_clip, combat::tick, |ctx| {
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
            s.part_hits[index] = (s.part_hits[index] + 1)
                .max(ctx.part_break_state(part))
                .min(99);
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

extern "C" fn destroyed(actor: u32) {
    // C9D98 retires the GU contacts. Release owned particle units now,
    // outside the state borrow, even if this set never spawns again.
    let retired = STATES.with(|states| {
        states
            .values_mut()
            .filter(|s| s.actor == actor)
            .map(|state| {
                state.actor = 0;
                core::mem::take(&mut state.attacks)
            })
            .collect::<Vec<_>>()
    });
    drop(retired);
}

extern "C" fn created(ctx: &mut MonsterContext<'_>) {
    // A new quest can reuse the previous actor address, set and revision.
    // Rebind on first use, after GU supplies HP for the cart/re-entry check.
    destroyed(ctx.actor_address());
    appearance::apply(ctx, 1, 0);
    unsafe { port::EFFECTS.preload() };
}

extern "C" fn bind() {
    if let Err(error) = register_port(&DEFINITION) {
        forge::log::prelude::error!("em110-supremacy-doragyurosu: {error:?}");
    }
}

// The macro emits forge_onLoad beside start. Scope the exception to its ABI glue.
#[allow(clippy::not_unsafe_ptr_arg_deref)]
mod entry {
    #[forge::entry]
    fn start() {
        super::monster::when_ready(super::bind);
    }
}
