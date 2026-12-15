//! Dalamadur rear/tail (`em091_00`, MH4U `uEm083`) behavior state machine.
use crate::{
    appearance, effects,
    shared::{self, ENCOUNTER, SOUND_TAIL, STANCE_TRANSITIONS, lunge_beam_src_stance},
    surfaces,
};
use mhgu_sdk::{
    combat::collision::scene_frames,
    monster::{
        ActionId, TransitionMode,
        behavior::BehaviorHooks,
        context::{MonsterContext, MotionSegment},
    },
    sync::Shared,
};

const TAIL_SEVER_LOGICAL_BONE: u8 = 157;

struct TailState {
    clip: u16,
    last_action: ActionId,
    saw_action: bool,
    remote_entry: Option<ActionId>,
    phase: u8,
    phase_timer: f32,
    fx: effects::SpanTracker,
}

impl TailState {
    const fn new() -> Self {
        Self {
            clip: 0,
            last_action: ActionId::new(0, 0),
            saw_action: false,
            remote_entry: None,
            phase: 0,
            phase_timer: 0.0,
            fx: effects::SpanTracker::new_const(),
        }
    }

    fn reset_action_locals(&mut self, action: ActionId) {
        self.fx = effects::SpanTracker::new_const();
        self.last_action = action;
        self.saw_action = true;
        self.phase = 0;
        self.phase_timer = 0.0;
    }
}

static STATE: Shared<TailState> = Shared::new(TailState::new());

pub fn reset_state() {
    STATE.with(|s| *s = TailState::new());
}

/// Called from `MonsterReplication::unpack` on remote peers right before GU enters a new action.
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
        MotionSegment { clip: 102, markers: &[], transition: MotionSegment::ON_END },
        MotionSegment { clip: 103, markers: &[], transition: MotionSegment::ON_END },
        MotionSegment { clip: 161, markers: &[], transition: MotionSegment::ON_END },
    ],
    &[
        MotionSegment { clip: 122, markers: &[], transition: MotionSegment::ON_END },
        MotionSegment { clip: 162, markers: &[], transition: MotionSegment::ON_END },
    ],
    &[
        MotionSegment { clip: 142, markers: &[], transition: MotionSegment::ON_END },
        MotionSegment { clip: 163, markers: &[], transition: MotionSegment::ON_END },
    ],
    &[
        MotionSegment { clip: 102, markers: &[], transition: MotionSegment::ON_END },
        MotionSegment { clip: 103, markers: &[], transition: MotionSegment::ON_END },
        MotionSegment { clip: 164, markers: &[], transition: MotionSegment::ON_END },
    ],
    &[
        MotionSegment { clip: 122, markers: &[], transition: MotionSegment::ON_END },
        MotionSegment { clip: 165, markers: &[], transition: MotionSegment::ON_END },
    ],
    &[
        MotionSegment { clip: 142, markers: &[], transition: MotionSegment::ON_END },
        MotionSegment { clip: 166, markers: &[], transition: MotionSegment::ON_END },
    ],
];

const SEG_K01: &[MotionSegment<'static>] = &[MotionSegment {
    clip: 623,
    markers: &[1238],
    transition: MotionSegment::ON_END,
}];

const SEG_K02: &[MotionSegment<'static>] = &[MotionSegment {
    clip: 624,
    markers: &[810],
    transition: MotionSegment::ON_END,
}];

const SEG_K03: &[MotionSegment<'static>] = &[
    MotionSegment { clip: 663, markers: &[], transition: MotionSegment::ON_END },
    MotionSegment { clip: 664, markers: &[], transition: MotionSegment::ON_END },
    MotionSegment { clip: 675, markers: &[], transition: MotionSegment::ON_END },
];

const SEG_COMBO: &[MotionSegment<'static>] = &[
    MotionSegment { clip: 674, markers: &[], transition: MotionSegment::ON_END },
    MotionSegment { clip: 679, markers: &[], transition: MotionSegment::ON_END },
    MotionSegment { clip: 675, markers: &[], transition: MotionSegment::ON_END },
];

