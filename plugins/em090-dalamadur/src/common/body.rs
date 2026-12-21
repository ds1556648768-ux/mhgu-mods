//! Shared front actor state machine.
use super::{
    appearance, effects,
    encounter::{self, STANCE_TRANSITIONS},
    heat, hyperbeam, meteors, mining,
    motion::{self, Dive, Recovery},
    network,
    playback::{Playback, Window},
    surfaces,
};
use crate::shah::overheat;
use mhgu_sdk::{
    combat::collision::scene_frames,
    geometry::Bearing,
    monster::{
        ActionId, TransitionMode,
        behavior::BehaviorHooks,
        context::{AttackChannel, MonsterContext, MotionSegment},
    },
};

pub(super) struct BodyState {
    last_action: ActionId,
    saw_action: bool,
    remote_entry: Option<ActionId>,
    phase: u8,
    k03_fired: bool,
    dive: Dive,
    recovery: Recovery,
    fx: effects::SpanTracker,
    blur: Option<effects::Roar>,
    pub(super) carve: Option<mhgu_sdk::gather::BodyCarve>,
    playback: Playback,
    held_primary: Option<u16>,
    heat_rolled: bool,
    ground: overheat::Ground,
    pub(super) materials: Option<appearance::MaterialState>,
}

impl BodyState {
    pub(super) const fn new() -> Self {
        Self {
            last_action: ActionId::new(0, 0),
            saw_action: false,
            remote_entry: None,
            phase: 0,
            k03_fired: false,
            dive: Dive::Start,
            recovery: Recovery::Start,
            fx: effects::SpanTracker::new_const(),
            blur: None,
            carve: None,
            playback: Playback::EMPTY,
            held_primary: None,
            heat_rolled: false,
            ground: overheat::Ground::EMPTY,
            materials: None,
        }
    }

    fn reset_action_locals(&mut self, action: ActionId) {
        self.fx = effects::SpanTracker::new_const();
        self.last_action = action;
        self.saw_action = true;
        self.phase = 0;
        self.k03_fired = false;
        self.heat_rolled = false;
        self.dive = Dive::Start;
        self.recovery = Recovery::Start;
    }
}

pub fn reset_state(pair: &super::Pair) {
    pair.shots
        .with(|shots| *shots = super::breath::Shots::EMPTY);
    pair.body.with(|s| *s = BodyState::new());
}

// 76C7B4 / 770954 / 770EC0 / 7713EC roll once on successful completion,
// never when the stance changes mid-transition or on an interruption.
pub fn finish_transition(ctx: &mut MonsterContext<'_>, transition: u8) {
    let pair = crate::pair(ctx);
    if pair.is_shah()
        && ctx.kind() == pair.assets.body
        && ctx.locally_owned()
        && !pair
            .body
            .with(|s| core::mem::replace(&mut s.heat_rolled, true))
    {
        overheat::reroll(ctx, transition);
        network::publish_body(ctx, 0.);
    }
    ctx.resume_emc();
}

pub fn dive_started(pair: &super::Pair, slot: u8) -> Option<bool> {
    pair.body
        .with(|s| (s.last_action == ActionId::new(7, slot)).then(|| s.dive.displaced()))
}

/// Called from `MonsterReplication::unpack` on remote peers right before GU enters a new action,
/// ensuring per-action phases, beam state, and meteor scheduling reset cleanly on the next tick.
pub fn on_remote_action_change(pair: &super::Pair, action: ActionId) {
    pair.body.with(|s| s.remote_entry = Some(action));
}

pub static HOOKS: BehaviorHooks = BehaviorHooks {
    on_spawn: Some(on_spawn),
    on_action_request: Some(encounter::on_action_request),
    on_action_tick: Some(on_action_tick),
    ..BehaviorHooks::EMPTY
};

const SEG_DEATH: &[MotionSegment<'static>] = &[MotionSegment {
    clip: 829,
    markers: &[0],
    transition: MotionSegment::ON_END,
}];

