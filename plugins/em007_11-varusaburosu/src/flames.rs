//! 81AC2274, 81AC3D08 and 81AB9CE0. The two horns, back and tail have
//! separate particle owners. Their lifetimes cross ordinary clip changes.
use crate::{BASE, MonsterContext, particle::*, port::*, with_state};
use mhgu_sdk::particle::Anchor;

type Point = [f32; 3];

// 81DF087C position callback for SDT 109, and 81DF0BB6 for SDT 113/114.
// One pair per line, with opposite local X offsets.
// 81DF0E5C multiplies glow size by 0.6/1/1.5 before parent scaling.
const GLOW: [(i16, Point, f32); 6] = [
    (34, [62., -20., 255.], 0.6),
    (34, [62., -40., 330.], 0.6),
    (3, [53., 190., -72.], 1.),
    (3, [112., 118., -17.], 1.),
    (44, [120., -12., -228.], 1.5),
    (44, [170., -12., -228.], 1.5),
];
const SPARKS: [(i16, Point); 4] = [
    (34, [80., -23., 296.]),
    (3, [91., 193., -63.]),
    (44, [117., 67., -225.]),
    (44, [117., -70., -225.]),
];
// 81DEF0C4 selects one of 17 attachments for the cooled shell (SDT 3).
const SMOKE: [(i16, Point); 17] = [
    (3, [-74., 144., -35.]),
    (3, [74., 144., -35.]),
    (3, [-98., 111., -7.]),
    (3, [98., 111., -7.]),
    (3, [-35., 170., -51.]),
    (3, [35., 170., -51.]),
    (34, [-80., -10., 253.]),
    (34, [80., -10., 253.]),
    (44, [101., -54., -263.]),
    (44, [104., 33., -159.]),
    (44, [104., 33., -159.]),
    (44, [-104., 33., -159.]),
    (44, [108., 44., -264.]),
    (44, [-108., 44., -264.]),
    (44, [102., -61., -162.]),
    (44, [-102., -61., -162.]),
    (44, [-101., -54., -263.]),
];

fn intact(joint: i16, x: f32, horns: u8, cut: bool) -> bool {
    match joint {
        34 if x < 0. => horns == 0,
        34 if x > 0. => horns < 2,
        43 | 44 => !cut,
        _ => true,
    }
}

fn plume(ctx: &MonsterContext<'_>, route: usize) {
    let horns = ctx.part_break_state(6);
    let cut = ctx.tail_detached();
    let at = |joint: u16, offset| {
        if let Some(pos) = joint_world_offset(ctx, joint, offset) {
            emit_world(ctx, route, pos, 0);
        }
    };
    for (joint, p) in [
        (34, [100., 0., 250.]),
        (3, [80., 150., -40.]),
        (43, [100., 80., -140.]),
        (43, [100., 90., -140.]),
    ] {
        for x in [p[0], -p[0]] {
            if intact(joint, x, horns, cut) {
                at(joint as u16, [x, p[1], p[2]]);
            }
        }
    }
    for joint in [
        11, 6, 5, 29, 31, 34, 13, 17, 18, 20, 23, 24, 26, 40, 41, 42, 44,
    ] {
        if intact(joint, 0., horns, cut) {
            at(joint as u16, [0.; 3]);
        }
    }
}

#[derive(Default)]
pub struct Flames {
    layer: Option<(u8, u8)>,
    roots: [Option<Effect>; 4],
    glow: [Option<Effect>; 12],
    spark_timer: f32,
    sound_timer: f32,
    smoke_index: usize,
}

