//! Ground reactions selected outside the combat EMC.
use crate::{lightning, port, sound};
use mhgu_sdk::monster::{
    ActionId, TransitionMode,
    context::{MonsterContext, MotionSegment},
};

// main.emc state 1 reacquires the target before phase selection in state 3.
// State 0 is the one-time entrance.
const RETARGET: u8 = 1;
const SLEEP_FRAMES: f32 = 2. * 300.;
const HOLD_FRAMES: f32 = 2. * 150.;

#[derive(Default)]
pub(super) struct Playback {
    track: &'static [MotionSegment<'static>],
    slain_started: bool,
    in_pit: bool,
    control: Option<Control>,
}

#[derive(Clone, Copy)]
struct Control {
    slot: u8,
    clip: u16,
    collapsed: bool,
    pitfall: f32,
    roar_fired: bool,
}

// 81B40C86 first applies the common EMD control, then changes the timer for
// variant 11, both on the ground and when the same status occurs in a pitfall.
pub(super) extern "C" fn enter(ctx: &mut MonsterContext<'_>, action: ActionId) {
    match action.slot {
        29 | 99 => ctx.set_ailment_frames(SLEEP_FRAMES),
        30 | 100 if ctx.previous_action() == ActionId::new(10, action.slot - 1) => {
            ctx.set_ailment_frames(SLEEP_FRAMES);
        }
        31 | 32 | 101 | 102 => ctx.set_ailment_frames(HOLD_FRAMES),
        96 => {
            if let Some((previous, base_frames)) = ctx.pitfall_tuning() {
                // 816A073E caps the first two uses and divides later ones in Vita ticks.
                let base = (base_frames / 2).clamp(0, 120);
                let ticks = if previous < 2 {
                    base
                } else {
                    (base / i16::from(previous)).max(30)
                };
                ctx.set_trap_frames(2. * f32::from(ticks));
            }
        }
        _ => {}
    }
    lightning::with_reaction(ctx, |s| s.control = None);
}

// Vita 81B38884..81B38AEC and 81B36B32..81B36C84. Use GU's sleep/awake
// slots so a hit on a sleeping monster goes through its native wakeup path.
fn control(ctx: &mut MonsterContext<'_>, action: ActionId) -> bool {
    let slot = action.slot;
    let first = match (action.group, slot) {
        (10, 29) => 110,
        (10, 30) => 121,
        (10, 31) => 109,
        (10, 32) => 103,
        (10, 69) => 108,
        (10, 96 | 97) => 114,
        (10, 98) => 116,
        (10, 99..=102) => 115,
        _ => {
            lightning::with_reaction(ctx, |s| {
                s.control = None;
                if action.group != 11 {
                    s.in_pit = false;
                }
            });
            return false;
        }
    };
    let Some((entry, mut state)) = lightning::with_reaction(ctx, |s| {
        let entry = s.control.is_none_or(|c| c.slot != slot);
        if entry {
            s.control = Some(Control {
                slot,
                clip: first,
                collapsed: false,
                pitfall: ctx.trap_frames(),
                roar_fired: false,
            });
        }
        // 81B38B62 sets actor+3195 on the tick after entering 114.
        // 81B36CB2 clears it on entry to 116, before the escape ends.
        s.in_pit = match slot {
            96 => !entry,
            97 | 99..=102 => true,
            _ => false,
        };
        (entry, s.control.unwrap())
    }) else {
        return false;
    };
    let play = |ctx: &mut MonsterContext<'_>, clip, start| {
        sound::begin(ctx, clip, start, None);
        ctx.play_clip_blended(clip, start, 0.);
    };
    if entry {
        // Consume GU's entry once. Otherwise the next update discards a
        // terminal sample that arrived before the AI handoff.
        ctx.take_action_entry();
        // A sleeping monster inside a pitfall keeps its collapsed pose when
        // advancing from GU's falling-asleep slot (99) to its sleeping slot (100).
        if slot != 100 {
            play(ctx, first, if slot == 97 { 76 } else { 0 });
        }
        return true;
    }
    sound::sample(ctx, ctx.character().motion_sample());
    // The wake-up and paralysis recovery paths play 112 outside the
    // combat EMC. They still dispatch 81B4386C at sample 66.
    if state.clip == 112 && !state.roar_fired && ctx.character().motion_sample() >= 66. {
        state.roar_fired = true;
        lightning::with_reaction(ctx, |s| s.control = Some(state));
        crate::combat::body_marker(ctx, 112, 66, ctx.character().motion_sample());
    }
    let ended = ctx.character().motion_ended();
    let change = |ctx: &mut MonsterContext<'_>, next| {
        ctx.request_action(ActionId::new(10, next), TransitionMode::Interrupt);
    };
    if (99..=102).contains(&slot) {
        // 81B38FE8..81B391C2 pause the pitfall clock through the control reaction.
        ctx.set_trap_frames(state.pitfall);
    }
    let next = match (slot, state.clip) {
        (29 | 99, _) => {
            ctx.set_ailment_frames(SLEEP_FRAMES);
            if crate::turn::completed(ctx, ended) {
                change(ctx, slot + 1);
            }
            return true;
        }
        // 81B39000..81B391C2: slots 101 and 102 keep clip 115 after
        // collapsing. A held end flag must not reset the timer again.
        (101 | 102, _) if !state.collapsed => {
            ctx.set_ailment_frames(HOLD_FRAMES);
            if ended {
                state.collapsed = true;
                lightning::with_reaction(ctx, |s| s.control = Some(state));
            }
            return true;
        }
        (30, _) if ctx.ailment_frames() <= 0. => {
            change(ctx, 69);
            return true;
        }
        (31, 109) if ctx.ailment_frames() <= 0. => {
            ctx.finish_timed_ailment();
            112
        }
        (32, 103) if ended => {
            ctx.set_ailment_frames(HOLD_FRAMES);
            118
        }
        (32, 118) if ctx.ailment_frames() <= 0. => {
            ctx.finish_timed_ailment();
            108
        }
        (69, 108) if ended => 112,
        (96 | 97, _) if ctx.trap_frames() <= 0. => {
            change(ctx, 98);
            return true;
        }
        (98, 116) if ended => 119,
        (98, 119) if ended => 120,
        (100..=102, _) if ctx.ailment_frames() <= 0. => {
            change(ctx, 97);
            return true;
        }
        (31 | 69, 112) | (32, 108) | (98, 120) if crate::turn::completed(ctx, ended) => {
            ctx.resume_emc_at_state(RETARGET);
            return true;
        }
        _ => return true,
    };
    state.clip = next;
    lightning::with_reaction(ctx, |s| s.control = Some(state));
    play(ctx, next, 0);
    true
}

