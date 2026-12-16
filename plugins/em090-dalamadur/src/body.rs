//! Dalamadur front body (`em090_00`, MH4U `uEm024`) behavior state machine.
use crate::{
    appearance, effects, heat, hyperbeam, meteors, mining,
    motion::{self, Dive, Recovery},
    network, port,
    shared::{self, ENCOUNTER, SOUND_BODY, STANCE_TRANSITIONS},
    surfaces,
};
use mhgu_sdk::{
    combat::collision::scene_frames,
    geometry::Bearing,
    monster::{
        ActionId, TransitionMode,
        behavior::BehaviorHooks,
        context::{MonsterContext, MotionSegment},
    },
    sync::Shared,
};

struct BodyState {
    clip: u16,
    last_action: ActionId,
    saw_action: bool,
    remote_entry: Option<ActionId>,
    phase: u8,
    k03_fired: bool,
    dive: Dive,
    recovery: Recovery,
    fx: effects::SpanTracker,
}

impl BodyState {
    const fn new() -> Self {
        Self {
            clip: 0,
            last_action: ActionId::new(0, 0),
            saw_action: false,
            remote_entry: None,
            phase: 0,
            k03_fired: false,
            dive: Dive::Start,
            recovery: Recovery::Start,
            fx: effects::SpanTracker::new_const(),
        }
    }

    fn reset_action_locals(&mut self, action: ActionId) {
        self.fx = effects::SpanTracker::new_const();
        self.last_action = action;
        self.saw_action = true;
        self.phase = 0;
        self.k03_fired = false;
        self.dive = Dive::Start;
        self.recovery = Recovery::Start;
    }
}

static STATE: Shared<BodyState> = Shared::new(BodyState::new());

pub fn reset_state() {
    STATE.with(|s| *s = BodyState::new());
}

pub fn dive_started(slot: u8) -> Option<bool> {
    STATE.with(|s| (s.last_action == ActionId::new(7, slot)).then(|| s.dive.displaced()))
}

/// Called from `MonsterReplication::unpack` on remote peers right before GU enters a new action,
/// ensuring per-action phases, beam state, and meteor scheduling reset cleanly on the next tick.
pub fn on_remote_action_change(action: ActionId) {
    STATE.with(|s| s.remote_entry = Some(action));
}

pub static HOOKS: BehaviorHooks = BehaviorHooks {
    on_spawn: Some(on_spawn),
    on_action_request: Some(shared::on_action_request),
    on_action_tick: Some(on_action_tick),
    ..BehaviorHooks::EMPTY
};

const SEG_DEATH: &[MotionSegment<'static>] = &[MotionSegment {
    clip: 829,
    markers: &[0],
    transition: MotionSegment::ON_END,
}];

pub extern "C" fn on_create(ctx: &mut MonsterContext<'_>) {
    let (hp, max_hp) = ctx.health();
    ENCOUNTER.with(|e| {
        e.on_body_created(ctx.actor_address(), ctx.character().area());
        e.try_init_hp(hp, max_hp);
    });
    reset_state();
    hyperbeam::reset_state();
    meteors::teardown_without_actor();
    heat::reset();
    mining::teardown();
    surfaces::teardown_body();
    appearance::init_draw_groups(ctx, true);
    unsafe {
        port::EFFECTS.preload();
        SOUND_BODY.preload();
    }
    surfaces::preload_body();
}

unsafe extern "C" fn on_spawn(ctx: &mut MonsterContext<'_>) {
    let (hp, max_hp) = ctx.health();
    ENCOUNTER.with(|e| {
        if e.body_actor != ctx.actor_address() {
            e.on_body_created(ctx.actor_address(), ctx.character().area());
        }
        e.try_init_hp(hp, max_hp);
    });
    // Re-apply full draw-group mask after GU's post-create model reset (decompiled.c:210516).
    appearance::init_draw_groups(ctx, true);
    for (slot, pos) in ctx.hunters_in_area().iter().enumerate() {
        if pos.is_some() {
            ctx.engage_hunter(slot as u8);
            ctx.track_hunter(slot as u8);
            break;
        }
    }
    record_clip(1);
    ctx.play_clip(1, 0);
    crate::tail::on_body_spawn(ctx);
}

