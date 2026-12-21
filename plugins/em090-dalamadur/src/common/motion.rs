//! Matched front and rear motions. Only the front moves in world space.
//! The rear inherits its transform from the front's root joint (mode 4).
use super::{encounter::STANCE_TRANSITIONS, hyperbeam};
use mhgu_sdk::{
    geometry::Angle,
    monster::{
        ActionId,
        context::{MonsterContext, MotionSegment},
    },
};

pub const ENTRY_BLEND: f32 = 20.0;

pub fn reset_origin(ctx: &mut MonsterContext<'_>) {
    ctx.set_motion_pose([0.0; 3], Angle::from_units(0));
}

// 76C7B4 / 89FB34 change stance upon *entering* the last clip. Waiting for
// resume_emc would leave replicas (and any interruption) in the old stance.
pub fn transition(ctx: &mut MonsterContext<'_>, slot: u8, blend: f32) -> Option<u16> {
    let pair = crate::pair(ctx);
    let tr = STANCE_TRANSITIONS[slot as usize];
    let front = ctx.kind() == pair.assets.body;
    let offset = if front { 0 } else { 100 };
    let segments = tr.clips.map(|clip| MotionSegment {
        clip: clip + offset,
        markers: &[],
        transition: MotionSegment::ON_END,
    });
    // 920058 keeps an already running 2/22/42 (or rear counterpart).
    if ctx.character().packed_motion() == segments[0].clip && ctx.take_action_entry() {
        return None;
    }
    let mut played = None;
    ctx.tick_motion_sequence_with(
        0,
        &segments[..if tr.clips[2] == 0 { 2 } else { 3 }],
        |_, clip| {
            played = Some(clip);
            if front && clip == 61 + u16::from(slot) {
                pair.encounter.with(|e| e.set_stance(tr.to));
            }
            if clip == segments[0].clip {
                blend
            } else if front {
                0.0
            } else {
                ENTRY_BLEND
            }
        },
        |_, _, _, _| {},
        |ctx| super::body::finish_transition(ctx, slot),
    );
    played
}

// 771E60 / 8A1604 pass the starting stance separately from the sequence
// of attack origins consumed by 7713EC / 8A1154.
fn dive_plan(slot: u8) -> (u8, &'static [usize]) {
    const SINGLE: [[usize; 1]; 5] = [[0], [1], [2], [3], [4]];
    match slot {
        65..=69 => (2, &SINGLE[usize::from(slot - 65)]),
        70..=74 => (0, &SINGLE[usize::from(slot - 70)]),
        75..=79 => (1, &SINGLE[usize::from(slot - 75)]),
        80 => (2, &[3, 4]),
        81 => (2, &[3, 0]),
        82 => (1, &[3, 0]),
        83 => (2, &[1, 2]),
        84 => (2, &[3, 4, 2]),
        85 => (2, &[4, 3, 2]),
        _ => unreachable!(),
    }
}

// 770954 / 770EC0 / 7759E8. Last two poses use the beam, only the last moves.
const POSES: [([f32; 3], u16); 5] = [
    ([8921.0, -14539.0, 1773.0], 49014),
    ([-1474.0, -14250.0, 11693.0], 31175),
    ([-9810.0, -14100.0, 4360.0], 18933),
    ([5224.0, -17332.0, -3455.0], 60111),
    ([-3321.0, -17949.0, 10261.0], 32258),
];

#[derive(Clone, Copy)]
pub enum Dive {
    Start,
    Prelude(f32),
    Ready,
    Strike { step: usize, fired: bool },
    Hold(usize, f32),
    Submerge(usize),
    Between(f32),
    Surfacing,
}

impl Dive {
    pub fn displaced(self) -> bool {
        matches!(
            self,
            Self::Strike { .. } | Self::Hold(..) | Self::Submerge(_) | Self::Between(_)
        )
    }

    pub fn update_beam(self, ctx: &mut MonsterContext<'_>, slot: u8, sample: f32) {
        let Self::Strike { step, .. } = self else {
            return;
        };
        if dive_plan(slot).1[step] != 4 || !sample.is_finite() {
            return;
        }
        // 775CBC / 9175A8 truncate the turn to 30 units per sample. Reconstruct
        // the 58 single-precision steps from the clip, even after a skipped tick
        // or a controller handoff. 941DBC snaps the height on crossing 506.
        let (mut pos, yaw) = POSES[4];
        let turn = (sample - 280.0).clamp(0.0, 100.0);
        const BASE: f32 = POSES[4].0[1];
        const END: f32 = -16969.0;
        const STEP: f32 = (BASE + (END - BASE) / 58.0) - BASE;
        if sample >= 506.0 {
            pos[1] = END;
        } else if sample >= 448.0 {
            pos[1] += STEP * (sample - 447.0).min(58.0);
        }
        ctx.set_motion_pose(pos, Angle::from_units(yaw - (30.0 * turn) as u16));
    }

