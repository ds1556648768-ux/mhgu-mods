//! Sleep, paralysis, stun and Magnet Spike restraint (4:10/11/12).
//! Traps, flash bombs, capture, and sonic bombs are disabled via DTT + AilmentRules.
use crate::{start_clip, with_state};
use mhgu_sdk::monster::{ActionId, TransitionMode, context::MonsterContext};

pub(super) const TOPPLE: ActionId = ActionId::new(10, 167);
pub(super) const STUN: ActionId = ActionId::new(10, 32);

#[derive(Default)]
pub struct Control {
    slot: u8,
    duration: f32,
    pub(super) right: bool,
    recovered: bool,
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
        s.control = Control {
            right: fall_side(ctx, action).unwrap_or(false),
            ..Control::default()
        };
        s.ai.clear();
    });
}

pub fn tick(ctx: &mut MonsterContext<'_>, action: ActionId) -> bool {
    let slot = action.slot;
    if action.group != 10 || !matches!(slot, 29..=32 | 69 | 167) {
        with_state(ctx, |s| s.control.slot = 0);
        return false;
    }

    let (entry, clip, duration, right) = with_state(ctx, |s| {
        let entry = s.control.slot != slot;
        if entry {
            s.control.slot = slot;
            s.control.duration = ctx.ailment_frames();
            s.control.recovered = false;
            s.airborne = false;
            s.ai.clear();
            if slot == 29 {
                s.rage_damage = 0;
                s.rage_pending = false;
                s.rage_visual_unlocked = false;
            }
        }
        (entry, s.clip, s.control.duration, s.control.right)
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
            // Sleep fall-asleep finished -> sleep loop
            (29, 33) if ended => {
                if ctx.locally_owned() {
                    ctx.set_ailment_frames(duration);
                    ctx.request_action(ActionId::new(10, 30), TransitionMode::Interrupt);
                }
                return true;
            }
            // Sleep loop expired -> wake clip
            (30, 31) if expired => {
                ctx.request_action(ActionId::new(10, 69), TransitionMode::Interrupt);
                return true;
            }
            // Paralysis expired -> 0:8 recovery (clip 62)
            (31, 65) if expired => {
                if ctx.locally_owned() {
                    ctx.finish_timed_ailment();
                }
                62
            }
            // Stun collapse -> ground loop
            (32, 69) if ended => {
                if ctx.locally_owned() {
                    ctx.set_ailment_frames(duration);
                }
                63
            }
            (32, 70) if ended => {
                if ctx.locally_owned() {
                    ctx.set_ailment_frames(duration);
                }
                77
            }
            // Stun ground loop expired -> stand up (64 / 78)
            (32, 63) if expired => {
                if ctx.locally_owned() {
                    ctx.finish_timed_ailment();
                }
                64
            }
            (32, 77) if expired => {
                if ctx.locally_owned() {
                    ctx.finish_timed_ailment();
                }
                78
            }
            // Stun stand-up finished -> 0:17 recovery (clip 62)
            (32, 64 | 78) if ended => 62,
            // 81095284 skips the prone loop and goes straight to the rise.
            (167, 69) if ended => 64,
            (167, 70) if ended => 78,
            // A replica may observe the only end signal before taking control.
            (31 | 32, 62) | (69, 32) | (167, 64 | 78) => {
                let recovered = with_state(ctx, |s| {
                    s.control.recovered |= ended;
                    s.control.recovered
                });
                if recovered && ctx.locally_owned() {
                    if matches!(slot, 31 | 32) {
                        ctx.finish_timed_ailment();
                    }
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
