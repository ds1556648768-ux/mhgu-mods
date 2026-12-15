//! Voljang (红莲狮子 / ヴォージャン, MHF-Z species 158, G-Rank Origin Species) plugin for MHGU 1.4.
#![no_std]
extern crate alloc;

use crate::target::Target;
use alloc::collections::BTreeMap;
use mhfz_sdk::monster::register_port;
use mhfz_sdk::monster::target::{Targeting, Tracking};
use mhfz_sdk::sound::{MonsterAudio, play_monster_event};
use mhgu_sdk::monster::{self, MonsterDefinition, MonsterEntity, Replication};
use mhgu_sdk::{
    combat::collision::{hurt::MonsterSpawn, scene_frames},
    monster::{
        ActionId, BehaviorEvent, TransitionMode,
        ailments::AilmentRules,
        behavior::BehaviorHooks,
        context::MonsterContext,
        species::{
            SpeciesDefinition, SpeciesIcon, SpeciesName,
            notes::{MonsterNote, NoteText, NoteUnlock},
        },
    },
    sound::Bank,
    sync::Shared,
};

mod actions;
mod ai;
mod appearance;
mod combat;
mod control;
mod network;
mod particle;
#[path = "../target/assets/bindings.rs"]
pub(crate) mod port;
mod shells;
mod target;

pub(crate) const IDLE: ActionId = ActionId::new(3, 128);
pub(crate) const PAUSE: ActionId = ActionId::new(3, 129);
pub(crate) const TURN: ActionId = ActionId::new(3, 130);
pub(crate) const HOP: ActionId = ActionId::new(3, 131);
pub(crate) const RAGE_IGNITE: ActionId = ActionId::new(3, 132);
pub(crate) const RAGE_END: ActionId = ActionId::new(3, 133);

const fn note_text(
    jpn: &'static core::ffi::CStr,
    eng: &'static core::ffi::CStr,
    ch_t: &'static core::ffi::CStr,
    ch_s: &'static core::ffi::CStr,
) -> NoteText {
    [
        Some(jpn),
        Some(eng),
        None,
        None,
        None,
        None,
        None,
        Some(ch_t),
        Some(ch_s),
    ]
}

static SPECIES: SpeciesDefinition = SpeciesDefinition {
    alerts_hunters: Some(true),
    on_create: Some(created),
    ..SpeciesDefinition::custom(
        port::SPECIES,
        port::RESOURCES,
        SpeciesName::Localized(note_text(
            c"ヴォージャン",
            c"Voljang",
            c"紅蓮獅子",
            c"红莲狮子",
        )),
        SpeciesIcon::Texture {
            code: 10158,
            path: c"GUI\\frontier\\species\\em111_00",
        },
    )
};

// GU MonsterNote family 5 = Fanged Beast (牙獣種, verified on Rajang em023 at 0x162D9F0).
static NOTE: MonsterNote = MonsterNote {
    description: note_text(
        c"紅蓮の炎を纏う始種の牙獣種。\r\n手の甲の着火石を擦り合わせ、\r\n激昂すると全身に業火を宿す。",
        c"An Origin Fanged Beast wreathed in crimson\r\nflames. It strikes the flint stones on its\r\nknuckles to ignite its entire body in rage.",
        c"身纏紅蓮業火的始種牙獸種。\r\n會摩擦手背上的著火石，\r\n激怒時將烈焰點燃至全身。",
        c"身缠红莲业火的始种牙兽种。\r\n会摩擦手背上的着火石，\r\n激怒时将烈焰点燃至全身。",
    ),
    tips: note_text(
        c"怒り状態では肉質が軟化する反面、\r\n炎の追撃や広範囲の爆発が激化する。\r\n罠や閃光玉は通用しないため注意。",
        c"When enraged its hide softens, yet flames,\r\nlava puddles, and explosions intensify.\r\nTraps, flash bombs, and capture have no effect.",
        c"怒態下部分肉質會軟化，但火焰追擊與\r\n大範圍爆發更加猛烈。\r\n陷阱、閃光玉與捕獲均無效，務必留心。",
        c"怒态下部分肉质会软化，但火焰追击与\r\n大范围爆发更加猛烈。\r\n陷阱、闪光玉与捕获均无效，务必留心。",
    ),
    unlock: NoteUnlock::AfterHunt,
    family: Some(5),
    danger: 6,
    capturable: false,
};

