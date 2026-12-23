//! Rage discharges in 81D5C5C4, independent of the awakened root aura.
use crate::{AUDIO, port::*, with_state};
use mhgu_sdk::{monster::context::MonsterContext, particle::Anchor, scene::random_u32};

// 826EEF5C. The two emissions draw independent rows and use different columns.
const POINTS: [([i16; 2], [f32; 3]); 10] = [
    ([JOINT_2, JOINT_57], [0.; 3]),
    ([JOINT_6, JOINT_50], [50., 0., 0.]),
    ([JOINT_10, JOINT_50], [-50., 0., 0.]),
    ([JOINT_14, JOINT_45], [0., 100., -100.]),
    ([JOINT_18, JOINT_3], [0., 100., -100.]),
    ([JOINT_22, JOINT_47], [0., 100., -100.]),
    ([JOINT_26, JOINT_59], [0.; 3]),
    ([JOINT_30, JOINT_46], [0., 100., -100.]),
    ([JOINT_34, JOINT_58], [0.; 3]),
    ([JOINT_38, JOINT_60], [0.; 3]),
];

pub(super) fn tick(ctx: &MonsterContext<'_>, frames: f32, enraged: bool) {
    let (before, period) = with_state(ctx, |s| {
        let before = s.body_clock;
        s.body_clock = (before + frames) % 131072.;
        let period = if s.synced.awake {
            10 - s.synced.charge / 15
        } else {
            10
        };
        (before, 2. * f32::from(period))
    });
    if !enraged || !ctx.in_active_area() {
        return;
    }
    let crosses = |period| before % period + frames >= period;
    if crosses(150.) {
        AUDIO.inherited_extra(ctx, 11);
    }
    if !crosses(period) {
        return;
    }
    let Some(parent) = ctx.character().particle_parent() else {
        return;
    };
    for column in 0..2 {
        let (joints, offset) = POINTS[unsafe { random_u32() } as usize % POINTS.len()];
        let joint = joints[column];
        if ctx.tail_detached() && matches!(joint, JOINT_59 | JOINT_60) {
            continue;
        }
        unsafe {
            EFFECTS.emit(
                FX_164_0,
                Anchor::JointPose {
                    parent,
                    joint,
                    offset: Some(offset),
                },
            );
        }
    }
}
