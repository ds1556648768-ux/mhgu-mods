//! Ground control reactions. GU owns buildup, countdown, wake-on-hit and
//! cleanup. Vita's group 0 and 4 handlers supply the playback sequence.
use crate::{begin_clip, with_state};
use mhgu_sdk::geometry::Angle;
use mhgu_sdk::monster::{ActionId, TransitionMode, context::MonsterContext};

pub(super) const TOPPLE: ActionId = ActionId::new(10, 167);

#[derive(Default)]
pub struct Control {
    slot: u8,
    duration: f32,
    recovered: bool,
    pub(super) topple_right: bool,
}

pub fn handles(action: ActionId) -> bool {
    action.group == 10 && matches!(action.slot, 29..=32 | 69 | 167)
}

// 81142CFC selects 4:52 or 4:53 from the binding hunter's side.
// GU stores the direction back to the attacker until 9D67C clears the hit.
pub(super) fn topple_right(ctx: &MonsterContext<'_>) -> bool {
    Angle::from_units(ctx.yaw()).delta_to(ctx.damage_reaction_yaw()) < 0
}

pub extern "C" fn enter(ctx: &mut MonsterContext<'_>, action: ActionId) {
    with_state(ctx, |s| {
        s.control = Control {
            topple_right: action == TOPPLE && topple_right(ctx),
            ..Control::default()
        };
    });
}

pub fn tick(ctx: &mut MonsterContext<'_>, action: ActionId) -> bool {
    let slot = action.slot;
    let Some((entry, clip, duration)) = with_state(ctx, |s| {
        let first = match (action.group, slot) {
            (10, 29) => 38, // 81D51512, 0:15
            (10, 30) => 34,
            (10, 69) => 37, // 0:16
            (10, 31) => 76, // 81D56ADA, 4:11 and 81D567CC, 4:51
            (10, 32) => 69, // 81D562A6, 4:20
            (10, 167) if s.control.topple_right => 74,
            (10, 167) => 69,
            _ => {
                s.control.slot = 0;
                return None;
            }
        };
        let entry = (s.control.slot != slot).then(|| {
            s.control.slot = slot;
            s.control.duration = ctx.ailment_frames();
            s.control.recovered = false;
            s.requests = &[];
            first
        });
        Some((entry, s.audio.clip, s.control.duration))
    }) else {
        return false;
    };
    let next = if let Some(first) = entry {
        first
    } else {
        crate::play_clip_audio(ctx, ctx.character().motion_sample());
        let ended = ctx.character().motion_ended();
        let expired = ctx.ailment_frames() <= 0.;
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
            // 81D5143E goes straight from the fall to the rise, without
            // the middle loop of an ordinary part stagger or the KO timer.
            (167, 74) if ended => 72,
            (167, 69) if ended => 71,
            (_, 62) | (167, 71 | 72) => {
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
