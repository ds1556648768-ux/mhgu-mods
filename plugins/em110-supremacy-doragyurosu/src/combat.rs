//! FZ 81D5C4E8 clip callbacks, plus the action-entry shells for clips 17 and 54.
use crate::port::*;
use mhgu_sdk::{
    geometry::Angle,
    monster::{
        context::{AttackChannel::Primary, MonsterContext},
        world::WorldAttack,
    },
    particle::Anchor,
    scene::random_u32,
};

pub struct GroundBolt {
    pub(super) contact: Option<u32>,
    row: u16,
    start: [f32; 3],
    position: [f32; 3],
    yaw: Angle,
    age: f32,
    steps: u16,
    arc_16: bool,
    arc_yaw: u16,
}

// First place the sphere at its actual birth point. Subsequent source ticks
// are separate sweeps, including catch-up ticks on a late launch marker.
pub(super) fn move_sphere(
    ctx: &MonsterContext<'_>,
    contact: Option<u32>,
    position: [f32; 3],
    first: bool,
) {
    if let Some(id) = contact
        && (first || !ctx.sustain_world_attack_swept(id, position))
    {
        ctx.sustain_world_attack(id, position);
    }
}

pub(super) fn attack_arc(ctx: &MonsterContext<'_>, clip: u16, frames: f32) {
    let sample = ctx.character().motion_sample();
    let (period, pairs) = match clip {
        119 => (8., 1),
        120 if sample < 46. => (8., 1),
        122 if (164.0..218.0).contains(&sample) => (2., 2),
        _ => return,
    };
    if !ctx.in_active_area()
        || ctx.entering_action()
        || crate::with_state(ctx, |s| s.body_clock % period >= frames)
    {
        return;
    }
    let Some(parent) = ctx.character().particle_parent() else {
        return;
    };
    for _ in 0..pairs {
        // 81D5F9F2 draws two independent groups. The other two call sites use group 4.
        let group = if clip == 122 {
            (unsafe { random_u32() }) as usize % FX_JOINT_GROUPS.len()
        } else {
            4
        };
        let mut points = FX_JOINT_GROUPS[group];
        if group == 3 && ctx.tail_detached() {
            points = &points
                [..points.partition_point(|&(joint, _)| !matches!(joint, JOINT_59 | JOINT_60))];
        }
        if points.is_empty() {
            continue;
        }
        let (joint, offset) = points[unsafe { random_u32() } as usize % points.len()];
        let offset = Some(offset);
        unsafe {
            EFFECTS.emit(
                ATTACK_ARCS[random_u32() as usize % ATTACK_ARCS.len()],
                Anchor::JointAngles {
                    parent,
                    joint,
                    offset,
                    angles: core::array::from_fn(|_| ((random_u32() % 360) * 65536 / 360) as u16),
                },
            );
            EFFECTS.emit(
                FX_COMMON_ARC_GLOW,
                Anchor::JointPose {
                    parent,
                    joint,
                    offset,
                },
            );
        }
    }
}