const SEG_TAIL_SWEEP_1: &[MotionSegment<'static>] = &[
    MotionSegment { clip: 614, markers: &[0], transition: MotionSegment::ON_END },
    MotionSegment { clip: 615, markers: &[], transition: MotionSegment::ON_END },
];

const SEG_TAIL_SWEEP_2: &[MotionSegment<'static>] = &[
    MotionSegment { clip: 614, markers: &[0], transition: MotionSegment::ON_END },
    MotionSegment { clip: 617, markers: &[], transition: MotionSegment::ON_END },
];

const SEG_DEATH: &[MotionSegment<'static>] = &[MotionSegment {
    clip: 929,
    markers: &[0],
    transition: MotionSegment::ON_END,
}];

pub extern "C" fn on_create(ctx: &mut MonsterContext<'_>) {
    let (hp, max_hp) = ctx.health();
    ENCOUNTER.with(|e| {
        e.on_tail_created(ctx.actor_address(), ctx.character().area());
        e.try_init_hp(hp, max_hp);
    });
    reset_state();
    surfaces::teardown_tail();
    appearance::init_draw_groups(ctx, false);
    unsafe { SOUND_TAIL.preload() };
    surfaces::preload_tail();
}

unsafe extern "C" fn on_spawn(ctx: &mut MonsterContext<'_>) {
    let (hp, max_hp) = ctx.health();
    ENCOUNTER.with(|e| {
        if e.tail_actor != ctx.actor_address() {
            e.on_tail_created(ctx.actor_address(), ctx.character().area());
        }
        e.try_init_hp(hp, max_hp);
    });
    // Re-apply full draw-group mask after GU's post-create model reset (decompiled.c:210516).
    appearance::init_draw_groups(ctx, false);
    record_clip(101, 0.0);
    ctx.play_clip(101, 0);
}

fn record_clip(clip: u16, sample: f32) {
    STATE.with(|s| s.clip = clip);
    ENCOUNTER.with(|e| {
        e.tail_clip = clip;
        e.tail_sample = sample;
    });
}

fn idle_clip_for_stance(stance: u8) -> u16 {
    match stance {
        0 => 101,
        1 => 121,
        _ => 141,
    }
}

fn behavior_clip_for_stance(stance: u8) -> u16 {
    match stance {
        0 => 102,
        1 => 122,
        _ => 142,
    }
}

fn tail_flinch_clip(stance: u8, slot: u8) -> u16 {
    let base: u16 = match stance {
        0 => 869,
        1 => 889,
        _ => 909,
    };
    base + u16::from(slot % 3)
}

fn try_sever_tail(ctx: &mut MonsterContext<'_>) {
    if ctx.tail_detached() || ENCOUNTER.with(|e| e.tail_severed) {
        return;
    }
    // GU `0x53AAD8` and `0xC2330` both remap logical bone IDs via `actor+1176`.
    let landing = ctx
        .character()
        .joint_position(u16::from(TAIL_SEVER_LOGICAL_BONE))
        .unwrap_or_else(|| ctx.character().position());
    if ctx.detach_tail(TAIL_SEVER_LOGICAL_BONE, landing) {
        ENCOUNTER.with(|e| {
            e.tail_severed = true;
            e.tail_net_dirty = true;
            e.body_net_dirty = true;
        });
    }
}

// MH4U 89FE4C -> 9554C8, mode 4. Only the rear subtree plays locally.
// The destroy observer releases the native link before the parent is freed.
fn follow_body(rear: &mut MonsterContext<'_>, body: &MonsterContext<'_>) {
    if body.kind() != crate::port::SPECIES_BODY || rear.kind() != crate::port::SPECIES_TAIL {
        return;
    }
    if body.character().area() == rear.character().area() {
        unsafe { rear.follow_joint(body, crate::port::TAIL_PARENT_JOINT) };
    } else {
        rear.release_joint_parent(body.actor_address());
    }
}

/// The rear may have already completed its first tick before the body spawns.
pub fn on_body_spawn(body: &MonsterContext<'_>) {
    if STATE.with(|s| s.saw_action) {
        let actor = ENCOUNTER.with(|e| e.tail_actor);
        if actor != 0 && let Some(mut rear) = unsafe { MonsterContext::from_raw(actor) } {
            follow_body(&mut rear, body);
        }
    }
}

