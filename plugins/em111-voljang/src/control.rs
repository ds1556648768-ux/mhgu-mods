//! Sleep, paralysis, stun and Magnet Spike restraint (4:10/11/12).
//! Traps, flash bombs, capture, and sonic bombs are disabled via DTT + AilmentRules.
use crate::{start_clip, with_state};
use mhgu_sdk::monster::{ActionId, TransitionMode, context::MonsterContext};

pub(super) const TOPPLE: ActionId = ActionId::new(10, 167);
pub(super) const STUN: ActionId = ActionId::new(10, 32);

#[derive(Default)]
pub struct Control {
    slot: u8,
    finished: bool,
}

// Read status+1158 before GU 9D67C resets it to the monster's own yaw.
// 81142CFC ends a live restraint via 811425BC before checking the
// binding hunter. The now-null pointer selects 4:12 from either side.
pub(super) fn fall_side(ctx: &MonsterContext<'_>, action: ActionId) -> Option<bool> {
    let delta = ctx.damage_reaction_yaw().units().wrapping_sub(ctx.yaw());
    match action {
        TOPPLE if ctx.previous_action() == ActionId::new(10, 31) => Some(false),
        TOPPLE => Some(delta >= 0x8000),
        STUN => Some(delta <= 0x8000),
        _ => None,
    }
}

pub extern "C" fn enter(ctx: &mut MonsterContext<'_>, action: ActionId) {
    // 810919C8 case 8 (Sleep): clear rage immediately on entering sleep.
    if action == ActionId::new(10, 29) {
        ctx.end_enrage();
    }
    with_state(ctx, |s| {
        s.synced.topple_right = fall_side(ctx, action).unwrap_or(false);
        s.ai.clear();
        s.control = Control::default();
    });
    // Both actions can arrive before the first local motion tick.
    if action.slot == 30 && ctx.previous_action() == ActionId::new(10, 29) {
        ctx.restart_ailment_timer();
    }
}

pub fn tick(ctx: &mut MonsterContext<'_>, action: ActionId) -> bool {
    let slot = action.slot;
    if action.group != 10 || !matches!(slot, 29..=32 | 69 | 167) {
        with_state(ctx, |s| s.control.slot = 0);
        return false;
    }

    let (entry, clip, right) = with_state(ctx, |s| {
        let entry = s.control.slot != slot;
        if entry {
            s.control.slot = slot;
            s.control.finished = false;
            s.airborne = false;
            s.ai.clear();
            if slot == 29 {
                s.synced.rage_damage = 0;
                s.synced.rage_pending = false;
                s.synced.rage_visual_unlocked = false;
            }
        }
        (entry, s.clip, s.synced.topple_right)
    });

    if entry && slot == 29 {
        ctx.end_enrage();
    }

    // Group 0/4 clips:
    //   Sleep (10:29 -> 10:30 -> 10:69): 33 -> 31 -> 32 (wake)
    //   Paralysis (10:31): 65 -> 62 (0:8 recovery)
    //   Stun (10:32):
    //     4:6 (left, delta > 0x8000): 69 -> 63 -> 64 -> 62 (0:17)
    //     4:7 (right, delta <= 0x8000): 70 -> 77 -> 78 -> 62 (0:17)
    let first = match slot {
        29 => 33,
        30 => 31,
        69 => 32,
        31 => 65,
        32 | 167 if right => 70,
        32 | 167 => 69,
        _ => return false,
    };

    if !entry {
        crate::play_clip_audio(ctx, ctx.character().motion_sample());
    }
    let ended = !entry && ctx.character().motion_ended();
    let expired = ctx.ailment_frames() <= 0.0;

    let next = if entry {
        first
    } else {
        match (slot, clip) {
            // Sleep loop expired -> wake clip
            (30, 31) if expired => {
                ctx.request_action(ActionId::new(10, 69), TransitionMode::Interrupt);
                return true;
            }
            // C8DDC consumes the fall time on every peer. The full stun
            // duration starts at the first sample of the prone loop.
            (32, 69 | 70) if ended => {
                ctx.restart_ailment_timer();
                if right { 77 } else { 63 }
            }
            (31, 65) | (32, 63 | 77) if expired => {
                ctx.finish_timed_ailment();
                if slot == 31 { 62 } else { clip + 1 }
            }
            // Stun stand-up finished -> 0:17 recovery (clip 62)
            (32, 64 | 78) if ended => 62,
            // 81095284 skips the prone loop and goes straight to the rise.
            (167, 69) if ended => 64,
            (167, 70) if ended => 78,
            // A replica may observe the only end signal before taking control.
            (29, 33) | (31 | 32, 62) | (69, 32) | (167, 64 | 78) => {
                let finished = with_state(ctx, |s| {
                    s.control.finished |= ended;
                    s.control.finished
                });
                if !finished {
                    return true;
                }
                if slot == 29 {
                    ctx.request_action(ActionId::new(10, 30), TransitionMode::Interrupt);
                } else {
                    ctx.resume_emc_at_state(0);
                }
                return true;
            }
            _ => return true,
        }
    };

    start_clip(ctx, next, 0);
    true
}