impl GroundBolt {
    pub fn update(&mut self, ctx: &mut MonsterContext<'_>, frames: f32) -> bool {
        self.age += frames;
        let wide = self.row == ATTACK_SHELL_58.0;
        // Row 58 advances the shell's byte counter twice per update. At 201
        // it retires the shell before the next draw (81E5B48A / 81E5B81C).
        let limit = if wide { 100 } else { 21 };
        let (sin, cos) = self.yaw.sin_cos();
        let mut live = true;
        while self.age >= 2. * f32::from(self.steps) {
            let tick = self.steps;
            if tick == limit {
                live = false;
                break;
            }
            let (x, z) = if wide {
                (0., 125. * f32::from(tick + 1))
            } else {
                // 81E5A476 uses 8276AC34/8276AC84 and divides successive
                // offsets by their tick difference. These are those endpoints.
                let t = f32::from(tick);
                let (x, z) = if tick <= 3 {
                    (0., 500. * t / 3.)
                } else if tick <= 8 {
                    let fraction = (t - 3.) / 5.;
                    (500. * fraction, 500. - 200. * fraction)
                } else {
                    let fraction = (t - 8.) / 12.;
                    (500. + 500. * fraction, 300. + 1500. * fraction)
                };
                let mirror =
                    if [ATTACK_SHELL_3.0, ATTACK_SHELL_5.0, ATTACK_SHELL_7.0].contains(&self.row) {
                        -1.
                    } else {
                        1.
                    };
                (mirror * x, z)
            };
            let mut position = [
                self.start[0] + x * cos + z * sin,
                self.position[1],
                self.start[2] + z * cos - x * sin,
            ];
            let probe = [position[0], position[1] + 500., position[2]];
            let Some(floor) = ctx.character().floor_at(probe) else {
                live = false;
                break;
            };
            if tick != 0 && (floor - self.position[1]).abs() > if wide { 300. } else { 100. } {
                live = false;
                break;
            }
            position[1] = floor;
            move_sphere(ctx, self.contact, position, tick == 0);
            let trail_position = if wide { position } else { self.position };
            self.position = position;
            self.steps += 1;
            if ctx.in_active_area() {
                let jitter = if wide { 100 } else { 400 };
                let random = || (unsafe { random_u32() } % jitter) as f32 - jitter as f32 * 0.5;
                let (dx, dz) = (random(), random());
                let trail = [
                    trail_position[0] + dx,
                    trail_position[1],
                    trail_position[2] + dz,
                ];
                let scale = if wide { 0.5 } else { 1. };
                let mist = BOLT_TRAILS[unsafe { random_u32() } as usize % BOLT_TRAILS.len()];
                unsafe {
                    for (route, yaw) in [(FX_COMMON_2, 0), (mist, random_u32() as u16)] {
                        EFFECTS.emit(
                            route,
                            Anchor::ScaledWorld {
                                position: trail,
                                angles: [0, yaw, 0],
                                scale,
                            },
                        );
                    }
                }
                let (counter, mesh_interval) = if wide { (tick * 2 + 1, 3) } else { (tick, 6) };
                if counter.is_multiple_of(mesh_interval) {
                    self.arc_16 = unsafe { random_u32() } & 1 != 0;
                }
                if !wide && tick.is_multiple_of(6) {
                    self.arc_yaw = unsafe { random_u32() } as u16;
                }
                if self.age < 2. * f32::from(self.steps) {
                    let visual = [position[0] + dx, floor, position[2] + dz];
                    let arcs = if self.arc_16 {
                        FX_COMMON_BOLT_ARC_16
                    } else {
                        FX_COMMON_BOLT_ARC_17
                    };
                    let arc = arcs[usize::from((counter + 1) % 6)];
                    unsafe {
                        EFFECTS.emit(FX_COMMON_BOLT_CORE, Anchor::World(visual, 0));
                        EFFECTS.emit(FX_COMMON_BOLT_GLOW, Anchor::World(visual, 0));
                        EFFECTS.emit(arc, Anchor::World(visual, self.arc_yaw));
                    }
                }
                if wide && tick % 15 == 0 {
                    crate::BASE.play_monster_at(
                        ctx,
                        63 + (unsafe { random_u32() } & 3) as u8,
                        position,
                    );
                }
            }
        }
        if !live && let Some(id) = self.contact {
            ctx.cancel_world_attack(id);
        }
        live
    }
}

// 81D5DB92 skips every third 30 Hz update in [290, 400).
const FAN_MARKERS: [u32; 39] = {
    let mut stamps = [0; 39];
    stamps[0] = 74;
    stamps[1] = 270;
    let mut i = 0;
    while i < 37 {
        stamps[i + 2] = 290 + 2 * (i + i / 2) as u32;
        i += 1;
    }
    stamps
};

