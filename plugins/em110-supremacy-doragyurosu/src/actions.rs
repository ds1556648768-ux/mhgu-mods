//! Group 3 of the species-95 Vita action table (81D5341E).
use crate::target::Target;
use crate::{port, with_state};
use mhfz_sdk::monster::target::{self, Targeting};
use mhgu_sdk::{
    geometry::Angle,
    monster::{
        ActionId,
        context::{MonsterContext, MotionSegment},
    },
    scene::random_u32,
};

pub(super) const fn clip(number: u16) -> MotionSegment<'static> {
    MotionSegment {
        clip: number,
        markers: crate::combat::markers(number),
        transition: MotionSegment::ON_END,
    }
}

const fn until(number: u16, transition: u32) -> MotionSegment<'static> {
    MotionSegment {
        transition,
        ..clip(number)
    }
}

macro_rules! clips {
    ($($number:expr),+ $(,)?) => { const { &[ $(clip($number)),+ ] } }
}

pub const WAIT: &[MotionSegment<'static>] = clips![1];
pub const DEATH: &[MotionSegment<'static>] = clips![68];
pub const REAR_UP: &[MotionSegment<'static>] = &[MotionSegment {
    markers: &[0, 40, 56, 112, 194],
    ..clip(54)
}];
pub const SMALL_FLINCH: &[MotionSegment<'static>] = clips![60];
pub const FLINCH: &[MotionSegment<'static>] = clips![61];
pub const SEVER: &[MotionSegment<'static>] = clips![65, 83];

const BASE: u8 = 131;
const SINGLE: u8 = 211;
const DOUBLE: u8 = 220;

// 8168D3AA classifies the target relative to the actor. Only lateral sectors
// force a side. The remaining sectors use the action's random low bit.
fn sector(delta: i16) -> u8 {
    match (delta as u16).wrapping_add(0x4000) {
        0x1000..=0x7000 => 0,
        0x7001..=0xa000 => 3,
        0xa001..=0xdfff => 2,
        _ => 1,
    }
}

// Choose on the owner and send the resolved variant as part of GU's action.
// A viewer must not roll again or infer the side from a newer hunter pose.
pub fn request(ctx: &MonsterContext<'_>, slot: u8) -> ActionId {
    let resolved = match slot {
        3 | 6 | 20 => {
            let heading = Angle::from_units(ctx.yaw());
            let side = Target::current(ctx).map_or(0, |to| sector(heading.delta_to(to.yaw)));
            let higher = match side {
                1 => true,
                3 => false,
                _ => (unsafe { random_u32() }) & 1 == 0,
            };
            BASE + slot + 1 + u8::from(higher)
        }
        38 | 67 => {
            let roll = unsafe { random_u32() } as u16;
            let index = if slot == 38 { roll.min(9) } else { roll % 10 } as u8;
            match index {
                0 => BASE + slot,
                _ if slot == 38 => SINGLE + index - 1,
                _ => DOUBLE + index - 1,
            }
        }
        _ => BASE + slot,
    };
    ActionId::new(3, resolved)
}

pub fn decode(action: ActionId) -> Option<(u8, u16)> {
    if action.group != 3 {
        return None;
    }
    match action.slot {
        BASE..=210 => Some((action.slot - BASE, 0)),
        SINGLE..=219 => Some((38, u16::from(action.slot - SINGLE + 1))),
        DOUBLE..=228 => Some((67, u16::from(action.slot - DOUBLE + 1))),
        _ => None,
    }
}

pub fn sequence(slot: u8) -> &'static [MotionSegment<'static>] {
    match slot {
        1 => clips![16, 105, 22],
        2 => clips![16, 110, 22],
        4 => clips![16, 111, 22],
        3 | 5 => clips![16, 112, 22],
        7 => clips![16, 113],
        6 | 8 => clips![16, 114],
        9 => clips![16, 115],
        12 => clips![116],
        15 => {
            const {
                &[
                    until(17, port::EMD[121].shorts[0] as u32),
                    clip(121),
                    clip(51),
                ]
            }
        }
        19 => clips![124, 51],
        21 => const { &[until(117, port::EMD[117].shorts[2] as u32), clip(117)] },
        20 | 22 => const { &[until(118, port::EMD[117].shorts[2] as u32), clip(118)] },
        26 => clips![122],
        27 => clips![123],
        28 => clips![128],
        29 => clips![129],
        30 => clips![130],
        31 => clips![136],
        32 => clips![137],
        33 => clips![138],
        34 => const { &[clip(16), until(155, 48), clip(156), clip(157), clip(22)] },
        35 => clips![158],
        37 => clips![16, 140, 140, 140, 22],
        39 => clips![163, 163, 163, 51],
        60 | 64 => clips![165],
        61 => clips![166],
        62 => clips![167, 51],
        63 => clips![168],
        _ => &[],
    }
}

pub const PAUSE: &[MotionSegment<'static>] = clips![55];

// 81D53FEA and 81D53F3E call 81695BFA directly, bypassing the motion table.
// Primary channel requests 1101 and 1022 also have both auxiliary channels.
pub fn pivots(index: u16) -> [MotionSegment<'static>; 6] {
    [16, 141, 145 + index, 101, 145 + (index + 4) % 10, 22].map(clip)
}

#[derive(Default)]
pub struct Motion {
    pub ended_for: Option<f32>,
    segments_started: usize,
    pub elapsed: f32,
    pub charge_elapsed: f32,
    pub previous_sample: f32,
    pub spin_speed: f32,
    pub approach_ready: bool,
    approach_goal: Option<[f32; 3]>,
    approach_distance: f32,
    stop_requested: bool,
    approach_position: Option<[f32; 3]>,
    pub second_pivot: bool,
}

// GU invokes the final callback only on the current owner. A replica can
// receive the only end pulse, then become owner before the next action.
// Count sequence entries, since the last two clips may be identical (117/118).
pub(super) fn play(
    ctx: &mut MonsterContext<'_>,
    segments: &[MotionSegment<'_>],
    mut begin: impl FnMut(&MonsterContext<'_>, u16) -> f32,
    marker: impl FnMut(&mut MonsterContext<'_>, u16, u32, f32),
    complete: impl FnOnce(&mut MonsterContext<'_>),
) {
    let mut completed = false;
    ctx.tick_motion_sequence_with(
        0,
        segments,
        |ctx, clip| {
            with_state(ctx, |s| s.motion.segments_started += 1);
            begin(ctx, clip)
        },
        marker,
        |_| completed = true,
    );
    if !ctx.locally_owned() || segments.is_empty() {
        return;
    }
    // GU can restore an already running motion without replaying its entry.
    // Respect its native callback in that case too.
    with_state(ctx, |s| {
        let m = &mut s.motion;
        completed |= m.segments_started == segments.len() && m.ended_for.is_some();
        if completed {
            m.segments_started = 0;
        }
    });
    if completed {
        complete(ctx);
    }
}

// A terminal sample can be reported only once. Count the hold from that
// edge and reset it on each begin, including repeated clips.
pub fn after_end(ctx: &MonsterContext<'_>, clip: u16, ticks: i16) -> u32 {
    let ready = with_state(ctx, |s| {
        s.audio.clip == clip
            && s.motion
                .ended_for
                .is_some_and(|t| t >= 2. * f32::from(ticks))
    });
    if ready { 0 } else { u32::MAX - 1 }
}

pub fn begin(ctx: &MonsterContext<'_>, previous: u16, clip: u16) -> f32 {
    let (entry, _) = port::MOTION_BLEND[usize::from(clip)];
    let (_, exit) = port::MOTION_BLEND[usize::from(previous)];
    let action = ctx.current_action();
    let slot = decode(action).map(|v| v.0);
    let approach = if clip == 17 && with_state(ctx, |s| s.motion.approach_position.is_none()) {
        let [fallback, stop, ..] = port::EMD[121].floats;
        let origin = ctx.simulation_position();
        let goal = Target::position(ctx);
        let distance = goal.map_or(fallback, |p| {
            (target::bearing(origin, p).distance - stop).max(0.)
        });
        Some((origin, goal, distance))
    } else {
        None
    };
    with_state(ctx, |s| {
        let motion = &mut s.motion;
        if let Some((origin, goal, distance)) = approach {
            motion.approach_goal = goal;
            motion.approach_distance = distance;
            motion.approach_position = Some(origin);
        }
        motion.previous_sample = 0.;
        motion.second_pivot = previous == 101 && slot == Some(67);
        if clip != 17 || previous != 17 {
            motion.elapsed = 0.;
            motion.approach_ready = false;
        }
        motion.ended_for = None;
    });
    // 81695980 falls back to the previous exit blend. 817315F8 consumes
    // half that many ticks, with one extra tick when blending is enabled.
    let blend = match clip {
        101 | 22 if slot == Some(67) => 0,
        117 | 118 if previous == clip => 8,
        _ if entry == 0 => exit,
        _ => entry,
    };
    if previous == 0 || crate::carries_attack_heading(previous) || blend < 2 {
        0.
    } else {
        2. * f32::from(blend / 2 + 1)
    }
}

// 817333AA is half-open. Integrate the part of the update inside each gate
// so a large scene step ending beyond it cannot apply a whole extra turn.
pub fn steer(ctx: &mut MonsterContext<'_>, clip: u16, frames: f32, speed: f32) {
    let sample = ctx.character().motion_sample();
    let previous = with_state(ctx, |s| {
        s.motion.elapsed += frames;
        core::mem::replace(&mut s.motion.previous_sample, sample)
    });
    let ticks = frames * 0.5;
    let inside = |start: f32, end: f32| {
        if sample > previous {
            ticks * (sample.min(end) - previous.max(start)).max(0.) / (sample - previous)
        } else if (start..end).contains(&sample) {
            ticks
        } else {
            0.
        }
    };
    let heading = Angle::from_units(ctx.yaw());
    if clip == 17 {
        // 81D55DFC and 816A2DDE both read the point at actor +2852.
        // Replaying clip 17 never samples the hunter again.
        let [gate, rate, ..] = port::EMD[121].shorts;
        let position = ctx.simulation_position();
        let (sin, cos) = heading.sin_cos();
        let to = with_state(ctx, |s| {
            let m = &mut s.motion;
            let to = m.approach_goal.map(|goal| target::bearing(position, goal));
            if let Some(last) = m.approach_position.replace(position) {
                m.approach_distance -=
                    (position[0] - last[0]) * sin + (position[2] - last[2]) * cos;
            }
            m.stop_requested |= to.is_none_or(|b| b.distance < port::EMD[121].floats[1])
                || m.approach_distance <= 0.
                || m.elapsed >= 2. * f32::from(port::EMD[17].shorts[0]);
            let gate = f32::from(gate);
            m.approach_ready = previous < gate && sample >= gate && m.stop_requested;
            to
        });
        if ctx.locally_owned()
            && let Some(to) = to
        {
            ctx.set_yaw(heading.step_toward(to.yaw, (f32::from(rate) * ticks) as u16));
        }
        return;
    }
    if !ctx.locally_owned() {
        return;
    }
    if matches!(clip, 117 | 118) {
        // 81D50C24 computes the signed increment once for both passes.
        let [start, end, ..] = port::EMD[117].shorts;
        let rate = with_state(ctx, |s| {
            if s.motion.spin_speed == 0. {
                let count = ((f32::from(end - start) / speed + 0.5) as u16 / 2).max(1);
                s.motion.spin_speed = f32::from(16384 / count);
            }
            s.motion.spin_speed
        });
        let step = (inside(start.into(), end.into()) * rate) as i32;
        ctx.set_yaw(heading.offset(if clip == 117 { -step } else { step }));
        return;
    }
    let to = Target::current(ctx);
    let turn = match clip {
        123 if to.is_some_and(|b| b.distance >= 100.) => {
            let [start, end, rate, _] = port::EMD[123].shorts;
            inside(start.into(), end.into()) * f32::from(rate)
        }
        140 => inside(0., 20.) * 1024.,
        156 => ticks * 256.,
        163 if to.is_some_and(|b| b.distance >= 100. && sector(heading.delta_to(b.yaw)) == 0) => {
            inside(0., port::TRIPLE_AIM.0.into()) * f32::from(port::TRIPLE_AIM.1)
        }
        167 => (inside(180., 240.) + inside(360., 420.)) * 910.,
        _ => 0.,
    };
    let facing = to.map_or(heading, |b| heading.step_toward(b.yaw, turn as u16));
    if heading != facing {
        ctx.set_yaw(facing);
    }
    if clip == 156 {
        // 81D54364 / 81D55B70: extra velocity, independent of the MOT root.
        let (sin, cos) = facing.sin_cos();
        let start = ctx.simulation_position();
        let mut next = start;
        next[0] += 30. * ticks * sin;
        next[2] += 30. * ticks * cos;
        if ctx.terrain_blocks_path(start, next) != Some(true) {
            ctx.set_simulation_position(next);
        }
    }
}