    pub fn tick(
        &mut self,
        ctx: &mut MonsterContext<'_>,
        slot: u8,
        dt: f32,
        interrupted: bool,
    ) -> Option<u16> {
        let pair = crate::pair(ctx);
        let front = ctx.kind() == pair.assets.body;
        let (stance, poses) = dive_plan(slot);
        let ended = ctx.character().motion_ended();
        let (clip, blend) = match *self {
            Self::Start => {
                let base = if poses[0] >= 3 { 540.0 } else { 420.0 };
                *self = Self::Prelude(base + 60.0 * f32::from(stance));
                let blend = if interrupted { 0.0 } else { ENTRY_BLEND };
                match stance {
                    2 => (563, blend),
                    1 => (579, blend),
                    _ if interrupted => (1, 0.0), // the old clip used a different origin
                    _ => return None,             // stance 0 retains its current idle
                }
            }
            Self::Prelude(wait) => {
                *self = if wait > dt {
                    Self::Prelude(wait - dt)
                } else {
                    Self::Ready
                };
                return None;
            }
            Self::Ready => {
                // Stance 0 retains two independently looping idles. GU 951A80
                // pulses "ended" only on wrap, so one missed tick can separate
                // the halves by an entire loop. Follow the front's launch.
                let ready = if !front && stance == 0 {
                    super::body::dive_started(pair, slot).unwrap_or(ended)
                } else {
                    ended
                };
                return if ready {
                    self.strike(ctx, poses[0], 0)
                } else {
                    None
                };
            }
            Self::Strike {
                step,
                ref mut fired,
            } => {
                let beam = poses[step] >= 3;
                if front && beam && !*fired && ctx.character().motion_sample() >= 248.0 {
                    *fired = true;
                    hyperbeam::fire(ctx);
                }
                if !ended {
                    return None;
                }
                if front && beam {
                    hyperbeam::stop(ctx);
                }
                if step == 0 && poses.len() > 1 {
                    *self = Self::Submerge(step);
                    (if beam { 577 } else { 574 }, 0.0)
                } else {
                    let wait = if poses.len() == 1 {
                        if beam { 480.0 } else { 420.0 }
                    } else if step + 1 < poses.len() {
                        0.0
                    } else if beam {
                        660.0
                    } else {
                        540.0
                    };
                    *self = Self::Hold(step, wait);
                    return None;
                }
            }
            Self::Hold(step, wait) => {
                if wait > dt {
                    *self = Self::Hold(step, wait - dt);
                    return None;
                }
                *self = Self::Submerge(step);
                (if poses[step] >= 3 { 577 } else { 574 }, 0.0)
            }
            Self::Submerge(step) if ended => {
                if step + 1 == poses.len() {
                    *self = Self::Surfacing;
                    if front {
                        reset_origin(ctx);
                        pair.encounter.with(|e| e.set_stance(0));
                    }
                    (575, 0.0)
                } else if step == 0 {
                    *self = Self::Between(if slot == 83 { 120.0 } else { 0.0 });
                    return None;
                } else {
                    return self.strike(ctx, poses[step + 1], step + 1);
                }
            }
            Self::Between(wait) => {
                if wait > dt {
                    *self = Self::Between(wait - dt);
                    return None;
                }
                return self.strike(ctx, poses[1], 1);
            }
            Self::Surfacing if ended => {
                super::body::finish_transition(ctx, 0);
                return None;
            }
            _ => return None,
        };
        let clip = if front { clip } else { clip + 100 };
        ctx.play_clip_blended(clip, 0, blend);
        Some(clip)
    }

    fn strike(&mut self, ctx: &mut MonsterContext<'_>, pose: usize, step: usize) -> Option<u16> {
        let pair = crate::pair(ctx);
        *self = Self::Strike { step, fired: false };
        let front = ctx.kind() == pair.assets.body;
        if front {
            let (pos, yaw) = POSES[pose];
            ctx.set_motion_pose(pos, Angle::from_units(yaw));
        }
        let clip = match (front, pose >= 3) {
            (true, false) => 573,
            (true, true) => 576,
            (false, false) => 673,
            (false, true) => 676,
        };
        // Blending an old local root against the new world origin lifts the whole model.
        ctx.play_clip_blended(clip, 0, 0.0);
        Some(clip)
    }
}