unsafe extern "C" fn on_action_tick(ctx: &mut MonsterContext<'_>, action: ActionId) {
    ctx.suppress_monster_push();
    let dt = scene_frames().clamp(0.0, 4.0);
    let sample = ctx.character().motion_sample();
    let ended = ctx.character().motion_ended();
    // GU 76154 resets status +417 even on identical consecutive actions.
    // Only custom phases consume it here. The sequence helpers own their cursor.
    let custom = matches!((action.group, action.slot), (7, 65..=79));
    let entering = if custom { ctx.take_action_entry() } else { ctx.entering_action() };
    STATE.with(|s| {
        let remote_entry = s.remote_entry.take() == Some(action) && !ctx.locally_owned();
        let changed = !s.saw_action || s.last_action != action || entering || remote_entry;
        if changed {
            s.reset_action_locals(action);
        }
    });

    let stance = ENCOUNTER.with(|e| {
        if e.tail_action != action {
            e.tail_action = action;
            e.tail_net_dirty = true;
        }
        e.tail_sample = sample;
        e.stance
    });

    let parent = ENCOUNTER.with(|e| e.body_actor);
    if parent != 0 && parent != ctx.actor_address()
        && let Some(body) = unsafe { MonsterContext::from_raw(parent) }
    {
        follow_body(ctx, &body);
    }

    shared::sync_actor_parts_and_hp(ctx, false);

    // Trigger severed tail prop (`em091_00_tail`, logical bone 157) when cut threshold is met.
    let part7_cut = (action == ActionId::new(10, 114) && ctx.break_reaction_part() == 7)
        || ctx.part_break_stage(7).is_some_and(|stage| stage >= 1);
    if part7_cut {
        try_sever_tail(ctx);
    }

    appearance::sync_tail(ctx);
    shared::flush_tail_network(ctx, dt);

    let live_clip = ctx.character().packed_motion();
    let cur_clip = if live_clip != 0 {
        record_clip(live_clip, sample);
        live_clip
    } else {
        STATE.with(|s| s.clip)
    };
    surfaces::update_tail(ctx, cur_clip);
    STATE.with(|s| s.fx.update(ctx, cur_clip, sample));

    // Synchronized dual death trigger once body & tail lethal gate is met.
    let should_die = ENCOUNTER.with(|e| e.death_triggered);
    if should_die && action.group != 11 {
        let _ = ctx.request_action(ActionId::new(11, 0), TransitionMode::Interrupt);
        return;
    }

    match (action.group, action.slot) {
        // Idle (`0:0..1`, `1:0..2`, `1:6..8`) and behavior (`1:3..5`).
        (0, 0..=1) | (1, 0..=2) | (1, 6..=8) => {
            let clip = idle_clip_for_stance(stance);
            let segs = [MotionSegment { clip, markers: &[], transition: MotionSegment::ON_END }];
            ctx.tick_motion_sequence(0, &segs, |_, c, _, _| record_clip(c, 0.0));
        }
        (1, 3..=5) => {
            let clip = behavior_clip_for_stance(stance);
            let segs = [MotionSegment { clip, markers: &[], transition: MotionSegment::ON_END }];
            ctx.tick_motion_sequence(0, &segs, |_, c, _, _| record_clip(c, 0.0));
        }

        // Sync wait (`1:50..52`, MH4U `0x8A030C` + `0xFF5CD8` sync table).
        // Only ACK after `request_action` actually succeeds.
        (1, 50..=52) => {
            let clip = idle_clip_for_stance(stance);
            let segs = [MotionSegment { clip, markers: &[], transition: MotionSegment::ON_END }];
            ctx.tick_motion_sequence_with(0, &segs, |_, _| 4.0, |_, _, _, _| {}, |_| {});
            let mirror = ENCOUNTER.with(|e| {
                let seq = e.sync_seq & 0x1F;
                if e.body_sync_ready && !(e.tail_sync_ack && e.tail_ack_seq == seq) {
                    e.body_sync_target
                        .and_then(shared::Encounter::tail_mirror_for)
                        .map(|next| (next, seq))
                } else {
                    None
                }
            });
            if let Some((next, seq)) = mirror {
                if ctx.request_action(next, TransitionMode::Normal) && ctx.current_action() == next
                {
                    ENCOUNTER.with(|e| {
                        e.tail_action = next;
                        e.tail_sync_ack = true;
                        e.tail_ack_seq = seq;
                        e.tail_net_dirty = true;
                    });
                }
            } else if ended {
                ctx.resume_emc();
            }
        }

        // Directed stance transitions (`2:0..5`, MH4U `0x89FB34`).
        (2, slot) if (slot as usize) < STANCE_TRANSITIONS.len() => {
            ctx.tick_motion_sequence_with(
                0,
                SEG_TRANSITION[slot as usize],
                |_, c| {
                    record_clip(c, 0.0);
                    4.0
                },
                |_, _, _, _| {},
                MonsterContext::resume_emc,
            );
        }

        // Stage destruction 1 (`7:60`, LMT `623`, breaks `k01` @ frame `1238` -> Phase 2 BGM!).
        (7, 60) => {
            ctx.tick_motion_sequence_with(
                0,
                SEG_K01,
                |_, c| {
                    record_clip(c, 0.0);
                    4.0
                },
                |ctx, _, stamp, _| {
                    if stamp == 1238 && ctx.locally_owned() {
                        let _ = shared::trigger_stage_break(ctx.character().area(), 1);
                    }
                },
                |ctx| {
                    ENCOUNTER.with(|e| {
                        e.tail_action = ActionId::new(0, 0);
                        e.tail_net_dirty = true;
                    });
                    ctx.resume_emc();
                },
            );
        }

        // Stage destruction 2 (`7:61`, LMT `624`, breaks `k02` @ frame `810`).
        (7, 61) => {
            ctx.tick_motion_sequence_with(
                0,
                SEG_K02,
                |_, c| {
                    record_clip(c, 0.0);
                    4.0
                },
                |ctx, _, stamp, _| {
                    if stamp == 810 && ctx.locally_owned() {
                        let _ = shared::trigger_stage_break(ctx.character().area(), 2);
                    }
                },
                |ctx| {
                    ENCOUNTER.with(|e| {
                        e.tail_action = ActionId::new(0, 0);
                        e.tail_net_dirty = true;
                    });
                    ctx.resume_emc();
                },
            );
        }

        // Stage destruction 3 accompaniment (`7:62`, `663 -> 664 -> 675`).
        (7, 62) => {
            ctx.tick_motion_sequence_with(
                0,
                SEG_K03,
                |_, c| {
                    record_clip(c, 0.0);
                    4.0
                },
                |_, _, _, _| {},
                MonsterContext::resume_emc,
            );
        }

        // Synced lunges (exact MH4U `0x8A1604` & `0x8A0C3C`):
        // `65..=67` (stance 2, `663`, 540f), `70..=72` (stance 0, keep motion, 420f),
        // `75..=77` (stance 1, `679`, 480f) -> `673` -> 420f -> `674` -> `675`.
        (7, 65..=67 | 70..=72 | 75..=77) => {
            let src_stance = lunge_beam_src_stance(action.slot);
            let phase = STATE.with(|s| s.phase);
            match phase {
                0 => {
                    let wait = match src_stance {
                        0 => 420.0,
                        1 => {
                            record_clip(679, 0.0);
                            ctx.play_clip(679, 0);
                            480.0
                        }
                        _ => {
                            record_clip(663, 0.0);
                            ctx.play_clip(663, 0);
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
                        STATE.with(|s| s.phase = 3);
                        record_clip(673, 0.0);
                        ctx.play_clip(673, 0);
                    }
                }
                2 => {
                    if ended {
                        STATE.with(|s| s.phase = 3);
                        record_clip(673, 0.0);
                        ctx.play_clip(673, 0);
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
                        record_clip(674, 0.0);
                        ctx.play_clip(674, 0);
                    }
                }
                5 => {
                    if ended {
                        STATE.with(|s| s.phase = 6);
                        record_clip(675, 0.0);
                        ctx.play_clip(675, 0);
                    }
                }
                _ => {
                    if ended {
                        ctx.resume_emc();
                    }
                }
            }
        }

        // Synced single hyperbeams (exact MH4U `0x8A1604` & `0x8A0ED0`):
        // `68..=69` (stance 2, `663`, 660f), `73..=74` (stance 0, keep motion, 540f),
        // `78..=79` (stance 1, `679`, 600f) -> `676` -> 480f -> `677` -> `675`.
        (7, 68..=69 | 73..=74 | 78..=79) => {
            let src_stance = lunge_beam_src_stance(action.slot);
            let phase = STATE.with(|s| s.phase);
            match phase {
                0 => {
                    let wait = match src_stance {
                        0 => 540.0,
                        1 => {
                            record_clip(679, 0.0);
                            ctx.play_clip(679, 0);
                            600.0
                        }
                        _ => {
                            record_clip(663, 0.0);
                            ctx.play_clip(663, 0);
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
                        record_clip(676, 0.0);
                        ctx.play_clip(676, 0);
                    }
                }
                2 => {
                    if ended {
                        STATE.with(|s| s.phase = 3);
                        record_clip(676, 0.0);
                        ctx.play_clip(676, 0);
                    }
                }
                3 => {
                    if ended {
                        STATE.with(|s| {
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
                        record_clip(677, 0.0);
                        ctx.play_clip(677, 0);
                    }
                }
                5 => {
                    if ended {
                        STATE.with(|s| s.phase = 6);
                        record_clip(675, 0.0);
                        ctx.play_clip(675, 0);
                    }
                }
                _ => {
                    if ended {
                        ctx.resume_emc();
                    }
                }
            }
        }

        (7, 80..=85) => {
            ctx.tick_motion_sequence_with(
                0,
                SEG_COMBO,
                |_, c| {
                    record_clip(c, 0.0);
                    4.0
                },
                |_, _, _, _| {},
                MonsterContext::resume_emc,
            );
        }

        // Tail melee sweeps & slams (`7:0..3`, `7:20`, `7:21`, `7:40`).
        (7, 1) => {
            ctx.tick_motion_sequence_with(
                0,
                SEG_TAIL_SWEEP_1,
                |_, c| {
                    record_clip(c, 0.0);
                    4.0
                },
                |ctx, _, _, _| ctx.open_attack(2),
                MonsterContext::resume_emc,
            );
        }
        (7, 2) => {
            ctx.tick_motion_sequence_with(
                0,
                SEG_TAIL_SWEEP_2,
                |_, c| {
                    record_clip(c, 0.0);
                    4.0
                },
                |ctx, _, _, _| ctx.open_attack(2),
                MonsterContext::resume_emc,
            );
        }
        (7, slot) => {
            let (clip, row) = match slot {
                0 => (613, 1),
                3 => (616, 3),
                20 => (633, 4),
                21 => (634, 4),
                40 => (653, 4),
                _ => (613, 1),
            };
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
                |ctx, _, _, _| ctx.open_attack(row),
                MonsterContext::resume_emc,
            );
        }

        // Flinch / break (`10:*`).
        (10, slot) => {
            let clip = tail_flinch_clip(stance, slot);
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

        // Death (`11:*`, LMT `929`, 749 frames -> rear 4× body carve via `finish_slain_motion`).
        (11, _) => {
            ctx.tick_motion_sequence_with(
                0,
                SEG_DEATH,
                |_, c| {
                    record_clip(c, 0.0);
                    4.0
                },
                |_, _, _, _| surfaces::teardown_tail(),
                MonsterContext::finish_slain_motion,
            );
        }

        _ => {
            let clip = idle_clip_for_stance(stance);
            let segs = [MotionSegment { clip, markers: &[], transition: MotionSegment::ON_END }];
            ctx.tick_motion_sequence(0, &segs, |_, c, _, _| record_clip(c, 0.0));
        }
    }
}