// Apply 81B40C86's parity test to the native count restored by GU CB22C.
fn stagger(ctx: &MonsterContext<'_>) -> &'static [MotionSegment<'static>] {
    let part = ctx.break_reaction_part();
    match (part, ctx.part_break_state(part) % 2) {
        (0 | 7, _) => FLINCH_101,
        (3 | 5, 0) => LEFT_DOWN,
        (4 | 6, 0) => RIGHT_DOWN,
        _ => FLINCH_100,
    }
}

const fn motion(clip: u16) -> MotionSegment<'static> {
    MotionSegment {
        clip,
        markers: &[],
        transition: MotionSegment::ON_END,
    }
}

const FLINCH_101: &[MotionSegment<'static>] = &[motion(101)];
const FLINCH_100: &[MotionSegment<'static>] = &[motion(100)];
const SEVER: &[MotionSegment<'static>] = &[motion(111)];
const LEFT_DOWN: &[MotionSegment<'static>] = &[motion(103), motion(118), motion(108)];
const RIGHT_DOWN: &[MotionSegment<'static>] = &[motion(104), motion(117), motion(107)];
const DEATH: &[MotionSegment<'static>] = &[MotionSegment {
    markers: &[4, 180],
    ..motion(113)
}];
const PIT_DEATH: &[MotionSegment<'static>] = &[MotionSegment {
    markers: &[24, 182],
    ..motion(115)
}];

pub(super) fn tick(ctx: &mut MonsterContext<'_>, action: ActionId) -> bool {
    if control(ctx, action) {
        return true;
    }
    let track = match (action.group, action.slot) {
        // Vita 816A0CDA selects body motion 111 for the species 146 sever.
        (10, 114..=117) if ctx.break_reaction_part() == port::TAIL_PART && ctx.tail_detached() => {
            SEVER
        }
        (11, _) => {
            // GU A134C runs inside 0xADB3C before on_action_tick and flips
            // phase (status + 417) from 0 to 1 without starting the death motion.
            let (started, death) = lightning::with_reaction(ctx, |s| {
                let first = !s.slain_started;
                s.slain_started = true;
                (first, if s.in_pit { PIT_DEATH } else { DEATH })
            })
            .unwrap_or((false, DEATH));
            if started && !ctx.entering_action() {
                sound::begin(ctx, death[0].clip, 0, None);
                let blend = lightning::blend_frames(ctx, 6, 0);
                ctx.play_clip_blended(death[0].clip, 0, blend);
                return true;
            }
            death
        }
        (10, 7) => lightning::with_reaction(ctx, |s| {
            s.slain_started = false;
            // Latch once, even if another part is hit during the reaction.
            if ctx.entering_action() {
                s.track = stagger(ctx);
            }
            s.track
        })
        .unwrap_or(&[]),
        _ => {
            lightning::with_reaction(ctx, |s| s.slain_started = false);
            return false;
        }
    };
    let first = |clip| if matches!(clip, 100 | 101) { 7 } else { 0 };
    if !ctx.entering_action() {
        sound::sample(ctx, ctx.character().motion_sample());
    }
    if let Some(initial) = track.first() {
        let ended = ctx.tick_motion_sequence_local(
            first(initial.clip),
            track,
            |ctx, clip| {
                sound::begin(ctx, clip, first(clip), None);
                let blend = match clip {
                    113 | 115 => 6,
                    100 | 101 | 103 | 104 | 111 => 4,
                    _ => 0,
                };
                lightning::blend_frames(ctx, blend, 0)
            },
            |ctx, clip, frame, _| sound::pose(ctx, clip, frame, false),
        );
        if action.group == 11 {
            ctx.finish_slain_motion();
        } else if action.group == 10 && crate::turn::completed(ctx, ended) {
            ctx.resume_emc_at_state(RETARGET);
        }
    }
    true
}