static HOOKS: BehaviorHooks = BehaviorHooks {
    on_spawn: Some(spawned),
    on_action_tick: Some(tick),
    on_event: Some(event),
    ..BehaviorHooks::EMPTY
};

// Capture, flash and traps are disabled. 811428B2 allows ground restraint
// independently (common +1, rank-7 ailment +60 and +76 bit 31).
static AILMENTS: AilmentRules = AilmentRules {
    allow_capture: false,
    on_reaction_enter: Some(control::enter),
    ..mhfz_sdk::monster::EMD_AILMENTS
};

static DEFINITION: MonsterDefinition = MonsterDefinition {
    entities: &[MonsterEntity {
        ailments: Some(&AILMENTS),
        hooks: Some(&HOOKS),
        directions: Some(&port::ATTACK_DIRECTIONS),
        note: Some(&NOTE),
        replication: Some(Replication::Checked(&network::CODEC)),
        on_damage_queued: Some(damaged),
        on_damage_credit: Some(credit_damage),
        attack_rate_bonus: Some(attack_rate_bonus),
        ..MonsterEntity::new(&SPECIES)
    }],
    on_destroy: Some(destroyed),
};

pub(crate) static BASE: Bank = Bank::new(port::SOUND_BASE);

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ReactionKind {
    #[default]
    Small,
    Normal,
    DownLeft,
    DownRight,
    AirFall,
}

pub(crate) struct State {
    actor: u32,
    spawn: Option<MonsterSpawn>,
    replica: network::Replica,
    pub(crate) targeting: Tracking,
    pub(crate) ai: ai::AiState,
    pub(crate) motion: actions::Motion,
    pub(crate) blink: appearance::Blink,
    pub(crate) control: control::Control,
    pub(crate) combat: combat::CombatState,
    pub(crate) shells: shells::ShellEngine,
    audio: MonsterAudio,
    pub(crate) clip: u16,
    pub(crate) speed: f32,
    pub(crate) rage_damage: u16,
    pub(crate) rage_pending: bool,
    pub(crate) rage_visual_unlocked: bool,
    enraged: bool,
    pub(crate) cd_rush: f32,
    pub(crate) cd_meteor: f32,
    pub(crate) airborne: bool,
    pub(crate) vanished: bool,
    pub(crate) part_hits: [u8; 8],
    reaction: ReactionKind,
    reaction_hold: f32,
    death_frames: Option<f32>,
    air_death: bool,
    pub(crate) turn_target: Option<mhgu_sdk::geometry::Angle>,
    pub(crate) turn_clip: u16,
    pub(crate) turn_elapsed: f32,
    pub(crate) sound_seed: u16,
}

impl Default for State {
    fn default() -> Self {
        Self {
            actor: 0,
            spawn: None,
            replica: network::Replica::default(),
            targeting: Tracking::default(),
            ai: ai::AiState::default(),
            motion: actions::Motion::default(),
            blink: appearance::Blink::default(),
            control: control::Control::default(),
            combat: combat::CombatState::default(),
            shells: shells::ShellEngine::default(),
            audio: MonsterAudio::default(),
            clip: 0,
            speed: 0.8,
            rage_damage: 0,
            rage_pending: false,
            rage_visual_unlocked: false,
            enraged: false,
            cd_rush: 0.0,
            cd_meteor: 0.0,
            airborne: false,
            vanished: false,
            part_hits: [0; 8],
            reaction: ReactionKind::Small,
            reaction_hold: 0.0,
            death_frames: None,
            air_death: false,
            turn_target: None,
            turn_clip: 8,
            turn_elapsed: 0.0,
            sound_seed: 1,
        }
    }
}

