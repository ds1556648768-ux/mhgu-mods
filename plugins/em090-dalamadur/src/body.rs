//! Dalamadur front body (`em090_00`, MH4U `uEm024`) behavior state machine.
use crate::{
    appearance, effects, heat, hyperbeam, meteors, mining, port,
    shared::{
        self, COMBO_POSES, COMBO_SEQUENCES, ENCOUNTER, SOUND_BODY, STANCE_TRANSITIONS,
        lunge_beam_src_stance,
    },
    surfaces,
};
use mhgu_sdk::{
    combat::collision::scene_frames,
    geometry::Angle,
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
    phase_timer: f32,
    k03_fired: bool,
    combo_step: u8,
    combo_entering: bool,
    beam_fired: bool,
    moving_beam_sample: Option<f32>,
    pose_offset_active: bool,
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
            phase_timer: 0.0,
            k03_fired: false,
            combo_step: 0,
            combo_entering: true,
            beam_fired: false,
            moving_beam_sample: None,
            pose_offset_active: false,
            fx: effects::SpanTracker::new_const(),
        }
    }

    fn reset_action_locals(&mut self, action: ActionId) {
        self.fx = effects::SpanTracker::new_const();
        self.last_action = action;
        self.saw_action = true;
        self.phase = 0;
        self.phase_timer = 0.0;
        self.k03_fired = false;
        self.combo_step = 0;
        self.combo_entering = true;
        self.beam_fired = false;
        self.moving_beam_sample = None;
    }
}

static STATE: Shared<BodyState> = Shared::new(BodyState::new());

pub fn reset_state() {
    STATE.with(|s| *s = BodyState::new());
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

const SEG_TRANSITION: [&[MotionSegment<'static>]; 6] = [
    &[
        MotionSegment { clip: 2, markers: &[], transition: MotionSegment::ON_END },
        MotionSegment { clip: 3, markers: &[], transition: MotionSegment::ON_END },
        MotionSegment { clip: 61, markers: &[], transition: MotionSegment::ON_END },
    ],
    &[
        MotionSegment { clip: 22, markers: &[], transition: MotionSegment::ON_END },
        MotionSegment { clip: 62, markers: &[], transition: MotionSegment::ON_END },
    ],
    &[
        MotionSegment { clip: 42, markers: &[], transition: MotionSegment::ON_END },
        MotionSegment { clip: 63, markers: &[], transition: MotionSegment::ON_END },
    ],
    &[
        MotionSegment { clip: 2, markers: &[], transition: MotionSegment::ON_END },
        MotionSegment { clip: 3, markers: &[], transition: MotionSegment::ON_END },
        MotionSegment { clip: 64, markers: &[], transition: MotionSegment::ON_END },
    ],
    &[
        MotionSegment { clip: 22, markers: &[], transition: MotionSegment::ON_END },
        MotionSegment { clip: 65, markers: &[], transition: MotionSegment::ON_END },
    ],
    &[
        MotionSegment { clip: 42, markers: &[], transition: MotionSegment::ON_END },
        MotionSegment { clip: 66, markers: &[], transition: MotionSegment::ON_END },
    ],
];

const SEG_ACT_87: &[MotionSegment<'static>] = &[
    MotionSegment { clip: 542, markers: &[0], transition: MotionSegment::ON_END },
    MotionSegment { clip: 547, markers: &[], transition: MotionSegment::ON_END },
];

const SEG_DEATH: &[MotionSegment<'static>] = &[MotionSegment {
    clip: 829,
    markers: &[0],
    transition: MotionSegment::ON_END,
}];

fn reset_root_pose(ctx: &mut MonsterContext<'_>) {
    ctx.set_simulation_position([0.0, 0.0, 0.0]);
    ctx.set_yaw(Angle::from_units(0));
}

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
    record_clip(1, 0.0);
    ctx.play_clip(1, 0);
    crate::tail::on_body_spawn(ctx);
}

fn record_clip(clip: u16, sample: f32) {
    STATE.with(|s| s.clip = clip);
    ENCOUNTER.with(|e| {
        e.body_clip = clip;
        e.body_sample = sample;
    });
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
            ENCOUNTER.with(|e| (e.hp_bucket(), e.stage_progress(), e.enraged));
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
        20 | 24 => Some(3),
        21 | 22 | 23 | 25 | 26 => Some(6),
        40 | 44 => Some(7),
        41..=43 | 45..=46 => Some(60),
        86..=88 => Some(8),
        _ => None,
    }
}

