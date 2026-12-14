//! Ground control reactions. GU owns buildup, countdown, wake-on-hit and
//! cleanup. Vita's group 0 and 4 handlers supply the playback sequence.
use crate::{begin_clip, with_state};
use mhgu_sdk::monster::{ActionId, TransitionMode, context::MonsterContext};

#[derive(Default)]
pub struct Control {
    slot: u8,
    duration: f32,
    recovered: bool,
}

pub fn handles(action: ActionId) -> bool {
    action.group == 10 && matches!(action.slot, 29..=32 | 69)
}

pub extern "C" fn enter(ctx: &mut MonsterContext<'_>, _: ActionId) {
    with_state(ctx, |s| s.control = Control::default());
}

pub fn tick(ctx: &mut MonsterContext<'_>, action: ActionId) -> bool {
    let first = match (action.group, action.slot) {
        (10, 29) => 38, // 81D51512, 0:15
        (10, 30) => 34,
        (10, 69) => 37, // 0:16
        (10, 31) => 76, // 81D56ADA, 4:11
        (10, 32) => 69, // 81D562A6, 4:20
        _ => {
            with_state(ctx, |s| s.control.slot = 0);
            return false;
        }
    };
    let slot = action.slot;
    let (entry, clip, duration) = with_state(ctx, |s| {
        let entry = s.control.slot != slot;
        if entry {
            s.control = Control {
                slot,
                duration: ctx.ailment_frames(),
                recovered: false,
            };
            s.requests = &[];
        }
        (entry, s.audio.clip, s.control.duration)
    });
    if !entry {
        crate::play_clip_audio(ctx, ctx.character().motion_sample());
    }
    let ended = !entry && ctx.character().motion_ended();
    let expired = ctx.ailment_frames() <= 0.;
    let next = if entry {
        first
    } else {
        match (slot, clip) {
            (29, 38) if ended => {
                if ctx.locally_owned() {
                    ctx.set_ailment_frames(duration);
                    ctx.request_action(ActionId::new(10, 30), TransitionMode::Interrupt);
                }
                return true;
            }
            (30, 34) if expired => {
                ctx.request_action(ActionId::new(10, 69), TransitionMode::Interrupt);
                return true;
            }
            (32, 69) if ended => {
                if ctx.locally_owned() {
                    ctx.set_ailment_frames(duration);
                }
                70
            }
            (31, 76) | (32, 70) if expired => {
                if ctx.locally_owned() {
                    ctx.finish_timed_ailment();
                }
                if slot == 31 { 62 } else { 71 }
            }
            (69, 37) | (32, 71) if ended => 62,
            (_, 62) => {
                // A replica can finish the last clip before ownership changes.
                // Remember even a single end signal while awaiting GU's next action.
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
    let blend = begin_clip(ctx, next);
    ctx.play_clip_blended(next, 0, blend);
    true
}