impl State {
    fn rebind(&mut self, ctx: &MonsterContext<'_>) {
        let spawn = ctx.spawn();
        let (hp, max) = ctx.health();
        let mut next = State {
            actor: ctx.actor_address(),
            spawn: Some(spawn),
            ..State::default()
        };
        // Only carry over live combat state on an in-quest rebuild (damaged monster);
        // a fresh quest starts at full HP (`hp >= max`) and must not inherit prior quest state.
        if self.death_frames.is_none()
            && max > 0
            && hp < max
            && self
                .spawn
                .is_some_and(|old| old.kind == spawn.kind && old.set_id == spawn.set_id)
        {
            next.part_hits = self.part_hits;
            next.rage_damage = self.rage_damage;
            next.rage_pending = self.rage_pending;
            next.cd_rush = self.cd_rush;
            next.cd_meteor = self.cd_meteor;
            next.targeting.resume_from(&self.targeting);
        }
        *self = next;
    }

    /// Vita `G`: enraged, and if currently inside `0:19` (`RAGE_IGNITE`), clip 150 must have reached frame 102.
    pub(crate) fn rage_visual_active(
        &self,
        ctx: &MonsterContext<'_>,
        clip: u16,
        sample: f32,
    ) -> bool {
        if !self.enraged {
            return false;
        }
        if ctx.current_action() == RAGE_IGNITE {
            self.rage_visual_unlocked || (clip == 150 && sample >= 102.0)
        } else {
            true
        }
    }

    /// 81095CAA blocks 4:2/3/4/6/7, but keeps emitting for 4:5 and 4:10/11/12.
    pub(crate) fn flame_loop_suppressed(&self, ctx: &MonsterContext<'_>, action: ActionId) -> bool {
        match (action.group, action.slot) {
            (10, 31) => self.clip == 65 && ctx.is_paralyzed(),
            (10, 32) => self.clip != 62,
            (10, 7 | 14 | 20) => matches!(
                self.reaction,
                ReactionKind::DownLeft | ReactionKind::DownRight
            ),
            _ => false,
        }
    }

    /// Vita `818FE0BE(1) % 2` substitutes 1 only when the previous seed was zero.
    pub(crate) fn next_sound_parity(&mut self) -> bool {
        let s = self.sound_seed.max(1);
        self.sound_seed = ((176u32 * u32::from(s)) % 0xFF53) as u16;
        (self.sound_seed & 1) != 0
    }
}

static STATES: Shared<BTreeMap<u16, State>> = Shared::new(BTreeMap::new());

pub(crate) fn with_state<R>(ctx: &MonsterContext<'_>, f: impl FnOnce(&mut State) -> R) -> R {
    STATES.with(|states| {
        let spawn = ctx.spawn();
        let state = states.entry(spawn.set_id).or_default();
        if state.actor != ctx.actor_address() || state.spawn != Some(spawn) {
            state.rebind(ctx);
        }
        f(state)
    })
}

pub(crate) fn request(ctx: &mut MonsterContext<'_>, action: ActionId) -> bool {
    let mode = if ctx.network_controller().is_some() {
        TransitionMode::Normal
    } else {
        TransitionMode::Force
    };
    ctx.request_action(action, mode)
}

fn action_for(ctx: &MonsterContext<'_>, group: u8, slot: u8) -> ActionId {
    match (group, slot) {
        (0, 5) => PAUSE,
        (0, 19) => RAGE_IGNITE,
        (0, 20) => RAGE_END,
        (1, 3) => TURN,
        (1, 6) => HOP,
        (3, s) => actions::request_group3(ctx, s),
        _ => IDLE,
    }
}

/// Check pending rage ignition (`0:19`) or deferred rage expiry (`0:20`) before group-3 dispatch.
fn check_rage_transition(ctx: &mut MonsterContext<'_>) -> bool {
    if !ctx.locally_owned() || ctx.health().0 == 0 || with_state(ctx, |s| s.airborne) {
        return false;
    }
    let pending = with_state(ctx, |s| s.rage_pending);
    if pending && !ctx.is_enraged() && ctx.start_enrage(port::RAGE_FRAMES) {
        with_state(ctx, |s| {
            s.rage_damage = 0;
            s.rage_pending = false;
            s.rage_visual_unlocked = false;
            s.ai.clear();
        });
        return request(ctx, RAGE_IGNITE);
    }
    // 810914E4 also exits at exactly ten Vita ticks. The timer itself
    // survives a change of controller, unlike a local "expired" latch.
    if ctx.is_enraged() && ctx.enrage_frames() <= 20.0 {
        ctx.end_enrage();
        with_state(ctx, |s| {
            s.rage_damage = 0;
            s.rage_pending = false;
            s.rage_visual_unlocked = false;
            s.ai.clear();
        });
        return request(ctx, RAGE_END);
    }
    false
}