fn body_clip_for_attack(slot: u8) -> u16 {
    match slot {
        0 | 2 | 3 | 4 => 513,
        1 => 516,
        20 | 24 => 533,
        21 | 25 => 534,
        22 => 536,
        23 | 26 => 537,
        40 => 553,
        44 => 554,
        41 | 43 | 45 | 46 => 555,
        42 => 557,
        86 => 522,
        87 => 542,
        88 => 559,
        _ => 513,
    }
}

fn body_flinch_clip(stance: u8, slot: u8) -> u16 {
    let base: u16 = match stance {
        0 => 769,
        1 => 789,
        _ => 809,
    };
    base + u16::from(slot % 3)
}

unsafe extern "C" fn on_action_tick(ctx: &mut MonsterContext<'_>, action: ActionId) {
    ctx.suppress_monster_push();
    let dt = scene_frames().clamp(0.0, 4.0);
    let sample = ctx.character().motion_sample();
    let ended = ctx.character().motion_ended();
    let is_local = ctx.locally_owned();
    // GU 76154 resets status +417 even on identical consecutive actions.
    // Only custom phases consume it here. The sequence helpers own their cursor.
    let custom = matches!((action.group, action.slot), (7, 60..=62 | 65..=85));
    let entering = if custom { ctx.take_action_entry() } else { ctx.entering_action() };
    let (action_changed, reset_pose) = STATE.with(|s| {
        let remote_entry = s.remote_entry.take() == Some(action) && !is_local;
        let changed = !s.saw_action || s.last_action != action || entering || remote_entry;
        if changed {
            let had_offset = s.pose_offset_active;
            s.pose_offset_active = false;
            s.reset_action_locals(action);
            (true, had_offset)
        } else {
            (false, false)
        }
    });
    if action_changed {
        hyperbeam::stop(ctx);
        if reset_pose {
            reset_root_pose(ctx);
        }
        ENCOUNTER.with(|e| {
            e.body_action = action;
            e.body_action_timer = 0.0;
            e.min_hp_ratio = if e.stage_progress() < 3 { 0.17 } else { 0.0 };
            // Replicas use the controller's sync sequence and ready flag.
            if !is_local {
                return;
            }
            if action.group == 1 && (50..=92).contains(&action.slot) {
                e.sync_seq = e.sync_seq.wrapping_add(1) & 0x1F;
                e.body_sync_ready = true;
                e.body_sync_timeout = 1800.0;
                e.body_sync_target = shared::Encounter::body_sync_target_for(action.slot);
                e.tail_sync_ack = false;
                e.body_net_dirty = true;
            } else if e.body_sync_ready || e.body_sync_target.is_some() {
                e.body_sync_ready = false;
                e.body_sync_target = None;
                e.tail_sync_ack = false;
                e.body_net_dirty = true;
            }
        });
        schedule_meteors_for_action(ctx, action);
    }

    let stance = ENCOUNTER.with(|e| {
        e.tick_timers(dt, is_local);
        e.body_sample = sample;
        if let Some(tp) = ctx.primary_target_position() {
            e.target_pos = tp;
            e.has_target = true;
        }
        e.stance
    });

    shared::sync_actor_parts_and_hp(ctx, true);
    appearance::sync_body(ctx);
    shared::flush_body_network(ctx, dt);

    let live_clip = ctx.character().packed_motion();
    let cur_clip = if live_clip != 0 {
        record_clip(live_clip, sample);
        live_clip
    } else {
        STATE.with(|s| s.clip)
    };
    if is_local && cur_clip == 576 {
        update_beam_pose(ctx, sample, dt);
    }
    surfaces::update_body(ctx, cur_clip);
    mining::update(ctx, cur_clip);
    heat::update(ctx, cur_clip, sample, dt);
    hyperbeam::update(ctx, cur_clip, sample, dt);
    meteors::update(ctx, dt);
    STATE.with(|s| s.fx.update(ctx, cur_clip, sample));

    // Synchronized dual death trigger once lethal gate is met and shared HP hits 0.
    let should_die = ENCOUNTER.with(|e| e.death_triggered);
    if should_die && action.group != 11 {
        let _ = ctx.request_action(ActionId::new(11, 0), TransitionMode::Interrupt);
        return;
    }

    match (action.group, action.slot) {
        // Idle & stance behavior clips (`0:0..1`, `1:0..11`).
        (0, 0..=1) | (1, 0..=2) => {
            let clip = idle_clip_for_stance(stance);
            let segs = [MotionSegment { clip, markers: &[], transition: MotionSegment::ON_END }];
            ctx.tick_motion_sequence(0, &segs, |_, c, _, _| record_clip(c, 0.0));
        }
        (1, 3..=11) => {
            let clip = behavior_clip_for_stance(stance);
            let segs = [MotionSegment { clip, markers: &[], transition: MotionSegment::ON_END }];
            ctx.tick_motion_sequence(0, &segs, |_, c, _, _| record_clip(c, 0.0));
        }

        // Dual-entity sync handshake (`1:50..92`, MH4U `0x76E374`).
        (1, 50..=92) => {
            let clip = idle_clip_for_stance(stance);
            let segs = [MotionSegment { clip, markers: &[], transition: MotionSegment::ON_END }];
            ctx.tick_motion_sequence_with(0, &segs, |_, _| 4.0, |_, _, _, _| {}, |_| {});
            if !is_local {
                return;
            }
            let (proceed, target) = ENCOUNTER.with(|e| {
                let acked = e.tail_sync_ack && e.tail_ack_seq == (e.sync_seq & 0x1F);
                let ready = acked || e.tail_actor == 0 || e.body_sync_timeout <= 0.0;
                (ready, e.body_sync_target)
            });
            if proceed {
                if let Some(next) = target {
                    if ctx.request_action(next, TransitionMode::Normal)
                        && ctx.current_action() == next
                    {
                        ENCOUNTER.with(|e| {
                            e.body_sync_ready = false;
                            e.body_sync_target = None;
                            e.tail_sync_ack = false;
                            e.body_net_dirty = true;
                        });
                    }
                } else {
                    ENCOUNTER.with(|e| {
                        e.body_sync_ready = false;
                        e.body_net_dirty = true;
                    });
                    ctx.resume_emc();
                }
            }
        }

        // Directed stance transitions (`2:0..5`, MH4U `0x76C7B4`).
        (2, slot) if (slot as usize) < STANCE_TRANSITIONS.len() => {
            let tr = STANCE_TRANSITIONS[slot as usize];
            ctx.tick_motion_sequence_with(
                0,
                SEG_TRANSITION[slot as usize],
                |_, c| {
                    record_clip(c, 0.0);
                    4.0
                },
                |_, _, _, _| {},
                |ctx| {
                    ENCOUNTER.with(|e| e.set_stance(tr.to));
                    ctx.resume_emc();
                },
            );
        }

        // Wait-for-tail stage breaks (`7:60` = k01, `7:61` = k02, MH4U `0x7703D4`/`0x7704F0`).
        // Exact MH4U sequence: stance 0, play idle clip `1`, wait for clip end, then wait until
        // tail exits `7:60`/`7:61` (after breaking k01/k02) before calling `resume_emc()`.
        (7, 60 | 61) => {
            let phase = STATE.with(|s| s.phase);
            match phase {
                0 => {
                    ENCOUNTER.with(|e| e.set_stance(0));
                    STATE.with(|s| s.phase = 1);
                    record_clip(1, 0.0);
                    ctx.play_clip(1, 0);
                }
                1 => {
                    if ended {
                        STATE.with(|s| s.phase = 2);
                    }
                }
                _ => {
                    let tail_busy = ENCOUNTER
                        .with(|e| e.tail_actor != 0 && e.tail_action == ActionId::new(7, action.slot));
                    if !tail_busy {
                        ctx.resume_emc();
                    } else if ended {
                        record_clip(1, 0.0);
                        ctx.play_clip(1, 0);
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
                    ENCOUNTER.with(|e| e.set_stance(2));
                    STATE.with(|s| {
                        s.phase = 1;
                        s.k03_fired = false;
                    });
                    record_clip(563, 0.0);
                    ctx.play_clip(563, 0);
                }
                1 => {
                    if ended {
                        STATE.with(|s| s.phase = 2);
                        record_clip(564, 0.0);
                        ctx.play_clip(564, 0);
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
                        if fire && ctx.locally_owned() {
                            let _ = shared::trigger_stage_break(ctx.character().area(), 3);
                        }
                    }
                    if ended {
                        ENCOUNTER.with(|e| e.set_stance(0));
                        STATE.with(|s| s.phase = 3);
                        record_clip(575, 0.0);
                        ctx.play_clip(575, 0);
                    }
                }
                _ => {
                    if ended {
                        ctx.resume_emc();
                    }
                }
            }
        }

        // Three-direction lunges (exact MH4U `0x771E60` & `0x770954`):
        // `65..=67` (from stance 2, `563`, 540f), `70..=72` (from stance 0, keep motion, 420f),
        // `75..=77` (from stance 1, `579`, 480f) -> pose + `573` -> 420f -> `574` -> reset + `575`.
        (7, 65..=67 | 70..=72 | 75..=77) => {
            let src_stance = lunge_beam_src_stance(action.slot);
            let dir_idx = match action.slot {
                65..=67 => (action.slot - 65) as usize,
                70..=72 => (action.slot - 70) as usize,
                _ => (action.slot - 75) as usize,
            };
            let phase = STATE.with(|s| s.phase);
            match phase {
                0 => {
                    ENCOUNTER.with(|e| e.set_stance(src_stance));
                    let wait = match src_stance {
                        0 => 420.0,
                        1 => {
                            record_clip(579, 0.0);
                            ctx.play_clip(579, 0);
                            480.0
                        }
                        _ => {
                            record_clip(563, 0.0);
                            ctx.play_clip(563, 0);
                            540.0
                        }
                    };
                    STATE.with(|s| {
                        s.phase = 1;
                        s.phase_timer = wait;
                    });
                }
                1 => {
                    let done = STATE.with(|s| {
                        s.phase_timer -= dt;
                        if s.phase_timer <= 0.0 {
                            s.phase_timer = 0.0;
                            s.phase = 2;
                            true
                        } else {
                            false
                        }
                    });
                    if done && ended {
                        // Also allow same-tick handoff when prelude has already finished.
                        let pose = COMBO_POSES[dir_idx];
                        ctx.set_simulation_position(pose.position);
                        ctx.set_yaw(Angle::from_units(pose.yaw));
                        STATE.with(|s| {
                            s.pose_offset_active = true;
                            s.phase = 3;
                        });
                        record_clip(573, 0.0);
                        ctx.play_clip(573, 0);
                        ctx.open_attack(6);
                    }
                }
                2 => {
                    if ended {
                        let pose = COMBO_POSES[dir_idx];
                        ctx.set_simulation_position(pose.position);
                        ctx.set_yaw(Angle::from_units(pose.yaw));
                        STATE.with(|s| {
                            s.pose_offset_active = true;
                            s.phase = 3;
                        });
                        record_clip(573, 0.0);
                        ctx.play_clip(573, 0);
                        ctx.open_attack(6);
                    }
                }
                3 => {
                    if ended {
                        STATE.with(|s| {
                            s.phase = 4;
                            s.phase_timer = 420.0;
                        });
                    }
                }
                4 => {
                    let done = STATE.with(|s| {
                        s.phase_timer -= dt;
                        if s.phase_timer <= 0.0 {
                            s.phase_timer = 0.0;
                            s.phase = 5;
                            true
                        } else {
                            false
                        }
                    });
                    if done {
                        record_clip(574, 0.0);
                        ctx.play_clip(574, 0);
                    }
                }
                5 => {
                    if ended {
                        reset_root_pose(ctx);
                        STATE.with(|s| {
                            s.pose_offset_active = false;
                            s.phase = 6;
                        });
                        ENCOUNTER.with(|e| e.set_stance(0));
                        record_clip(575, 0.0);
                        ctx.play_clip(575, 0);
                    }
                }
                _ => {
                    if ended {
                        ctx.resume_emc();
                    }
                }
            }
        }

        // Sweeping hyperbeam (exact MH4U `0x771E60` & `0x770EC0`):
        // `68..=69` (from stance 2, `563`, 660f), `73..=74` (from stance 0, keep motion, 540f),
        // `78..=79` (from stance 1, `579`, 600f) -> pose + `576` -> 480f -> `577` -> reset + `575`.
        (7, 68..=69 | 73..=74 | 78..=79) => {
            let src_stance = lunge_beam_src_stance(action.slot);
            let dir_idx = match action.slot {
                68..=69 => (action.slot - 68) as usize,
                73..=74 => (action.slot - 73) as usize,
                _ => (action.slot - 78) as usize,
            };
            let phase = STATE.with(|s| s.phase);
            match phase {
                0 => {
                    ENCOUNTER.with(|e| e.set_stance(src_stance));
                    let wait = match src_stance {
                        0 => 540.0,
                        1 => {
                            record_clip(579, 0.0);
                            ctx.play_clip(579, 0);
                            600.0
                        }
                        _ => {
                            record_clip(563, 0.0);
                            ctx.play_clip(563, 0);
                            660.0
                        }
                    };
                    STATE.with(|s| {
                        s.phase = 1;
                        s.phase_timer = wait;
                    });
                }
                1 => {
                    let done = STATE.with(|s| {
                        s.phase_timer -= dt;
                        if s.phase_timer <= 0.0 {
                            s.phase_timer = 0.0;
                            s.phase = 2;
                            true
                        } else {
                            false
                        }
                    });
                    if done && ended {
                        STATE.with(|s| s.phase = 3);
                        start_segment(ctx, 3 + dir_idx);
                    }
                }
                2 => {
                    if ended {
                        STATE.with(|s| s.phase = 3);
                        start_segment(ctx, 3 + dir_idx);
                    }
                }
                3 => {
                    if sample >= 248.0 {
                        let do_fire = STATE.with(|s| {
                            if s.beam_fired {
                                false
                            } else {
                                s.beam_fired = true;
                                true
                            }
                        });
                        if do_fire {
                            hyperbeam::fire(ctx);
                        }
                    }
                    if ended {
                        hyperbeam::stop(ctx);
                        STATE.with(|s| {
                            s.moving_beam_sample = None;
                            s.phase = 4;
                            s.phase_timer = 480.0;
                        });
                    }
                }
                4 => {
                    let done = STATE.with(|s| {
                        s.phase_timer -= dt;
                        if s.phase_timer <= 0.0 {
                            s.phase_timer = 0.0;
                            s.phase = 5;
                            true
                        } else {
                            false
                        }
                    });
                    if done {
                        record_clip(577, 0.0);
                        ctx.play_clip(577, 0);
                    }
                }
                5 => {
                    if ended {
                        reset_root_pose(ctx);
                        STATE.with(|s| {
                            s.pose_offset_active = false;
                            s.phase = 6;
                        });
                        ENCOUNTER.with(|e| e.set_stance(0));
                        record_clip(575, 0.0);
                        ctx.play_clip(575, 0);
                    }
                }
                _ => {
                    if ended {
                        ctx.resume_emc();
                    }
                }
            }
        }

        // Multi-segment lunge + hyperbeam combos (`7:80..85`, MH4U `0x7713EC` & `0x7759E8`).
        (7, 80..=85) => {
            let seq = COMBO_SEQUENCES[(action.slot - 80) as usize];
            let (entering, cur_step) = STATE.with(|s| (s.combo_entering, s.combo_step as usize));
            if entering {
                STATE.with(|s| {
                    s.combo_entering = false;
                    s.combo_step = 0;
                });
                start_segment(ctx, usize::from(seq[0]));
            } else if cur_step < seq.len() {
                let pose = COMBO_POSES[seq[cur_step] as usize];
                if pose.is_beam && sample >= 248.0 {
                    let do_fire = STATE.with(|s| {
                        if s.beam_fired {
                            false
                        } else {
                            s.beam_fired = true;
                            true
                        }
                    });
                    if do_fire {
                        hyperbeam::fire(ctx);
                    }
                }
                if ended {
                    hyperbeam::stop(ctx);
                    let next = cur_step + 1;
                    STATE.with(|s| {
                        s.combo_step = next as u8;
                        s.moving_beam_sample = None;
                    });
                    if next < seq.len() {
                        start_segment(ctx, usize::from(seq[next]));
                    } else {
                        reset_root_pose(ctx);
                        STATE.with(|s| s.pose_offset_active = false);
                        record_clip(575, 0.0);
                        ctx.play_clip(575, 0);
                    }
                }
            } else if ended {
                ENCOUNTER.with(|e| e.set_stance(0));
                ctx.resume_emc();
            }
        }

        // Stance-1 multi-clip roar/attack (`7:87`: `542 -> 547`).
        (7, 87) => {
            ctx.tick_motion_sequence_with(
                0,
                SEG_ACT_87,
                |_, c| {
                    record_clip(c, 0.0);
                    4.0
                },
                |ctx, clip, _, _| {
                    if clip == 542 {
                        ctx.open_attack(8);
                    }
                },
                MonsterContext::resume_emc,
            );
        }

        // Standard stance attacks & roars (`7:0..4`, `7:20..26`, `7:40..46`, `7:86`, `7:88`).
        (7, slot) => {
            let clip = body_clip_for_attack(slot);
            let row = body_attack_row(slot);
            let segs = [MotionSegment {
                clip,
                markers: &[0],
                transition: MotionSegment::ON_END,
            }];
            ctx.tick_motion_sequence_with(
                0,
                &segs,
                |_, c| {
                    record_clip(c, 0.0);
                    4.0
                },
                |ctx, _, _, _| {
                    if let Some(r) = row {
                        ctx.open_attack(r);
                    }
                },
                MonsterContext::resume_emc,
            );
        }

        // Flinch / part-break / knockdown (`10:*`).
        (10, slot) => {
            let clip = body_flinch_clip(stance, slot);
            let segs = [MotionSegment { clip, markers: &[], transition: MotionSegment::ON_END }];
            ctx.tick_motion_sequence_with(
                0,
                &segs,
                |_, c| {
                    record_clip(c, 0.0);
                    4.0
                },
                |_, _, _, _| {},
                MonsterContext::resume_emc,
            );
        }

        // Death (`11:*`, LMT `829`, 749 frames -> body 4× carve point via `finish_slain_motion`).
        (11, _) => {
            ctx.tick_motion_sequence_with(
                0,
                SEG_DEATH,
                |_, c| {
                    record_clip(c, 0.0);
                    4.0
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
            let segs = [MotionSegment { clip, markers: &[], transition: MotionSegment::ON_END }];
            ctx.tick_motion_sequence(0, &segs, |_, c, _, _| record_clip(c, 0.0));
        }
    }
}

// MH4U 770EC0 phase 3 and 775CBC pose 4 share the same LMT 576 windows.
// 9175A8 truncates each angular increment. 955478 integrates velocity on
// samples in [448, 506] before 941DBC snaps Y on crossing 506.
fn update_beam_pose(ctx: &mut MonsterContext<'_>, sample: f32, dt: f32) {
    if !sample.is_finite() || dt <= 0.0 {
        return;
    }
    let previous = STATE.with(|s| {
        let previous = s.moving_beam_sample.as_mut()?;
        (sample > *previous).then(|| core::mem::replace(previous, sample))
    });
    let Some(previous) = previous else { return };

    let pose = COMBO_POSES[4];
    let turn = (sample - 280.0).clamp(0.0, 100.0);
    let yaw_per_frame = (-3004.0_f32 / 100.0) as i32;
    let yaw = i32::from(pose.yaw) + (yaw_per_frame as f32 * turn) as i32;
    ctx.set_yaw(Angle::from_units(yaw as u16));
    if sample >= 448.0 {
        const TARGET: f32 = -16969.0;
        let mut pos = ctx.simulation_position();
        if sample >= 506.0 {
            pos[1] = TARGET;
        } else {
            let velocity = (TARGET - pose.position[1]) * (1.0 / 58.0);
            let frames = (sample - previous).min(sample - 448.0 + dt);
            pos[1] += velocity * frames;
        }
        ctx.set_simulation_position(pos);
    }
}

fn start_segment(ctx: &mut MonsterContext<'_>, sub_idx: usize) {
    let pose = COMBO_POSES[sub_idx];
    ctx.set_simulation_position(pose.position);
    ctx.set_yaw(Angle::from_units(pose.yaw));
    STATE.with(|s| {
        s.pose_offset_active = true;
        s.moving_beam_sample = (sub_idx == 4).then_some(0.0);
        s.beam_fired = false;
    });
    if pose.is_beam {
        record_clip(576, 0.0);
        ctx.play_clip(576, 0);
    } else {
        record_clip(573, 0.0);
        ctx.play_clip(573, 0);
        ctx.open_attack(6);
    }
}