impl Flames {
    pub fn tick(&mut self, ctx: &MonsterContext<'_>, frames: f32) {
        let (phase, age, cycles, hidden) = with_state(ctx, |s| {
            (
                s.synced.heat,
                s.synced.age,
                s.synced.cycles,
                s.motion.hidden,
            )
        });
        if hidden || !ctx.in_active_area() {
            *self = Self::default();
            return;
        }
        // 81DF2E02 -> 81DF56BA -> 81DF57DE use thirds of the normal
        // EMD clock even when the hunt applies a shorter feeding timer.
        let third = (EMD[36].shorts[0] as f32 - 1800. * f32::from(cycles)).max(3600.) / 3.;
        let stage = if phase != 1 {
            0
        } else if age > 2. * third {
            2
        } else if age > third {
            1
        } else {
            0
        };
        let old = self.layer.replace((phase, stage));
        if old != self.layer {
            self.roots = Default::default();
            if old.map(|v| v.0) != Some(phase) {
                self.glow = Default::default();
                if phase != 2 && old.is_some() {
                    emit_world(ctx, FX_1142_23, ctx.simulation_position(), 0);
                    plume(ctx, FX_1142_24);
                    BASE.play_monster_at(ctx, 68, ctx.simulation_position());
                }
            }
        }
        self.sound_timer -= frames;
        if self.sound_timer <= 0. {
            self.sound_timer = 120.;
            BASE.play_monster_at(
                ctx,
                65 + phase,
                ctx.character()
                    .joint_position(2)
                    .unwrap_or(ctx.simulation_position()),
            );
        }
        let horns = ctx.part_break_state(6);
        let cut = ctx.tail_detached();
        self.spark_timer -= frames;
        if phase == 0 {
            if self.spark_timer <= 0. {
                self.spark_timer = 14.;
                // Cycle through the cold smoke anchors without consuming
                // the monster controller's action-selection RNG.
                let (joint, p) = SMOKE[self.smoke_index];
                self.smoke_index = (self.smoke_index + 7) % SMOKE.len();
                if intact(joint, p[0], horns, cut) {
                    emit_joint(ctx, FX_1142_18, joint, Some(p));
                }
            }
            return;
        }
        let Some(parent) = ctx.character().particle_parent() else {
            return;
        };
        let routes = match (phase, stage) {
            (2, _) => [FX_1142_10, FX_1142_11, FX_1142_12, FX_1142_13],
            (1, 2) => [FX_1142_32, FX_1142_33, FX_1142_34, FX_1142_35],
            (1, 1) => [FX_1142_28, FX_1142_29, FX_1142_30, FX_1142_31],
            _ => [FX_1142_14, FX_1142_15, FX_1142_16, FX_1142_17],
        };
        for (i, (joint, x)) in [(34, 1.), (34, -1.), (3, 0.), (44, 0.)]
            .into_iter()
            .enumerate()
        {
            let unit = &mut self.roots[i];
            if !intact(joint, x, horns, cut) {
                *unit = None;
            } else if unit.as_ref().is_none_or(|v| !v.is_alive()) {
                // 81DEEF3A takes the current joint basis every tick. The
                // flame meshes already include the horn/back/tail offsets.
                *unit = Effect::new(
                    routes[i],
                    Anchor::JointPose {
                        parent,
                        joint,
                        offset: None,
                    },
                );
            }
        }
        for (i, unit) in self.glow.iter_mut().enumerate() {
            let (joint, mut p, scale) = GLOW[i / 2];
            if i % 2 != 0 {
                p[0] = -p[0];
            }
            if !intact(joint, p[0], horns, cut) {
                *unit = None;
            } else if unit.as_ref().is_none_or(|v| !v.is_alive()) {
                *unit = Effect::new(
                    FX_1142_27,
                    Anchor::ScaledJoint {
                        parent,
                        joint,
                        offset: Some(p),
                        scale,
                    },
                );
            }
        }
        if self.spark_timer <= 0. {
            self.spark_timer = 10.;
            let route = if phase == 2 { FX_1142_36 } else { FX_1142_37 };
            for (joint, p) in SPARKS {
                for x in [p[0], -p[0]] {
                    if intact(joint, x, horns, cut) {
                        emit_joint(ctx, route, joint, Some([x, p[1], p[2]]));
                    }
                }
            }
        }
    }
}

pub fn emerge(ctx: &MonsterContext<'_>, previous: f32, now: f32) {
    if !ctx.in_active_area() {
        return;
    }
    for t in (0..=60).step_by(10) {
        if previous < t as f32 && now >= t as f32 {
            plume(ctx, FX_1142_25);
            BASE.play_monster_at(
                ctx,
                69,
                ctx.character()
                    .joint_position(2)
                    .unwrap_or(ctx.simulation_position()),
            );
        }
    }
}