fn record_clip(clip: u16) {
    STATE.with(|s| s.clip = clip);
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

fn schedule_meteors_for_action(ctx: &MonsterContext<'_>, action: ActionId) {
    if action.group == 2 && (action.slot as usize) < STANCE_TRANSITIONS.len() {
        let tr = STANCE_TRANSITIONS[action.slot as usize];
        meteors::start_mode(ctx, tr.meteor_mode, tr.meteor_duration);
    } else if action.group == 7 && matches!(action.slot, 0..=4 | 20..=26 | 40..=46) {
        let (hp_bucket, stage, enraged) =
            ENCOUNTER.with(|e| (e.hp_bucket(), e.stage_progress(), e.synced.enraged));
        if hp_bucket >= 2 {
            let mode = if stage >= 1 && enraged {
                3
            } else if hp_bucket >= 4 {
                2
            } else {
                1
            };
            meteors::start_mode(ctx, mode, 900.0);
        }
    }
}

fn body_attack_row(slot: u8) -> Option<u16> {
    match slot {
        0 | 2 | 3 | 4 => Some(2),
        1 => Some(4),
        21 | 22 | 23 | 25 | 26 => Some(6),
        40 | 44 => Some(7),
        41..=43 | 45..=46 => Some(60),
        86..=88 => Some(8),
        _ => None,
    }
}

// 93947C starts both layers together. 948800 sets the weight once from
// the direction of the target relative to the head's stance-specific pivot.
fn play_attack(ctx: &mut MonsterContext<'_>, slot: u8, blend: f32) {
    let pair = match slot {
        21 | 23 | 25 | 26 => Some(([534, 537], (4031.3, 2735.3), 42189, 17886.0)),
        40 | 44 => Some(([553, 554], (-1327.5, 3504.5), 16794, 11332.0)),
        87 => Some(([542, 547], (4031.3, 2735.3), 42189, 18204.0)),
        _ => None,
    };
    if let Some((clips, pivot, start, span)) = pair {
        let weight = ctx.primary_target_position().map_or(0.0, |[x, _, z]| {
            let yaw = Bearing::between_xz(pivot, (x, z)).yaw.units();
            let delta = yaw.wrapping_sub(start);
            if delta > 32768 {
                0.0
            } else {
                f32::from(delta) / span
            }
        });
        record_clip(clips[0]);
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
        record_clip(clip);
        ctx.play_clip_blended(clip, 0, blend);
    }
    if let Some(row) = body_attack_row(slot) {
        ctx.open_attack(row);
    }
}

unsafe extern "C" fn on_action_tick(ctx: &mut MonsterContext<'_>, action: ActionId) {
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
    let (action_changed, interrupted) = STATE.with(|s| {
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
        ENCOUNTER.with(|e| {
            if let Some(src) = motion::source_stance(action) {
                e.set_stance(src);
            }
            e.body_action = action;
            e.body_action_timer = 0.0;
            e.min_hp_ratio = if e.stage_progress() < 3 { 0.17 } else { 0.0 };
            // Replicas use the controller's sync sequence and ready flag.
            if !is_local {
                return;
            }
            if action.group == 1 && (50..=92).contains(&action.slot) {
                e.synced.sync_seq = e.synced.sync_seq.wrapping_add(1) & 0x1F;
                e.synced.body_sync_ready = true;
                e.synced.body_sync_target = shared::Encounter::body_sync_target_for(action.slot);
                e.synced.tail_sync_ack = false;
                e.stream.body_dirty = true;
            } else if e.synced.body_sync_ready || e.synced.body_sync_target.is_some() {
                e.synced.body_sync_ready = false;
                e.synced.body_sync_target = None;
                e.synced.tail_sync_ack = false;
                e.stream.body_dirty = true;
            }
        });
        schedule_meteors_for_action(ctx, action);
    }

    let stance = ENCOUNTER.with(|e| {
        e.tick_timers(dt, is_local);
        if action_changed && is_local && e.synced.body_sync_ready {
            e.body_sync_timeout = shared::SYNC_WAIT;
        }
        if let Some(tp) = ctx.primary_target_position() {
            e.target_pos = tp;
            e.has_target = true;
        }
        e.synced.stance
    });

    shared::sync_actor_hp_and_rage(ctx, true);
    appearance::sync_body(ctx);
    network::publish_body(ctx, dt);

    let live_clip = ctx.character().packed_motion();
    let cur_clip = if live_clip != 0 {
        record_clip(live_clip);
        live_clip
    } else {
        STATE.with(|s| s.clip)
    };
    if cur_clip == 576 {
        STATE.with(|s| s.dive).update_beam(ctx, action.slot, sample);
    }
    surfaces::update_body(ctx, cur_clip);
    mining::update(ctx, cur_clip);
    heat::update(ctx, cur_clip, sample, dt);
    hyperbeam::update(ctx, cur_clip, sample, dt);
    meteors::update(ctx, dt);
    STATE.with(|s| s.fx.update(ctx, cur_clip, sample));

    // Synchronized dual death trigger once lethal gate is met and shared HP hits 0.
    let should_die = ENCOUNTER.with(|e| e.synced.death_triggered);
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
                record_clip(clip);
                ctx.play_clip_blended(clip, 0, blend);
            } else if ended {
                ctx.resume_emc();
            }
        }

        // Dual-entity sync handshake (`1:50..92`, MH4U `0x76E374`).
        (1, 50..=92) => {
            let clip = idle_clip_for_stance(stance);
            if action_changed && (live_clip != clip || interrupted) {
                record_clip(clip);
                ctx.play_clip_blended(clip, 0, blend);
            }
            if !is_local {
                return;
            }
            let (target, acked, expired) = ENCOUNTER.with(|e| {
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
            ENCOUNTER.with(|e| {
                e.synced.body_sync_ready = false;
                e.synced.body_sync_target = None;
                e.synced.tail_sync_ack = false;
                e.stream.body_dirty = true;
            });
        }

        (2, slot) if (slot as usize) < STANCE_TRANSITIONS.len() => {
            if let Some(clip) = motion::transition(ctx, slot, blend) {
                record_clip(clip);
            }
        }

        // Wait-for-tail stage breaks (`7:60` = k01, `7:61` = k02, MH4U `0x7703D4`/`0x7704F0`).
        // Exact MH4U sequence: stance 0, play idle clip `1`, wait for clip end, then wait until
        // tail exits `7:60`/`7:61` (after breaking k01/k02) before calling `resume_emc()`.
        (7, 60 | 61) => {
            let phase = STATE.with(|s| s.phase);
            match phase {
                0 => {
                    STATE.with(|s| s.phase = 1);
                    if live_clip != 1 || interrupted {
                        record_clip(1);
                        ctx.play_clip_blended(1, 0, blend);
                    }
                }
                1 => {
                    if ended {
                        STATE.with(|s| s.phase = 2);
                    }
                }
                _ => {
                    let tail_busy = ENCOUNTER.with(|e| {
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
            let phase = STATE.with(|s| s.phase);
            match phase {
                0 => {
                    STATE.with(|s| {
                        s.phase = 1;
                        s.k03_fired = false;
                    });
                    record_clip(563);
                    ctx.play_clip_blended(563, 0, blend);
                }
                1 => {
                    if ended {
                        STATE.with(|s| s.phase = 2);
                        record_clip(564);
                        ctx.play_clip_blended(564, 0, 0.0);
                    }
                }
                2 => {
                    if sample >= 1082.0 {
                        let fire = STATE.with(|s| {
                            if s.k03_fired {
                                false
                            } else {
                                s.k03_fired = true;
                                true
                            }
                        });
                        if fire {
                            shared::trigger_stage_break(ctx, 3);
                        }
                    }
                    if ended {
                        ENCOUNTER.with(|e| e.set_stance(0));
                        STATE.with(|s| s.phase = 3);
                        record_clip(575);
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
            let mut dive = STATE.with(|s| s.dive);
            if let Some(clip) = dive.tick(ctx, slot, dt, interrupted) {
                record_clip(clip);
            }
            STATE.with(|s| s.dive = dive);
        }
        (7, 20 | 24) | (10, _) => {
            let mut recovery = STATE.with(|s| s.recovery);
            if let Some(clip) = recovery.tick(ctx, action, stance, dt, interrupted) {
                record_clip(clip);
            }
            STATE.with(|s| s.recovery = recovery);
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
            ctx.tick_motion_sequence_with(
                0,
                SEG_DEATH,
                |_, c| {
                    record_clip(c);
                    blend
                },
                |ctx, _, _, _| {
                    hyperbeam::stop(ctx);
                    meteors::clear(ctx);
                    surfaces::teardown_body();
                    mining::teardown();
                },
                MonsterContext::finish_slain_motion,
            );
        }

        // Fallback for any other EMC slot -> stance idle & resume.
        _ => {
            let clip = idle_clip_for_stance(stance);
            ctx.tick_motion_action(clip, 0);
        }
    }
}