pub const fn markers(clip: u16) -> &'static [u32] {
    match clip {
        17 => &[0],
        22 => &[50],
        54 => &[0],
        55 => &[126],
        105 => &[106],
        109 => &[12, 22],
        110 => &[70],
        111 | 112 => &[82],
        113 | 114 => &[72, 80, 86],
        115 => &[72, 76],
        116 => &[60],
        117 | 118 => &[30],
        120 => &[16, 20, 46, 56],
        123 => &[138],
        121 => &[60, 110],
        124 => &[70, 156],
        128 => &[94, 180],
        129 => &[132, 166],
        130 => &[108],
        136 => &[88],
        137 => &[132],
        138 => &[80, 130],
        140 => &[66],
        141 => &[70],
        143 => &[46],
        145..=154 => &[96, 106],
        156 => &[24],
        158 => &[64, 68],
        163 => &[70],
        165 => &[184],
        166 => &FAN_MARKERS,
        167 => &[108, 110, 270, 446],
        168 => &[
            92, 112, 116, 210, 230, 260, 262, 264, 266, 268, 280, 282, 284, 286, 288, 300, 302,
            304, 306, 308,
        ],
        _ => &[],
    }
}

// 81E5A9E0 retires the old clip's body strikes. Independent projectiles
// have their own lifetime and are deliberately left in flight.
pub fn clear_attached(ctx: &MonsterContext<'_>) {
    while let Some(id) = crate::with_state(ctx, |s| s.attacks.attached.pop()) {
        ctx.cancel_world_attack(id);
    }
}

fn attached(ctx: &mut MonsterContext<'_>, row: u16, elapsed: f32) {
    if let Some(id) = ctx.spawn_attached_attack_with_handle(row, elapsed) {
        crate::with_state(ctx, |s| s.attacks.attached.push(id));
    } else {
        // Older GU runtimes only expose MAA1 with a fixed lifetime.
        ctx.spawn_attached_attack(row, elapsed);
    }
}

// 81E5A9E0 writes 99 native ticks to shell 47 until the stop gate.
// The GU channel keeps its original windup and per-hunter hit serial.
pub fn update_charge(ctx: &mut MonsterContext<'_>, previous: u16, clip: u16) {
    if clip == 17 || clip == 121 && ctx.character().motion_sample() < 110. {
        ctx.extend_attack_channel(Primary, 198.);
    } else if matches!(previous, 17 | 121 | 124) && previous != clip {
        ctx.close_attack_channel(Primary);
    }
}

