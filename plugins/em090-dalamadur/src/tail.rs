//! Dalamadur rear/tail (`em091_00`, MH4U `uEm083`) behavior state machine.
use crate::{
    appearance, effects,
    motion::{self, Dive, Recovery},
    network,
    shared::{self, ENCOUNTER, SOUND_TAIL, STANCE_TRANSITIONS},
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
    pending_body: Option<ActionId>,
    wait: f32,
    dive: Dive,
    recovery: Recovery,
    fx: effects::SpanTracker,
}

impl TailState {
    const fn new() -> Self {
        Self {
            clip: 0,
            last_action: ActionId::new(0, 0),
            saw_action: false,
            remote_entry: None,
            pending_body: None,
            wait: 0.0,
            dive: Dive::Start,
            recovery: Recovery::Start,
            fx: effects::SpanTracker::new_const(),
        }
    }

    fn reset_action_locals(&mut self, action: ActionId) {
        self.fx = effects::SpanTracker::new_const();
        self.last_action = action;
        self.saw_action = true;
        self.wait = 0.0;
        self.dive = Dive::Start;
        self.recovery = Recovery::Start;
    }
}

static STATE: Shared<TailState> = Shared::new(TailState::new());

pub fn reset_state() {
    STATE.with(|s| *s = TailState::new());
}

/// Called from `MonsterReplication::unpack` on remote peers right before GU enters a new action.
pub fn on_remote_action_change(action: ActionId) {
    let pending = ENCOUNTER.with(|e| {
        if e.body_action == action && matches!((action.group, action.slot), (7, 65..=85)) {
            // The body's action packet can arrive before the rear's confirmation.
            Some(action)
        } else {
            e.synced
                .body_sync_target
                .filter(|_| e.mirror_target() == Some(action))
        }
    });
    STATE.with(|s| {
        s.remote_entry = Some(action);
        s.pending_body = pending;
    });
}

pub static HOOKS: BehaviorHooks = BehaviorHooks {
    on_spawn: Some(on_spawn),
    on_action_request: Some(shared::on_action_request),
    on_action_tick: Some(on_action_tick),
    ..BehaviorHooks::EMPTY
};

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
    MotionSegment {
        clip: 663,
        markers: &[],
        transition: MotionSegment::ON_END,
    },
    MotionSegment {
        clip: 664,
        markers: &[],
        transition: MotionSegment::ON_END,
    },
    MotionSegment {
        clip: 675,
        markers: &[],
        transition: MotionSegment::ON_END,
    },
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
    record_clip(101);
    ctx.play_clip(101, 0);
}