fn advance(ctx: &mut MonsterContext<'_>) {
    if !ctx.locally_owned() {
        return;
    }
    if let Some((group, slot)) = ai::next_continuation(ctx) {
        // 810914E4 intercepts group-3 requests when rage ignition or expiry is pending.
        if group == 3 && check_rage_transition(ctx) {
            return;
        }
        let next = action_for(ctx, group, slot);
        if next != ctx.current_action() {
            request(ctx, next);
        } else {
            ctx.resume_emc();
        }
        return;
    }
    if check_rage_transition(ctx) {
        return;
    }
    ctx.schedule_emc();
}

pub(crate) fn begin_clip(ctx: &MonsterContext<'_>, clip: u16, start_frame: f32) -> f32 {
    let previous = with_state(ctx, |s| {
        let prev = s.clip;
        s.clip = clip;
        s.audio
            .begin(clip, port::motion_sounds(clip), start_frame as u32, None);
        prev
    });
    actions::on_clip_change(ctx, previous, clip);
    combat::begin_clip(ctx, previous, clip, start_frame);
    play_clip_audio(ctx, start_frame);
    actions::blend_frames(ctx.current_action(), previous, clip)
}

/// Start a clip in a custom action state machine, advancing GU's action phase (`status+417`)
/// out of `0` on action entry so `ctx.entering_action()` becomes false on subsequent ticks.
pub(crate) fn start_clip(ctx: &mut MonsterContext<'_>, clip: u16, first_frame: u32) {
    ctx.take_action_entry();
    let blend = begin_clip(ctx, clip, first_frame as f32);
    ctx.play_clip_blended(clip, first_frame, blend);
}

pub(crate) fn play_clip_audio(ctx: &MonsterContext<'_>, sample: f32) {
    let due = with_state(ctx, |s| {
        let clip = s.audio.clip;
        s.audio.sample(port::motion_sounds(clip), sample)
    });
    for &ev in due {
        play_monster_event(ctx, ev, &BASE, &BASE);
    }
}

unsafe extern "C" fn tick(ctx: &mut MonsterContext<'_>, action: ActionId) {
    let frames = scene_frames();

    // Update target perception and cooldown timers.
    if ctx.locally_owned() && ctx.health().0 > 0 {
        Target::update(ctx, frames);
    }
    with_state(ctx, |s| {
        s.cd_rush = (s.cd_rush - frames).max(0.0);
        s.cd_meteor = (s.cd_meteor - frames).max(0.0);
    });

    // Enforce Vita 810919C8 rage clamp: keep >= 10 ticks (20 GU frames) until an eligible action boundary.
    if ctx.locally_owned() && ctx.health().0 > 0 && ctx.is_enraged() && action != RAGE_END {
        ctx.extend_enrage(20.0);
    }

    if ctx.entering_action() {
        combat::on_action_enter(ctx);
        let slot = actions::decode_group3(action);
        // An earlier-arriving snapshot already carries the remaining time
        // for this entry. Restarting it would extend the cooldown on takeover.
        let start_cooldown = matches!(slot, Some(11 | 25))
            && (ctx.locally_owned() || network::remote_stage(ctx, action).is_none());
        with_state(ctx, |s| {
            network::begin(s, action);
            s.motion = actions::Motion::default();
            if start_cooldown {
                if slot == Some(11) {
                    s.cd_rush = 3000.;
                } else {
                    s.cd_meteor = 2100.;
                }
            }
            if action != RAGE_IGNITE {
                s.rage_visual_unlocked = false;
            }
            if slot != Some(25) {
                if action.group == 3 {
                    s.airborne = false;
                }
                s.vanished = false;
            }
        });
    }

    tick_action(ctx, action, frames);
    network::follow(ctx, action);
    ctx.set_flying(with_state(ctx, |s| s.airborne));

    // Only the owner can clear native rage. The corresponding action can
    // reach a replica before GU updates its status, including on death.
    let current = ctx.current_action();
    let enraged = ctx.is_enraged()
        && ctx.health().0 > 0
        && current != RAGE_END
        && current.group != 11
        && !(current.group == 10 && matches!(current.slot, 29 | 30 | 69));
    let (zones_changed, clip, speed) = with_state(ctx, |s| {
        let changed = s.enraged != enraged;
        s.enraged = enraged;
        if enraged {
            s.rage_damage = 0;
            s.rage_pending = false;
        }
        s.speed = actions::motion_speed(s, action);
        if let Some(elapsed) = &mut s.death_frames {
            *elapsed += frames;
        }
        (changed, s.clip, s.speed)
    });
    if zones_changed {
        ctx.select_alternate_zones(7, enraged);
    }

    ctx.set_motion_speed(speed);

    // Run 81095CAA frame spawns, continuous rage flame loop C, motion effects, and shell physics.
    if ctx.health().0 > 0 && action.group != 11 {
        let sample = ctx.character().motion_sample();
        combat::update(ctx, action, clip, sample, frames, speed);
    } else {
        combat::clear_all(ctx);
    }

    appearance::update(ctx, action, frames);
    // 76154 may already have accepted the next action. Its stage, pose
    // and cooldowns are initialized on its own first tick.
    if ctx.current_action() == action {
        network::publish(ctx, frames);
    }
}