pub extern "C" fn on_create(ctx: &mut MonsterContext<'_>) {
    let pair = crate::pair(ctx);
    let (hp, max_hp) = ctx.health();
    pair.encounter.with(|e| {
        e.on_body_created(ctx.actor_address(), ctx.character().area());
        e.try_init_hp(hp, max_hp);
    });
    reset_state(pair);
    hyperbeam::reset_state(pair);
    meteors::teardown_without_actor(pair);
    heat::reset(pair);
    mining::teardown(pair);
    surfaces::teardown_body(pair);
    appearance::init_draw_groups(ctx, true);
    unsafe {
        pair.assets.effects.preload();
        pair.assets.body_sound.preload();
    }
    surfaces::preload_body(pair);
}

unsafe extern "C" fn on_spawn(ctx: &mut MonsterContext<'_>) {
    let pair = crate::pair(ctx);
    let (hp, max_hp) = ctx.health();
    pair.encounter.with(|e| {
        if e.body_actor != ctx.actor_address() {
            e.on_body_created(ctx.actor_address(), ctx.character().area());
        }
        e.try_init_hp(hp, max_hp);
    });
    // Re-apply full draw-group mask after GU's post-create model reset (decompiled.c:210516).
    appearance::init_draw_groups(ctx, true);
    appearance::sync_materials(ctx);
    for (slot, pos) in ctx.hunters_in_area().iter().enumerate() {
        if pos.is_some() {
            ctx.engage_hunter(slot as u8);
            ctx.track_hunter(slot as u8);
            break;
        }
    }
    record_clip(pair, 1);
    ctx.play_clip(1, 0);
    super::tail::on_body_spawn(ctx);
}

fn record_clip(pair: &super::Pair, clip: u16) {
    pair.body.with(|s| s.playback.play(clip));
}

fn idle_clip_for_stance(stance: u8) -> u16 {
    match stance {
        0 => 1,
        1 => 21,
        _ => 41,
    }
}

fn behavior_clip_for_stance(stance: u8) -> u16 {
    match stance {
        0 => 2,
        1 => 22,
        _ => 42,
    }
}

// 93947C starts both layers together. 948800 sets the weight once from
// the direction of the target relative to the head's stance-specific pivot.
fn play_attack(ctx: &mut MonsterContext<'_>, slot: u8, blend: f32) {
    let pair = crate::pair(ctx);
    let layers = match slot {
        21 | 23 | 25 | 26 => Some(([534, 537], (4031.3, 2735.3), 42189, 17886.0)),
        40 | 44 => Some(([553, 554], (-1327.5, 3504.5), 16794, 11332.0)),
        87 => Some(([542, 547], (4031.3, 2735.3), 42189, 18204.0)),
        _ => None,
    };
    if let Some((clips, pivot, start, span)) = layers {
        let weight = ctx.primary_target_position().map_or(0.0, |[x, _, z]| {
            let yaw = Bearing::between_xz(pivot, (x, z)).yaw.units();
            let delta = yaw.wrapping_sub(start);
            if delta > 32768 {
                0.0
            } else {
                f32::from(delta) / span
            }
        });
        record_clip(pair, clips[0]);
        ctx.play_clip_pair(clips, 0, blend, 17, weight);
    } else {
        let clip = match slot {
            1 => 516,
            22 => 536,
            41 | 43 | 45 | 46 => 555,
            42 => 557,
            86 => 522,
            88 => 559,
            _ => 513,
        };
        record_clip(pair, clip);
        ctx.play_clip_blended(clip, 0, blend);
    }
}

