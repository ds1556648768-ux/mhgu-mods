//! 81AB92D4 -> group 4 reactions, including 81ABAE62 prone timers.
use crate::{ActionId, MonsterContext, actions::*, with_state};
pub fn right(ctx: &MonsterContext<'_>, action: ActionId) -> bool {
    let delta = ctx.damage_reaction_yaw().units().wrapping_sub(ctx.yaw());
    match action.slot {
        // 81142CFC clears +3424 via 811425BC when ending a live hold.
        // With no hunter left it requests 4:26 (69 -> 71).
        167 => ctx.previous_action() != ActionId::new(10, 31) && delta >= 0x8000,
        // 81AB92D4 explicitly includes the half-turn in 4:21.
        32 => delta <= 0x8000,
        _ => false,
    }
}

// 81AB92D4 cases 6 and 17 override the EMD duration with 90
// thirty-hertz ticks while heated. 4:24 is a separate weapon restraint.
fn heat_limit(ctx: &mut MonsterContext<'_>, action: ActionId) {
    if (action.slot == 32 || action.slot == 31 && ctx.is_paralyzed())
        && with_state(ctx, |s| s.synced.heat != 0)
    {
        ctx.set_ailment_frames(180.);
    }
}

pub extern "C" fn enter(ctx: &mut MonsterContext<'_>, action: ActionId) {
    heat_limit(ctx, action);
    with_state(ctx, |s| {
        s.synced.pc = 0;
        if ctx.locally_owned() {
            s.synced.right = right(ctx, action);
        }
    });
}

pub fn begin(ctx: &mut MonsterContext<'_>, action: ActionId) {
    let part = ctx.break_reaction_part();
    let count = ctx.part_break_state(part);
    let right = with_state(ctx, |s| {
        s.motion = Motion {
            clip: s.motion.clip,
            ..Default::default()
        };
        s.synced.pc = 0;
        s.synced.right
    });
    let seq: &'static [u16] = match action.slot {
        31 => &[76, 62],
        32 if right => &[74, 75, 72, 62],
        32 => &[69, 70, 71, 62],
        167 if right => &[74, 72],
        167 => &[69, 71],
        0 => &[66],
        _ => match part {
            1 | 2 => &[64],
            3 if count >= 2 => &[74, 75, 72],
            4 if count >= 2 => &[69, 70, 71],
            3 | 4 => &[66],
            5 => &[63],
            6 if count == 1 || count == 2 => &[113],
            6 => &[63],
            7 if matches!(action.slot, 114..=117)
                && ctx.part_break_stage(7).is_some_and(|n| n > 0) =>
            {
                &[65, 83]
            }
            _ => &[60],
        },
    };
    play(ctx, seq);
}

pub fn tick(ctx: &mut MonsterContext<'_>, action: ActionId, frames: f32) {
    let (clip, finished) = with_state(ctx, |s| (s.motion.clip, s.motion.finished));
    let ended = ctx.character().motion_ended();
    if finished {
        if ctx.locally_owned() {
            ctx.resume_emc_at_state(0);
        }
        return;
    }
    // The sever reaction turns by 936 Vita units every two MOT samples
    // from 52 to 122, then applies an eight-unit correction (81ABE984).
    if clip == 65 {
        let base = with_state(ctx, |s| s.motion.yaw);
        let t = if ended {
            122.
        } else {
            ctx.character().motion_sample()
        };
        let amount = ((t - 52.).clamp(0., 70.) * 468.) as i32 + if ended { 8 } else { 0 };
        ctx.set_yaw(mhgu_sdk::geometry::Angle::from_units(base).offset(-amount));
    }
    if matches!(clip, 70 | 75 | 76) {
        let expired = if matches!(action.slot, 31 | 32) {
            ctx.ailment_frames() <= 0.
        } else {
            with_state(ctx, |s| {
                s.motion.prone += frames;
                s.motion.prone >= 240.
            })
        };
        if !expired {
            if ended {
                start(ctx, clip, 0);
            }
            return;
        }
        if matches!(action.slot, 31 | 32) {
            ctx.finish_timed_ailment();
        }
    } else if !ended {
        return;
    }
    if action.slot == 32 && matches!(clip, 69 | 74) {
        ctx.restart_ailment_timer();
        heat_limit(ctx, action);
    }
    if !next(ctx) {
        with_state(ctx, |s| s.motion.finished = true);
        if ctx.locally_owned() {
            ctx.resume_emc_at_state(0);
        }
    }
}