fn record_clip(clip: u16) {
    STATE.with(|s| s.clip = clip);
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

fn try_sever_tail(ctx: &mut MonsterContext<'_>) {
    if ctx.tail_detached() || ENCOUNTER.with(|e| e.synced.tail_severed) {
        return;
    }
    // GU `0x53AAD8` and `0xC2330` both remap logical bone IDs via `actor+1176`.
    let landing = ctx
        .character()
        .joint_position(u16::from(TAIL_SEVER_LOGICAL_BONE))
        .unwrap_or_else(|| ctx.character().position());
    if ctx.detach_tail(TAIL_SEVER_LOGICAL_BONE, landing) {
        ENCOUNTER.with(|e| {
            e.synced.tail_severed = true;
            e.stream.tail_dirty = true;
            e.stream.body_dirty = true;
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
        if actor != 0
            && let Some(mut rear) = unsafe { MonsterContext::from_raw(actor) }
        {
            follow_body(&mut rear, body);
        }
    }
}

fn wait_elapsed(dt: f32) -> bool {
    STATE.with(|s| {
        s.wait -= dt;
        s.wait <= 0.0
    })
}

// 8A030C checks the body's actual action. The GU handshake confirms a
// request first, so don't consume the entry or its timers while it retries.
fn waiting_for_body(ctx: &mut MonsterContext<'_>, action: ActionId) -> bool {
    let Some(target) = STATE.with(|s| s.pending_body) else {
        return false;
    };
    let (started, waiting, stance) = ENCOUNTER.with(|e| {
        (
            e.body_actor != 0 && e.body_action == target,
            e.synced.body_sync_ready && e.synced.body_sync_target == Some(target),
            e.synced.stance,
        )
    });
    if shared::Encounter::tail_mirror_for(target) != Some(action) {
        STATE.with(|s| s.pending_body = None);
        return false;
    }
    if started {
        if !matches!((action.group, action.slot), (7, 65..=85)) {
            STATE.with(|s| s.pending_body = None);
        }
        return false;
    }
    if !waiting {
        // The front left a paired dive early. Do not finish the old attack
        // attached to a joint that has already returned to its normal origin.
        let displaced = STATE.with(|s| core::mem::replace(&mut s.dive, Dive::Start).displaced());
        if displaced {
            let clip = idle_clip_for_stance(stance);
            record_clip(clip);
            ctx.play_clip_blended(clip, 0, 0.0);
        }
        ctx.resume_emc();
    }
    true
}

unsafe extern "C" fn on_action_tick(ctx: &mut MonsterContext<'_>, action: ActionId) {
    ctx.suppress_monster_push();
    let dt = scene_frames().clamp(0.0, 4.0);
    let sample = ctx.character().motion_sample();
    let ended = ctx.character().motion_ended();
    // GU 76154 resets status +417 even on identical consecutive actions.
    // Only custom phases consume it here. The sequence helpers own their cursor.
    let waiting = waiting_for_body(ctx, action);
    let custom = matches!((action.group, action.slot),
        (0, 0..=1) | (1, 0..=8 | 50..=52) | (7, 1 | 2 | 65..=85) | (10, _));
    let entering = if custom && !waiting {
        ctx.take_action_entry()
    } else {
        ctx.entering_action()
    };
    let (action_changed, interrupted) = STATE.with(|s| {
        if waiting {
            return (false, false);
        }
        let remote_entry = s.remote_entry.take() == Some(action) && !ctx.locally_owned();
        let changed = !s.saw_action || s.last_action != action || entering || remote_entry;
        let interrupted = changed && s.dive.displaced();
        if changed {
            s.reset_action_locals(action);
        }
        (changed, interrupted)
    });
    let blend = if interrupted {
        0.0
    } else {
        motion::ENTRY_BLEND
    };

    let stance = ENCOUNTER.with(|e| {
        if e.synced.tail_action != action {
            e.synced.tail_action = action;
            e.synced.tail_sync_ack = false;
            e.stream.tail_dirty = true;
        }
        e.synced.stance
    });

    let parent = ENCOUNTER.with(|e| e.body_actor);
    if parent != 0
        && parent != ctx.actor_address()
        && let Some(body) = unsafe { MonsterContext::from_raw(parent) }
    {
        follow_body(ctx, &body);
    }

    shared::sync_actor_hp_and_rage(ctx, false);

    // Trigger severed tail prop (`em091_00_tail`, logical bone 157) when cut threshold is met.
    let part7_cut = (action == ActionId::new(10, 114) && ctx.break_reaction_part() == 7)
        || ctx.part_break_stage(7).is_some_and(|stage| stage >= 1);
    if part7_cut {
        try_sever_tail(ctx);
    }

    appearance::sync_tail(ctx);
    network::publish_tail(ctx, dt);

    let live_clip = ctx.character().packed_motion();
    let cur_clip = if live_clip != 0 {
        record_clip(live_clip);
        live_clip
    } else {
        STATE.with(|s| s.clip)
    };
    surfaces::update_tail(ctx, cur_clip);
    STATE.with(|s| s.fx.update(ctx, cur_clip, sample));

    // Synchronized dual death trigger once body & tail lethal gate is met.
    let should_die = ENCOUNTER.with(|e| e.synced.death_triggered);
    if should_die && action.group != 11 {
        let _ = ctx.request_action(ActionId::new(11, 0), TransitionMode::Interrupt);
        return;
    }
    if waiting {
        return;
    }

    match (action.group, action.slot) {
        (0, 0..=1) | (1, 0..=8) => {
            let clip = match (action.group, action.slot) {
                (1, 3..=5) => behavior_clip_for_stance(action.slot - 3),
                (1, slot) => idle_clip_for_stance(slot % 3),
                _ => idle_clip_for_stance(0),
            };
            let poll = action.group == 1 && action.slot >= 6;
            if action_changed {
                if poll {
                    STATE.with(|s| s.wait = 60.0);
                }
                if live_clip != clip || interrupted || (ended && !poll) {
                    record_clip(clip);
                    ctx.play_clip_blended(clip, 0, blend);
                }
            } else if (poll && wait_elapsed(dt)) || (!poll && ended) {
                ctx.resume_emc();
            }
        }

        // Sync wait (`1:50..52`, MH4U `0x8A030C` + `0xFF5CD8` sync table).
        // Only ACK after `request_action` actually succeeds.
        (1, 50..=52) => {
            if action_changed {
                STATE.with(|s| s.wait = shared::SYNC_WAIT);
                let clip = idle_clip_for_stance(action.slot - 50);
                if live_clip != clip || interrupted {
                    record_clip(clip);
                    ctx.play_clip_blended(clip, 0, blend);
                }
            }
            if !ctx.locally_owned() {
                return;
            }
            if !action_changed && wait_elapsed(dt) {
                ctx.resume_emc();
                return;
            }
            let mirror = ENCOUNTER.with(|e| {
                if !e.synced.body_sync_ready || e.mirror_confirmed() {
                    return None;
                }
                Some((
                    e.mirror_target()?,
                    e.synced.sync_seq,
                    e.synced.body_sync_target?,
                ))
            });
            if let Some((next, seq, target)) = mirror {
                if ctx.request_action(next, TransitionMode::Normal) && ctx.current_action() == next
                {
                    STATE.with(|s| s.pending_body = Some(target));
                    ENCOUNTER.with(|e| {
                        e.synced.tail_action = next;
                        e.synced.tail_sync_ack = true;
                        e.synced.tail_ack_seq = seq;
                        e.stream.tail_dirty = true;
                    });
                }
            }
        }

        (2, slot) if (slot as usize) < STANCE_TRANSITIONS.len() => {
            if let Some(clip) = motion::transition(ctx, slot, blend) {
                record_clip(clip);
            }
        }

        // Stage destruction 1 (`7:60`, LMT `623`, breaks `k01` @ frame `1238` -> Phase 2 BGM!).
        (7, 60) => {
            ctx.tick_motion_sequence_with(
                0,
                SEG_K01,
                |_, c| {
                    record_clip(c);
                    blend
                },
                |ctx, _, stamp, _| {
                    if stamp == 1238 {
                        shared::trigger_stage_break(ctx, 1);
                    }
                },
                |ctx| {
                    ENCOUNTER.with(|e| {
                        e.synced.tail_action = ActionId::new(0, 0);
                        e.stream.tail_dirty = true;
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
                    record_clip(c);
                    blend
                },
                |ctx, _, stamp, _| {
                    if stamp == 810 {
                        shared::trigger_stage_break(ctx, 2);
                    }
                },
                |ctx| {
                    ENCOUNTER.with(|e| {
                        e.synced.tail_action = ActionId::new(0, 0);
                        e.stream.tail_dirty = true;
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
                    record_clip(c);
                    if c == 663 { blend } else { 0.0 }
                },
                |_, _, _, _| {},
                MonsterContext::resume_emc,
            );
        }

        (7, slot @ 65..=85) => {
            let mut dive = STATE.with(|s| s.dive);
            if let Some(clip) = dive.tick(ctx, slot, dt, interrupted) {
                record_clip(clip);
            }
            STATE.with(|s| s.dive = dive);
        }
        (7, 1 | 2) | (10, _) => {
            let mut recovery = STATE.with(|s| s.recovery);
            if let Some(clip) = recovery.tick(ctx, action, stance, dt, interrupted) {
                record_clip(clip);
            }
            STATE.with(|s| s.recovery = recovery);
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
                    record_clip(c);
                    blend
                },
                |ctx, _, _, _| ctx.open_attack(row),
                MonsterContext::resume_emc,
            );
        }

        // Death (`11:*`, LMT `929`, 749 frames -> rear 4× body carve via `finish_slain_motion`).
        (11, _) => {
            ctx.tick_motion_sequence_with(
                0,
                SEG_DEATH,
                |_, c| {
                    record_clip(c);
                    blend
                },
                |_, _, _, _| surfaces::teardown_tail(),
                MonsterContext::finish_slain_motion,
            );
        }

        _ => {
            let clip = idle_clip_for_stance(stance);
            ctx.tick_motion_action(clip, 0);
        }
    }
}