// 773304 runs independently of the command callback, including during
// idle loops, transitions and staggers. 774D54 checks the sever reaction.
fn update_body_markers(ctx: &mut MonsterContext<'_>, action: ActionId, window: Window) {
    use AttackChannel::{Primary, Secondary};
    let pair = crate::pair(ctx);
    let Window { clip, prev, sample } = window;
    let in_windows = |windows: &[(u16, u16)]| {
        windows
            .iter()
            .any(|&(start, end)| (f32::from(start)..f32::from(end)).contains(&sample))
    };
    let hold = match clip {
        21 if in_windows(&[(10, 22), (32, 72), (590, 600), (680, 690)]) => Some(8),
        41 if in_windows(&[(8, 20), (40, 80), (136, 146), (168, 212)]) => Some(9),
        772 if action == ActionId::new(10, 114) && (1.0..60.0).contains(&sample) => Some(10),
        _ => None,
    };
    let previous = pair
        .body
        .with(|s| core::mem::replace(&mut s.held_primary, hold));
    if previous != hold {
        if let Some(row) = hold {
            ctx.open_sustained_attack_channel(Primary, row);
        } else {
            ctx.close_attack_channel(Primary);
        }
    }
    let crossed = |frame| prev < frame && frame <= sample;
    match clip {
        3 if crossed(170.) => {
            ctx.open_attack_channel(Secondary, 10, 0);
            ctx.open_attack(68);
        }
        769 if crossed(2.) => {
            ctx.open_attack(10);
            ctx.open_attack_channel(Secondary, 41, 0);
        }
        770 if crossed(2.) => {
            ctx.open_attack_channel(Secondary, 10, 0);
            ctx.open_attack(54);
        }
        61..=66 if prev < 230. => {
            // 773908 -> 910C6C -> BFE9DC. 0xC8 is preset 8 with
            // distance attenuation off and horizontal motion enabled.
            for i in 0..20 {
                if crossed((2 + 12 * i) as f32) {
                    ctx.shake_camera_in_area(8, true);
                }
            }
        }
        _ => {}
    }
}