pub fn tick(ctx: &mut MonsterContext<'_>, clip: u16, stamp: u32, frame: f32) {
    let elapsed =
        (frame - stamp as f32).max(0.) / crate::motion_speed(ctx, ctx.current_action(), clip);
    let charged = ctx.current_action() == crate::ActionId::new(3, 131 + 40);
    match (clip, stamp) {
        // 81E5A9E0 modifies +108/+110 in place. Reopening these rows
        // here would reset GU's per-target hit history.
        (17, 0) => ctx.open_attack_channel_scene_clock(Primary, ATTACK_SHELL_47.0, 0, elapsed),
        (121, 60) => ctx.set_attack_channel_hit(Primary, 25, 1),
        (121, 110) => ctx.close_attack_channel(Primary),
        (22, 50) => {
            world(ctx, ATTACK_SHELL_54.0, -1, 0.0, 0, elapsed);
        }
        (54, 0) => {
            world(ctx, ATTACK_SHELL_77.0, -1, 0.0, 0, elapsed);
        }
        (55, 126) => {
            attached(ctx, ATTACK_SHELL_21.0, elapsed);
        }
        (105, 106) => {
            attached(ctx, ATTACK_SHELL_22.0, elapsed);
        }
        (110, 70) => crate::ball::Ball::launch(ctx, elapsed),
        (111, 82) => {
            attached(ctx, ATTACK_SHELL_37.0, elapsed);
            attached(ctx, ATTACK_SHELL_52.0, elapsed);
        }
        (112, 82) => {
            attached(ctx, ATTACK_SHELL_38.0, elapsed);
            attached(ctx, ATTACK_SHELL_53.0, elapsed);
        }
        (113 | 114, 72) => {
            world(ctx, ATTACK_SHELL_55.0, -1, 0.0, 0, elapsed);
        }
        (113 | 114, 80) => {
            attached(ctx, ATTACK_SHELL_42.0, elapsed);
        }
        (113, 86) => {
            world(ctx, ATTACK_SHELL_2.0, JOINT_13, 0., 0, elapsed);
            world(ctx, ATTACK_SHELL_3.0, JOINT_13, 0., 0, elapsed);
        }
        (114, 86) => {
            world(ctx, ATTACK_SHELL_4.0, JOINT_23, 0.0, 0, elapsed);
            world(ctx, ATTACK_SHELL_5.0, JOINT_23, 0.0, 0, elapsed);
        }
        (115, 72) => {
            attached(ctx, ATTACK_SHELL_44.0, elapsed);
            world(ctx, ATTACK_SHELL_55.0, -1, 0.0, 0, elapsed);
        }
        (115, 76) => {
            world(ctx, ATTACK_SHELL_6.0, JOINT_60, 500.0, 0, elapsed);
            world(ctx, ATTACK_SHELL_7.0, JOINT_60, 500.0, 0, elapsed);
        }
        (116, 60) => {
            attached(ctx, ATTACK_SHELL_29.0, elapsed);
        }
        (117 | 118, 30) => {
            attached(ctx, ATTACK_SHELL_30.0, elapsed);
        }
        (120, 16) if charged => {
            crate::BASE.play_monster(ctx, 60);
            if let Some(head) = ctx.character().joint_position(JOINT_51 as u16) {
                crate::BASE.play_monster_at(ctx, 67, head);
            }
        }
        (120, 20) if charged => crate::BASE.play_monster(ctx, 57),
        (120, 46) if !charged => {
            attached(ctx, ATTACK_SHELL_31.0, elapsed);
        }
        // 81D57A0E is called from three clip handlers with different s0.
        (109, 12 | 22) | (145..=154, 96 | 106) | (120, 46 | 56) if clip != 120 || charged => {
            let (awake, second) =
                crate::with_state(ctx, |s| (s.synced.awake, s.motion.second_pivot));
            if matches!(stamp, 12 | 46 | 96) {
                if !awake {
                    crate::discharge::begin(ctx, elapsed);
                } else if ctx.in_active_area() {
                    let scale = if second { 2. } else { 1. };
                    unsafe {
                        EFFECTS.emit(
                            FX_164_2,
                            Anchor::ScaledWorld {
                                position: ctx.simulation_position(),
                                angles: [0, ctx.yaw(), 0],
                                scale,
                            },
                        )
                    };
                }
            } else {
                let row = if !awake {
                    ATTACK_SHELL_27
                } else if second {
                    ATTACK_SHELL_88
                } else {
                    ATTACK_SHELL_84
                };
                world(ctx, row.0, -1, 0., 0, elapsed);
            }
        }
        (156, 24) | (163, 70) | (168, 210) => crate::lightning::Beam::start(ctx, clip, elapsed),
        (123, 138) => {
            attached(ctx, ATTACK_SHELL_60.0, elapsed);
            world(ctx, ATTACK_SHELL_67.0, -1, 0.0, 0, elapsed);
        }
        (124, 70) => ctx.open_attack_channel_scene_clock(Primary, ATTACK_SHELL_61.0, 0, elapsed),
        (124, 156) => ctx.set_attack_channel_hit(Primary, 35, 1),
        (128, 94) => {
            attached(ctx, ATTACK_SHELL_62.0, elapsed);
        }
        (128, 180) => {
            attached(ctx, ATTACK_SHELL_63.0, elapsed);
        }
        (129, 132) => {
            attached(ctx, ATTACK_SHELL_59.0, elapsed);
        }
        (129, 166) => {
            world(ctx, ATTACK_SHELL_58.0, JOINT_13, 0.0, 32768, elapsed);
            world(ctx, ATTACK_SHELL_58.0, JOINT_13, 0.0, 23666, elapsed);
            world(ctx, ATTACK_SHELL_58.0, JOINT_13, 0.0, 41870, elapsed);
            world(ctx, ATTACK_SHELL_58.0, JOINT_13, 0.0, 0, elapsed);
            world(ctx, ATTACK_SHELL_58.0, JOINT_13, 0.0, 9102, elapsed);
            world(ctx, ATTACK_SHELL_58.0, JOINT_13, 0.0, 56435, elapsed);
        }
        (130, 108) => {
            attached(ctx, ATTACK_SHELL_72.0, elapsed);
        }
        (136, 88) => {
            world(ctx, ATTACK_SHELL_58.0, JOINT_13, 100.0, 50973, elapsed);
            world(ctx, ATTACK_SHELL_58.0, JOINT_13, 100.0, 56435, elapsed);
            world(ctx, ATTACK_SHELL_58.0, JOINT_13, 100.0, 60076, elapsed);
            world(ctx, ATTACK_SHELL_58.0, JOINT_23, 100.0, 14564, elapsed);
            world(ctx, ATTACK_SHELL_58.0, JOINT_23, 100.0, 9102, elapsed);
            world(ctx, ATTACK_SHELL_58.0, JOINT_23, 100.0, 5461, elapsed);
        }
        (137, 132) => {
            attached(ctx, ATTACK_SHELL_74.0, elapsed);
        }
        (138, 80) => {
            attached(ctx, ATTACK_SHELL_75.0, elapsed);
        }
        (138, 130) => {
            attached(ctx, ATTACK_SHELL_76.0, elapsed);
        }
        (140, 66) => {
            world(ctx, ATTACK_SHELL_28.0, -1, 0.0, 0, elapsed);
            world(ctx, ATTACK_SHELL_57.0, -1, 0.0, 0, elapsed);
        }
        (141, 70) => {
            attached(ctx, ATTACK_SHELL_24.0, elapsed);
        }
        (143, 46) => {
            attached(ctx, ATTACK_SHELL_26.0, elapsed);
        }
        (158, 64) if ctx.in_active_area() => {
            if let Some(position) = ctx.character().joint_position(JOINT_54 as u16) {
                unsafe { EFFECTS.emit(FX_142_22, Anchor::World(position, ctx.yaw())) };
            }
        }
        (158, 68) => {
            attached(ctx, ATTACK_SHELL_35.0, elapsed);
        }
        (165, 184) => {
            world(ctx, ATTACK_SHELL_84.0, -1, 0.0, 0, elapsed);
        }
        (166, 74) => {
            attached(ctx, ATTACK_SHELL_78.0, elapsed);
        }
        (166, 270) => {
            attached(ctx, ATTACK_SHELL_80.0, elapsed);
        }
        (166, 290..400) => {
            if stamp == 290 {
                let position = ctx.world_offset([0., 0., 1000.]);
                ctx.world_attack_at(ATTACK_SHELL_79.0, position, 1., 0., elapsed);
            }
            crate::lightning::fan(ctx, stamp, elapsed);
        }
        (167, 110) => {
            attached(ctx, ATTACK_SHELL_78.0, elapsed);
        }
        (167, 108 | 270 | 446) => {
            let pair = match stamp {
                108 => [ATTACK_SHELL_81, ATTACK_SHELL_85],
                270 => [ATTACK_SHELL_82, ATTACK_SHELL_86],
                _ => [ATTACK_SHELL_83, ATTACK_SHELL_87],
            };
            for (row, _) in pair {
                attached(ctx, row, elapsed);
            }
            wing_arcs(ctx);
        }
        (168, 92 | 112) if ctx.in_active_area() => {
            for joint in [JOINT_12, JOINT_22] {
                if let Some(position) = ctx.character().joint_position(joint as u16) {
                    crate::storm::dust(ctx, at_floor(ctx, position), elapsed);
                }
            }
        }
        (168, 116) => crate::storm::Orb::launch(ctx, elapsed),
        (168, 230) => crate::storm::Orb::finish(ctx),
        (168, 260..=308) => {
            if stamp == 280 {
                ctx.spawn_world_attack(&WorldAttack {
                    row: ATTACK_STORM_LANE.0,
                    position: ctx.simulation_position(),
                    yaw: ctx.yaw(),
                    scale: 1.,
                    delay: 0.,
                    elapsed,
                    damage_flags: 0,
                });
            }
            if !ctx.in_active_area() {
                return;
            }
            let distance = 1000. + ((stamp - 260) % 20 / 2) as f32 * 700.;
            let mut position = at_floor(ctx, ctx.world_offset([0., 0., distance]));
            position[1] += 2000.;
            unsafe { EFFECTS.emit(FX_164_12, Anchor::World(position, ctx.yaw())) };
        }
        _ => {}
    }
}