// 76E374 selects the source idle even if the previous move was interrupted.
pub fn source_stance(action: ActionId) -> Option<u8> {
    match (action.group, action.slot) {
        (0, 0..=1) => Some(0),
        (1, slot @ 50..=92) => {
            source_stance(super::encounter::Encounter::body_sync_target_for(slot)?)
        }
        (1, slot @ 0..=11) => Some(slot % 3),
        (2, slot @ 0..=5) => Some(STANCE_TRANSITIONS[slot as usize].from),
        (7, 0..=4 | 60 | 61 | 86) => Some(0),
        (7, 20..=26 | 87) => Some(1),
        (7, 40..=46 | 62 | 88) => Some(2),
        (7, slot @ 65..=85) => Some(dive_plan(slot).0),
        _ => None,
    }
}

// 76F158 / 8A0740 wait *after* the wind-up. Knockdowns (772838 / 8A1BF8,
// command 3 followed by condition 4) start the timer when the fall starts.
#[derive(Clone, Copy)]
pub enum Recovery {
    Start,
    WaitForEnd { next: u16, wait: f32 },
    Timed { next: u16, wait: f32 },
    Finish,
}

impl Recovery {
    pub fn tick(
        &mut self,
        ctx: &mut MonsterContext<'_>,
        action: ActionId,
        stance: u8,
        dt: f32,
        interrupted: bool,
    ) -> Option<u16> {
        let pair = crate::pair(ctx);
        let (clip, blend) = match *self {
            Self::Start => {
                let front = ctx.kind() == pair.assets.body;
                let (clip, blend) = if action.group == 7 {
                    if front {
                        *self = Self::WaitForEnd {
                            next: 535,
                            wait: 0.0,
                        };
                        (533, ENTRY_BLEND)
                    } else {
                        let next = if action.slot == 1 { 615 } else { 617 };
                        *self = Self::WaitForEnd { next, wait: 360.0 };
                        (614, ENTRY_BLEND)
                    }
                } else {
                    let base = (if front { 769 } else { 869 }) + 20 * u16::from(stance);
                    let down = match action.slot {
                        7 => stance == 0 && ctx.break_reaction_part() == 0,
                        20 | 148 => true,
                        180 | 210 => stance == 0,
                        _ => false,
                    };
                    if down {
                        let wait = if stance == 2 { 1320.0 } else { 1260.0 };
                        *self = Self::Timed {
                            next: base + 2,
                            wait,
                        };
                        (base + 1, 50.0)
                    } else {
                        *self = Self::Finish;
                        let sever = action.slot == 114 && stance == 0;
                        (if sever { base + 3 } else { base }, 50.0)
                    }
                };
                (clip, if interrupted { 0.0 } else { blend })
            }
            Self::WaitForEnd { next, wait } => {
                if ctx.character().motion_ended() {
                    *self = Self::Timed { next, wait };
                }
                return None;
            }
            Self::Timed { next, wait } => {
                if wait > dt {
                    *self = Self::Timed {
                        next,
                        wait: wait - dt,
                    };
                    return None;
                }
                *self = Self::Finish;
                (
                    next,
                    match next {
                        535 => 8.0,
                        615 | 617 => 0.0,
                        _ => 50.0,
                    },
                )
            }
            Self::Finish => {
                if ctx.character().motion_ended() {
                    ctx.resume_emc();
                }
                return None;
            }
        };
        ctx.play_clip_blended(clip, 0, blend);
        Some(clip)
    }
}

// 76EC80 / 76FCE8 capture the point once. 77199C and 771E60 keep
// updating it strictly before the fire cutoff. GU relaxes outside these
// windows via the individual DTP limits, including the opposite direction.
pub(super) extern "C" fn track_neck(ctx: &mut MonsterContext<'_>) {
    if ctx.kind() != crate::pair(ctx).assets.body {
        return;
    }
    let action = ctx.current_action();
    let (clip, second, until, refresh) = match (action.group, action.slot) {
        (7, 0 | 2..=4) => (513, false, 322., 0.),
        (7, 41 | 43 | 45 | 46) => (555, true, 392., 0.),
        (7, 86) => (522, false, f32::INFINITY, 210.),
        (7, 88) => (559, true, f32::INFINITY, 228.),
        _ => return,
    };
    if ctx.entering_action() {
        ctx.capture_look_target();
        return;
    }
    let sample = ctx.character().motion_sample();
    if ctx.character().packed_motion() != clip || !(0. ..=until).contains(&sample) {
        return;
    }
    if sample < refresh {
        ctx.capture_look_target();
    }
    if second {
        ctx.track_from(
            [2283.16, 0., 3886.47],
            0x8555,
            0.015,
            [3641, 91, 91, 91, 2185, 5461],
            [0; 6],
        );
    } else {
        ctx.track_from(
            [-6500., 0., 1657.],
            0x43ce,
            0.005,
            [182, 364, 546, 728, 910, 1092],
            [8192, 182, 182, 182, 182, 182],
        );
    }
}