fn tick_action(ctx: &mut MonsterContext<'_>, action: ActionId, frames: f32) {
    // Group 11: Death (5:0 ground 68->71, 5:3 air 66->67).
    if action.group == 11 {
        let (first, air_death) = with_state(ctx, |s| {
            let first = s.death_frames.is_none();
            if first {
                s.death_frames = Some(0.);
                s.air_death = s.airborne || action.slot == 1;
                s.vanished = false;
                s.ai.clear();
            }
            (first, s.air_death)
        });
        if first {
            ctx.end_enrage();
            combat::clear_all(ctx);
            ctx.restart_motion_sequence();
        }
        if !first {
            play_clip_audio(ctx, ctx.character().motion_sample());
        }
        if air_death {
            actions::tick_air_fall(ctx, frames, true, |ctx| ctx.finish_slain_motion());
        } else {
            ctx.tick_motion_sequence_with(
                0,
                actions::DEATH_GROUND,
                |ctx, clip| begin_clip(ctx, clip, 0.0),
                |_, _, _, _| {},
                |_| {},
            );
            // The sequence completion callback runs only on the AI owner.
            // Each peer needs its own GU body gather point.
            ctx.finish_slain_motion();
        }
        return;
    }

    // Group 10 sleep, paralysis, stun and ground restraint.
    if control::tick(ctx, action) {
        return;
    }

    if !ctx.entering_action() {
        play_clip_audio(ctx, ctx.character().motion_sample());
    }

    // 9B5AC, 9E5E4, 9E724, 9E83C dispatch separate ground/air pairs.
    // GU also queues a timed ailment until the flying actor lands (10:37).
    if action.group == 10 && matches!(action.slot, 0 | 1 | 7 | 8 | 14 | 15 | 20 | 21 | 37) {
        let kind = with_state(ctx, |s| {
            if ctx.entering_action() {
                s.ai.clear();
                s.vanished = false;
                if s.airborne || matches!(action.slot, 1 | 8 | 15 | 21 | 37) {
                    s.airborne = true;
                    s.reaction = ReactionKind::AirFall;
                } else if action.slot == 0 {
                    s.reaction = ReactionKind::Small;
                } else {
                    let part = ctx.break_reaction_part();
                    let count = s.part_hits[usize::from(part)].max(ctx.part_break_state(part));
                    s.reaction = match part {
                        0 if count < 2 => ReactionKind::Small,
                        0 => ReactionKind::Normal,
                        1 | 2 | 3 | 6 | 7 => ReactionKind::Normal,
                        4 if count >= 2 => ReactionKind::DownRight, // 4:3
                        5 if count >= 2 => ReactionKind::DownLeft,  // 4:2
                        _ => ReactionKind::Small,
                    };
                    s.reaction_hold = 360.0; // 180 Vita ticks for 4:2 / 4:3 topples
                }
            }
            s.reaction
        });

        if kind == ReactionKind::AirFall {
            actions::tick_air_fall(ctx, frames, false, advance);
            return;
        }
        // 4:2 (`DownLeft`: 69 -> 63 [180 ticks] -> 64) and 4:3 (`DownRight`: 70 -> 77 [180 ticks] -> 78).
        // Matches Vita `loc_8109511C`: countdown begins immediately upon entering 63/77 and cuts to 64/78 at 0.
        if matches!(kind, ReactionKind::DownLeft | ReactionKind::DownRight) {
            let (fall_clip, loop_clip, rise_clip) = if kind == ReactionKind::DownRight {
                (70, 77, 78)
            } else {
                (69, 63, 64)
            };
            if ctx.entering_action() {
                with_state(ctx, |s| s.motion.stage = 0);
                start_clip(ctx, fall_clip, 0);
                return;
            }
            let stage = with_state(ctx, |s| s.motion.stage);
            match stage {
                0 => {
                    if ctx.character().motion_ended() {
                        with_state(ctx, |s| {
                            s.motion.stage = 1;
                            s.reaction_hold = 360.0; // 180 Vita ticks
                        });
                        start_clip(ctx, loop_clip, 0);
                    }
                }
                1 => {
                    let expired = with_state(ctx, |s| {
                        s.reaction_hold = (s.reaction_hold - frames).max(0.0);
                        s.reaction_hold <= 0.0
                    });
                    if expired {
                        with_state(ctx, |s| s.motion.stage = 2);
                        start_clip(ctx, rise_clip, 0);
                    } else if ctx.character().motion_ended() {
                        start_clip(ctx, loop_clip, 0);
                    }
                }
                _ => {
                    if ctx.character().motion_ended() {
                        advance(ctx);
                    }
                }
            }
            return;
        }
        let track = match kind {
            ReactionKind::Small => actions::FLINCH_SMALL,
            ReactionKind::Normal => actions::FLINCH_NORMAL,
            ReactionKind::DownLeft | ReactionKind::DownRight | ReactionKind::AirFall => {
                unreachable!()
            }
        };
        ctx.tick_motion_sequence_with(
            0,
            track,
            |ctx, clip| begin_clip(ctx, clip, 0.0),
            |_, _, _, _| {},
            advance,
        );
        return;
    }

    // Rage Ignition (0:19) and Rage End (0:20).
    if action == RAGE_IGNITE {
        actions::tick_rage_ignite(ctx, advance);
        return;
    }
    if action == RAGE_END {
        ctx.tick_motion_sequence_with(
            0,
            actions::RAGE_END_SEQ,
            |ctx, clip| begin_clip(ctx, clip, 0.0),
            |_, _, _, _| {},
            advance,
        );
        return;
    }

    // Idle decision entry (`3:128`).
    if action == IDLE && ctx.locally_owned() {
        if check_rage_transition(ctx) {
            return;
        }
        if let Some((group, slot)) = ai::select(ctx) {
            if group == 3 && check_rage_transition(ctx) {
                return;
            }
            let next = action_for(ctx, group, slot);
            if next != action {
                request(ctx, next);
                return;
            }
        }
    }

    // `1:3` Turn.
    if action == TURN {
        let speed = with_state(ctx, |s| s.speed);
        actions::tick_turn(ctx, frames, speed, advance);
        return;
    }

    // Custom multi-stage group-3 state machines.
    if let Some(slot) = actions::decode_group3(action) {
        match slot {
            7 => {
                actions::tick_sky_leap(ctx, frames);
                return;
            }
            25 => {
                actions::tick_sky_drop(ctx, frames, advance);
                return;
            }
            10 => {
                actions::tick_rush_prep(ctx, frames);
                return;
            }
            11 | 20 => {
                actions::tick_charge(ctx, slot, frames, advance);
                return;
            }
            19 => {
                actions::tick_approach_19(ctx, frames, advance);
                return;
            }
            23 => {
                actions::tick_action_23(ctx, frames, advance);
                return;
            }
            _ => {}
        }
    }

    // Standard single/multi-segment actions (IDLE, PAUSE, HOP, remaining group-3 actions).
    let segments = if action == IDLE {
        actions::WAIT
    } else if action == PAUSE {
        actions::PAUSE_SEQ
    } else if action == HOP {
        actions::HOP_SEQ
    } else if let Some(slot) = actions::decode_group3(action) {
        actions::sequence(slot)
    } else {
        return;
    };

    if !ctx.entering_action() {
        let clip = with_state(ctx, |s| s.clip);
        actions::update_airborne_window(ctx, action, clip);
        actions::steer_standard(ctx, action, clip, frames);
    }

    ctx.tick_motion_sequence_with(
        0,
        segments,
        |ctx, clip| begin_clip(ctx, clip, 0.0),
        |_, _, _, _| {},
        advance,
    );
}