pub(super) fn at_floor(ctx: &MonsterContext<'_>, mut position: [f32; 3]) -> [f32; 3] {
    if let Some(y) = ctx
        .character()
        .floor_at([position[0], position[1] + 500., position[2]])
    {
        position[1] = y;
    }
    position
}

fn wing_arcs(ctx: &MonsterContext<'_>) {
    if !ctx.in_active_area() {
        return;
    }
    let Some(parent) = ctx.character().particle_parent() else {
        return;
    };
    for &(joint, offset) in FX_JOINT_GROUPS[5].iter().chain(FX_JOINT_GROUPS[6]) {
        let anchor = Anchor::JointPose {
            parent,
            joint,
            offset: Some(offset),
        };
        unsafe {
            EFFECTS.emit(
                ATTACK_ARCS[random_u32() as usize % ATTACK_ARCS.len()],
                anchor,
            );
            EFFECTS.emit(FX_COMMON_ARC_GLOW, anchor);
        }
    }
}

fn world(ctx: &mut MonsterContext<'_>, row: u16, joint: i16, height: f32, yaw: u16, elapsed: f32) {
    let mut position = u16::try_from(joint)
        .ok()
        .and_then(|joint| ctx.character().joint_position(joint))
        .unwrap_or_else(|| ctx.simulation_position());
    position[1] += height;
    let heading = Angle::from_units(ctx.yaw()).offset(i32::from(yaw));
    let travel = if row == ATTACK_SHELL_2.0 || row == ATTACK_SHELL_3.0 {
        Some(heading.offset(16384))
    } else if row == ATTACK_SHELL_4.0 || row == ATTACK_SHELL_5.0 {
        Some(heading.offset(-16384))
    } else if row == ATTACK_SHELL_6.0 || row == ATTACK_SHELL_7.0 {
        Some(heading.offset(32768))
    } else if row == ATTACK_SHELL_58.0 {
        Some(heading)
    } else {
        None
    };
    if travel.is_some() && !ctx.in_active_area() {
        return;
    }
    let contact = ctx.spawn_world_attack(&WorldAttack {
        row,
        yaw: heading.units(),
        position,
        scale: 1.,
        delay: 0.,
        elapsed: if travel.is_some() { 0. } else { elapsed },
        damage_flags: 0,
    });
    if let Some(yaw) = travel {
        let mut bolt = GroundBolt {
            contact,
            row,
            start: position,
            position,
            yaw,
            age: 0.,
            steps: 0,
            arc_16: false,
            arc_yaw: 0,
        };
        if bolt.update(ctx, elapsed) {
            crate::with_state(ctx, |s| s.attacks.ground_bolts.push(bolt));
        }
    }
}