unsafe extern "C" fn on_action_tick(ctx: &mut MonsterContext<'_>, action: ActionId) {
    let pair = crate::pair(ctx);
    ctx.suppress_monster_push();
    let dt = scene_frames().clamp(0.0, 4.0);
    let sample = ctx.character().motion_sample();
    let ended = ctx.character().motion_ended();
    let is_local = ctx.locally_owned();
    // GU 76154 resets status +417 even on identical consecutive actions.
    // Only custom phases consume it here. The sequence helpers own their cursor.
    let custom = matches!((action.group, action.slot),
        (0, 0..=1) | (1, 0..=11 | 50..=92) | (7 | 10, _));
    let entering = if custom {
        ctx.take_action_entry()
    } else {
        ctx.entering_action()
    };
    let (action_changed, interrupted) = pair.body.with(|s| {
        let remote_entry = s.remote_entry.take() == Some(action) && !is_local;
        let changed = !s.saw_action || s.last_action != action || entering || remote_entry;
        if changed {
            let had_offset = s.dive.displaced();
            s.reset_action_locals(action);
            (true, had_offset)
        } else {
            (false, false)
        }
    });
    let blend = if interrupted {
        0.0
    } else {
        motion::ENTRY_BLEND
    };
    if action_changed {
        hyperbeam::stop(ctx);
        // 773F34 resets both root samples and yaw only after an accepted entry.
        motion::reset_origin(ctx);
        pair.encounter.with(|e| {
            if let Some(src) = motion::source_stance(action) {
                e.set_stance(src);
            }
            e.begin_body_action(action);
            // Replicas use the controller's sync sequence and ready flag.
            if !is_local {
                return;
            }
            e.clear_rage_on_entry(action, ctx.break_reaction_part());
            if action.group == 1 && (50..=92).contains(&action.slot) {
                e.synced.sync_seq = e.synced.sync_seq.wrapping_add(1) & 0x1F;
                e.synced.body_sync_ready = true;
                e.synced.body_sync_target = encounter::Encounter::body_sync_target_for(action.slot);
                e.synced.tail_sync_ack = false;
                e.stream.body_dirty = true;
            } else if e.synced.body_sync_ready || e.synced.body_sync_target.is_some() {
                e.synced.body_sync_ready = false;
                e.synced.body_sync_target = None;
                e.synced.tail_sync_ack = false;
                e.stream.body_dirty = true;
            }
        });
        meteors::schedule(ctx, action);
    }

    let stance = pair.encounter.with(|e| {
        e.tick_timers(dt, is_local);
        if action_changed && is_local && e.synced.body_sync_ready {
            e.body_sync_timeout = encounter::SYNC_WAIT;
        }
        if let Some(tp) = ctx.primary_target_position() {
            e.target_pos = tp;
            e.has_target = true;
        }
        e.synced.stance
    });

    encounter::sync_actor_hp_and_rage(ctx, true);
    appearance::sync_materials(ctx);
    appearance::sync_body(ctx);

    let live_clip = ctx.character().packed_motion();
    let (cur_clip, window) = pair
        .body
        .with(|s| s.playback.sample(live_clip, sample, action_changed));
    update_body_markers(ctx, action, window);
    pair.body
        .with(|s| effects::Roar::update(&mut s.blur, ctx, action, window, dt));
    super::breath::update(ctx, dt);
    super::attacks::apply(ctx, action, window);
    if pair.is_shah() {
        pair.body.with(|s| s.ground.update(ctx, window, dt));
    }
    network::publish_body(ctx, dt);
    if cur_clip == 576 {
        pair.body
            .with(|s| s.dive)
            .update_beam(ctx, action.slot, sample);
    }
    surfaces::update_body(ctx, cur_clip);
    mining::update(ctx);
    heat::update(ctx, window.clip, window.sample, dt);
    hyperbeam::update(ctx, cur_clip, sample, dt);
    meteors::update(ctx, dt);
    pair.body.with(|s| s.fx.update(ctx, cur_clip, sample));

    // Synchronized dual death trigger once lethal gate is met and shared HP hits 0.
    let should_die = pair.encounter.with(|e| e.synced.death_triggered);
    if should_die && action.group != 11 {
        let _ = ctx.request_action(ActionId::new(11, 0), TransitionMode::Interrupt);
        return;
    }

    match (action.group, action.slot) {
        (0, 0..=1) | (1, 0..=11) => {
            let clip = if action.group == 1 && action.slot >= 3 {
                behavior_clip_for_stance(stance)
            } else {
                idle_clip_for_stance(stance)
            };
            if action_changed && (live_clip != clip || ended || interrupted) {
                record_clip(pair, clip);
                ctx.play_clip_blended(clip, 0, blend);
            } else if ended {
                ctx.resume_emc();
            }
        }

        // Dual-entity sync handshake (`1:50..92`, MH4U `0x76E374`).
        (1, 50..=92) => {
            let clip = idle_clip_for_stance(stance);
            if action_changed && (live_clip != clip || interrupted) {
                record_clip(pair, clip);
                ctx.play_clip_blended(clip, 0, blend);
            }
            if !is_local {
                return;
            }
            let (target, acked, expired) = pair.encounter.with(|e| {
                (
                    e.synced.body_sync_target,
                    e.mirror_confirmed(),
                    e.body_sync_timeout <= 0.0,
                )
            });
            if !expired && let Some(next) = target {
                if acked {
                    // Keep the rear waiting until our first accepted tick. A rejected
                    // request stays in this action and retries while the ACK is valid.
                    let _ = ctx.request_action(next, TransitionMode::Normal);
                }
                return;
            }
            // 76E374 returns to EMC on timeout. Never start half of a paired motion.
            ctx.resume_emc();
            pair.encounter.with(|e| {
                e.synced.body_sync_ready = false;
                e.synced.body_sync_target = None;
                e.synced.tail_sync_ack = false;
                e.stream.body_dirty = true;
            });
        }

        (2, slot) if (slot as usize) < STANCE_TRANSITIONS.len() => {
            if let Some(clip) = motion::transition(ctx, slot, blend) {
                record_clip(pair, clip);
            }
        }

        // Wait-for-tail stage breaks (`7:60` = k01, `7:61` = k02, MH4U `0x7703D4`/`0x7704F0`).
        // Exact MH4U sequence: stance 0, play idle clip `1`, wait for clip end, then wait until
        // tail exits `7:60`/`7:61` (after breaking k01/k02) before calling `resume_emc()`.
        (7, 60 | 61) => {
            let phase = pair.body.with(|s| s.phase);
            match phase {
                0 => {
                    pair.body.with(|s| s.phase = 1);
                    if live_clip != 1 || interrupted {
                        record_clip(pair, 1);
                        ctx.play_clip_blended(1, 0, blend);
                    }
                }
                1 => {
                    if ended {
                        pair.body.with(|s| s.phase = 2);
                    }
                }
                _ => {
                    let tail_busy = pair.encounter.with(|e| {
                        e.tail_actor != 0 && e.synced.tail_action == ActionId::new(7, action.slot)
                    });
                    if !tail_busy {
                        ctx.resume_emc();
                    }
                }
            }
        }

        // Final stage destruction (`7:62`, exact MH4U `0x77060C`):
        // stance 2 -> clip `563` -> clip `564` (triggers `k03` at frame `1082`) ->
        // set stance 0 + clip `575` -> `resume_emc()`.
        (7, 62) => {
            let phase = pair.body.with(|s| s.phase);
            match phase {
                0 => {
                    pair.body.with(|s| {
                        s.phase = 1;
                        s.k03_fired = false;
                    });
                    record_clip(pair, 563);
                    ctx.play_clip_blended(563, 0, blend);
                }
                1 => {
                    if ended {
                        pair.body.with(|s| s.phase = 2);
                        record_clip(pair, 564);
                        ctx.play_clip_blended(564, 0, 0.0);
                    }
                }
                2 => {
                    if sample >= 1082.0 {
                        let fire = pair.body.with(|s| {
                            if s.k03_fired {
                                false
                            } else {
                                s.k03_fired = true;
                                true
                            }
                        });
                        if fire {
                            encounter::trigger_stage_break(ctx, 3);
                        }
                    }
                    if ended {
                        pair.encounter.with(|e| e.set_stance(0));
                        pair.body.with(|s| s.phase = 3);
                        record_clip(pair, 575);
                        ctx.play_clip_blended(575, 0, 0.0);
                    }
                }
                _ => {
                    if ended {
                        ctx.resume_emc();
                    }
                }
            }
        }

        (7, slot @ 65..=85) => {
            let mut dive = pair.body.with(|s| s.dive);
            if let Some(clip) = dive.tick(ctx, slot, dt, interrupted) {
                record_clip(pair, clip);
            }
            pair.body.with(|s| s.dive = dive);
        }
        (7, 20 | 24) | (10, _) => {
            let mut recovery = pair.body.with(|s| s.recovery);
            if let Some(clip) = recovery.tick(ctx, action, stance, dt, interrupted) {
                record_clip(pair, clip);
            }
            pair.body.with(|s| s.recovery = recovery);
        }
        (7, slot) => {
            if action_changed {
                play_attack(ctx, slot, blend);
            } else if ended {
                ctx.resume_emc();
            }
        }

        // Death (`11:*`, LMT `829`, 749 frames -> body 4× carve point via `finish_slain_motion`).
        (11, _) => {
            let terminal = ctx.tick_motion_sequence_local(
                0,
                SEG_DEATH,
                |_, c| {
                    record_clip(pair, c);
                    blend
                },
                |ctx, _, _, _| {
                    hyperbeam::stop(ctx);
                    meteors::clear(ctx);
                    surfaces::teardown_body(pair);
                    mining::teardown(pair);
                },
            );
            super::mining::corpse(ctx, terminal);
        }

        // Fallback for any other EMC slot -> stance idle & resume.
        _ => {
            let clip = idle_clip_for_stance(stance);
            ctx.tick_motion_action(clip, 0);
        }
    }
    if let Some(entry) = pair.body.with(|s| s.playback.take_entry()) {
        entry.enter(ctx, action);
    }
}
