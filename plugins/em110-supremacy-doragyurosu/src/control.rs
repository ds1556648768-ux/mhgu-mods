//! Staggers, severing and timed reactions. GU owns buildup, countdown, wake-on-hit and
//! cleanup. Vita's group 0 and 4 handlers supply the playback sequence.
use crate::{State, actions, begin_clip, combat, flight, port, with_state};
use mhgu_sdk::geometry::Angle;
use mhgu_sdk::monster::{ActionId, TransitionMode, context::MonsterContext};

pub(super) const TOPPLE: ActionId = ActionId::new(10, 167);

#[derive(Default)]
pub struct Control {
    stagger: Stagger,
    slot: u8,
}

pub(super) fn recover(ctx: &mut MonsterContext<'_>) {
    ctx.resume_emc_at_state(0);
}

#[derive(Clone, Copy, Default)]
enum Stagger {
    #[default]
    Normal,
    Small,
    Air,
    Sever,
    Topple {
        right: bool,
    },
}

// GU 9B5AC, 9E5E4, 9E724 and 9E83C dispatch ground/air pairs.
// 10:37 carries a pending ground ailment through the fall.
fn stagger(ctx: &MonsterContext<'_>, slot: u8, s: &State) -> Stagger {
    let part = ctx.break_reaction_part();
    if matches!(slot, 114..=117) && part == port::TAIL_PART {
        return Stagger::Sever; // 9A828 reaction 14 -> Vita 4:3 and 4:4.
    }
    if s.flight.airborne || matches!(slot, 1 | 8 | 15 | 21 | 37) {
        return Stagger::Air;
    }
    if slot == 0 {
        return Stagger::Small;
    }
    // 81D4E4DE case 12, then 8168D35A selects the side of the fall.
    const INTERVAL: i16 = port::EMD[60].shorts[0];
    const _: () = assert!(INTERVAL > 0 && INTERVAL <= u8::MAX as i16);
    let hits = ctx.part_break_state(4);
    if part != 4 || hits == 0 || !hits.is_multiple_of(INTERVAL as u8) {
        return Stagger::Normal;
    }
    let delta = s
        .synced
        .part_four_hit_yaw
        .wrapping_sub(ctx.yaw())
        .wrapping_add(0x4000);
    Stagger::Topple {
        right: !(0x1000..0xe000).contains(&delta),
    }
}

fn play_stagger(ctx: &mut MonsterContext<'_>, slot: u8, frames: f32) {
    let reaction = with_state(ctx, |s| {
        if ctx.entering_action() {
            s.control.stagger = stagger(ctx, slot, s);
            s.flight.airborne = matches!(s.control.stagger, Stagger::Air);
        }
        s.control.stagger
    });
    let mut topple;
    let track = match reaction {
        Stagger::Air => return flight::flinch(ctx, frames),
        Stagger::Sever => actions::SEVER,
        Stagger::Small => actions::SMALL_FLINCH,
        Stagger::Normal => actions::FLINCH,
        Stagger::Topple { right } => {
            let clips = if right { [74, 75, 72] } else { [69, 70, 71] };
            topple = clips.map(actions::clip);
            topple[1].transition = actions::after_end(ctx, clips[1], port::EMD[70].shorts[0]);
            &topple
        }
    };
    actions::play(ctx, track, begin_clip, combat::tick, recover);
}

// 81142CFC selects 4:52 or 4:53 from the binding hunter's side.
// GU stores the direction back to the attacker until 9D67C clears the hit.
pub(super) fn topple_right(ctx: &MonsterContext<'_>) -> bool {
    Angle::from_units(ctx.yaw()).delta_to(ctx.damage_reaction_yaw()) < 0
}

pub extern "C" fn enter(ctx: &mut MonsterContext<'_>, action: ActionId) {
    with_state(ctx, |s| {
        s.synced.topple_right = action == TOPPLE && topple_right(ctx);
        s.control = Control::default();
    });
    // Both actions can arrive before the first local motion tick.
    if action.slot == 30 && ctx.previous_action() == ActionId::new(10, 29) {
        ctx.restart_ailment_timer();
    }
}

pub fn tick(ctx: &mut MonsterContext<'_>, action: ActionId, frames: f32) -> bool {
    if action.group != 10 {
        return false;
    }
    let slot = action.slot;
    if matches!(slot, 0 | 1 | 7 | 8 | 14 | 15 | 20 | 21 | 37 | 114..=117) {
        play_stagger(ctx, slot, frames);
        return true;
    }
    let Some((entry, clip)) = with_state(ctx, |s| {
        let first = match slot {
            29 => 38, // 81D51512, 0:15
            30 => 34,
            69 => 37, // 0:16
            31 => 76, // 81D56ADA, 4:11 and 81D567CC, 4:51
            32 => 69, // 81D562A6, 4:20
            167 if s.synced.topple_right => 74,
            167 => 69,
            _ => {
                s.control.slot = 0;
                return None;
            }
        };
        let entry = (ctx.entering_action() || s.control.slot != slot).then(|| {
            s.control.slot = slot;
            s.flight.airborne = false;
            first
        });
        Some((entry, s.audio.clip))
    }) else {
        return false;
    };
    let next = if let Some(first) = entry {
        ctx.take_action_entry();
        first
    } else {
        let ended = with_state(ctx, |s| s.motion.ended_for.is_some());
        let expired = ctx.ailment_frames() <= 0.;
        match (slot, clip) {
            (29, 38) if ended => {
                ctx.request_action(ActionId::new(10, 30), TransitionMode::Interrupt);
                return true;
            }
            (30, 34) if expired => {
                ctx.request_action(ActionId::new(10, 69), TransitionMode::Interrupt);
                return true;
            }
            // C8DDC counts down during the fall on every peer. Stun stays
            // in 10:32, so restore its duration at the local clip boundary.
            (32, 69) if ended => {
                ctx.restart_ailment_timer();
                70
            }
            (31, 76) | (32, 70) if expired => {
                ctx.finish_timed_ailment();
                if slot == 31 { 62 } else { 71 }
            }
            (69, 37) | (32, 71) if ended => 62,
            // 81D5143E goes straight from the fall to the rise, without
            // the middle loop of an ordinary part stagger or the KO timer.
            (167, 74) if ended => 72,
            (167, 69) if ended => 71,
            (_, 62) | (167, 71 | 72) if ended => {
                recover(ctx);
                return true;
            }
            _ => return true,
        }
    };
    let blend = begin_clip(ctx, next);
    ctx.play_clip_blended(next, 0, blend);
    true
}