unsafe extern "C" fn spawned(ctx: &mut MonsterContext<'_>) {
    with_state(ctx, |_| ());
}

unsafe extern "C" fn event(ctx: &mut MonsterContext<'_>, ev: BehaviorEvent) {
    if let BehaviorEvent::PartThresholdCrossed { part } = ev
        && part < 8
    {
        let award = with_state(ctx, |s| {
            let slot = &mut s.part_hits[usize::from(part)];
            *slot = (*slot + 1).min(99);
            let count = *slot;
            let mut mask = 0u16;
            for &(credit_part, threshold, bit) in port::BREAK_CREDIT {
                if credit_part == part && count >= threshold {
                    mask |= bit;
                }
            }
            mask
        });
        if award != 0 {
            ctx.mark_broken_parts(award);
        }
    }
}

extern "C" fn damaged(ctx: &MonsterContext<'_>, _part: u8, amount: i32) {
    let (hp, max) = ctx.health();
    if ctx.is_enraged() || hp == 0 || max == 0 || amount <= 0 {
        return;
    }
    with_state(ctx, |s| {
        // 81699694 -> 81699828: integer HP percentage band, truncate each hit independently.
        let band = 10 - (10 * u64::from(hp.min(max)) / u64::from(max)) as usize;
        let gain = (amount as f32 * port::RAGE_GAINS[band]) as u16;
        s.rage_damage = s.rage_damage.saturating_add(gain).min(port::RAGE_THRESHOLD);
        if s.rage_damage >= port::RAGE_THRESHOLD {
            s.rage_pending = true;
        }
    });
}

extern "C" fn credit_damage(ctx: &MonsterContext<'_>, slot: u8) {
    if slot < 4 {
        with_state(ctx, |s| s.targeting.credit_hit(slot));
    }
}

extern "C" fn attack_rate_bonus(ctx: &MonsterContext<'_>) -> f32 {
    if ctx.is_enraged() {
        ctx.attack_rate() * (port::RAGE_ATTACK - 1.0)
    } else {
        0.0
    }
}

extern "C" fn destroyed(actor: u32) {
    // C9D98 retires GU contacts. Drop the plugin-owned particle handles
    // outside STATES, retaining counters for a damaged in-quest rebuild.
    let shells = STATES.with(|states| {
        let state = states.values_mut().find(|s| s.actor == actor)?;
        state.actor = 0;
        state.combat = combat::CombatState::default();
        Some(core::mem::take(&mut state.shells))
    });
    drop(shells);
}

extern "C" fn created(ctx: &mut MonsterContext<'_>) {
    destroyed(ctx.actor_address());
    let (hp, max) = ctx.health();
    if max == 0 || hp >= max {
        STATES.with(|states| states.remove(&ctx.spawn().set_id));
    }
    appearance::apply(ctx, 0);
    unsafe { port::EFFECTS.preload() };
}

extern "C" fn bind() {
    if let Err(error) = register_port(&DEFINITION) {
        forge::log::prelude::error!("em111-voljang: {error:?}");
    }
}

// Forge 1.5 emits forge_onLoad alongside the annotated function.
#[allow(clippy::not_unsafe_ptr_arg_deref)]
mod entry {
    #[forge::entry]
    fn start() {
        super::monster::when_ready(super::bind);
    }
}
