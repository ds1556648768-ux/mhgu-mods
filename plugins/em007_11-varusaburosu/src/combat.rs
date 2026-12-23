//! 81ABEEEE emits SDT contacts on crossing a source sample. Do this
//! before handing the animation to the next clip so a skipped cut is safe.
use crate::{BASE, MonsterContext, particle::*, port::*, with_state};
use alloc::vec::Vec;
use mhfz_sdk::effects::ChildClock;
use mhgu_sdk::{
    geometry::{Angle, Bearing},
    hunter::party::Roster,
    monster::world::WorldAttack,
    particle::Anchor,
    stage::trace_segment,
};

#[rustfmt::skip]
fn markers(clip:u16)->&'static [(u16,u16)]{
    match clip {
        3 => &[(2, 18), (50, 19), (120, 20)],
        5 => &[(2, 21), (30, 22)],
        6 => &[(2, 24), (30, 23)],
        7 => &[(2, 26), (18, 25)],
        8 => &[(2, 27), (18, 28)],
        10 => &[(2, 30), (42, 29), (74, 30)],
        17 => &[(106, 7)],
        19 => &[(2, 31)],
        36 => &[(46, 6), (50, 5)],
        38 => &[(148, 32)],
        42 => &[(30, 17)],
        51 => &[(2, 33), (56, 34), (168, 33)],
        54 => &[(102, 35)],
        100 => &[(10, 8)],
        106 => &[(48, 9)],
        107 => &[(50, 10)],
        108 => &[(46, 11), (94, 12)],
        109 => &[(54, 13)],
        111 => &[(112, 94), (116, 14)],
        118 => &[(58, 97), (62, 15), (122, 16)],
        123 => &[(206, 36), (206, 37), (216, 104), (220, 92), (264, 38), (304, 38), (344, 38), (384, 38)],
        124 => &[(56, 52), (60, 117), (80, 117), (100, 117), (104, 93), (120, 117), (210, 53), (218, 4), (218, 54), (218, 55)],
        125 => &[(34, 56), (110, 57), (114, 58), (124, 39), (124, 103), (190, 40), (234, 59)],
        126 => &[(34, 56), (110, 60), (114, 58), (124, 39), (124, 103), (190, 40), (234, 59)],
        127 => &[(48, 61), (54, 41), (58, 41), (62, 41), (66, 41), (70, 41), (74, 41), (78, 41), (82, 41), (86, 41), (90, 41)],
        128 => &[(4, 41), (8, 41), (12, 41), (16, 41), (20, 41), (24, 41), (28, 41), (32, 41), (36, 41), (40, 41), (44, 41), (48, 41)],
        129 => &[(4, 41), (8, 41), (12, 41), (16, 41), (18, 107), (20, 41), (24, 41), (28, 41), (32, 41), (36, 41), (40, 41), (44, 41), (48, 41), (52, 41)],
        130 => &[(2, 104)],
        131 => &[(100, 102), (120, 88)],
        132 => &[(2, 88), (22, 88), (42, 88)],
        133 => &[(146, 62), (150, 63), (154, 42), (158, 106), (320, 96)],
        134 => &[(192, 64), (200, 99), (200, 100), (200, 101), (204, 65), (260, 44)],
        135 => &[(54, 66), (68, 104), (126, 45)],
        136 => &[(2, 47), (2, 67), (12, 104), (168, 68)],
        137 => &[(98, 69), (98, 70), (106, 71), (110, 87), (110, 103)],
        139 => &[(64, 75), (64, 76), (78, 77), (80, 80), (80, 103)],
        140 => &[(60, 78), (60, 79)],
        141 => &[(118, 81), (150, 82), (154, 48), (154, 106), (248, 83)],
        142 => &[(118, 81), (150, 82), (154, 48), (154, 106), (248, 83)],
        143 => &[(46, 116), (60, 117), (62, 119), (80, 117), (100, 117), (120, 117), (140, 117), (150, 49), (154, 118), (160, 117), (232, 116), (240, 117), (248, 120), (260, 117), (270, 49), (272, 118), (280, 117)],
        144 => &[(132, 13)],
        145 => &[(106, 7)],
        149 => &[(68, 73), (72, 72), (90, 74), (94, 87), (94, 103)],
        _=>&[],
    }
}

type Point = [f32; 3];
#[derive(Default)]
pub struct Combat {
    pub cursor: f32,
    attached: Vec<(u32, f32)>,
    tail_effects: Vec<(Effect, f32)>,
    shells: Vec<Shell>,
    flames: crate::flames::Flames,
    pending: Vec<u32>,
}

struct Shell {
    id: u16,
    pos: Point,
    velocity: Point,
    origin: Point,
    scale: f32,
    target: Option<u8>,
    landed: bool,
    gravity: f32,
    contact: Option<u32>,
    effect: Option<Effect>,
    fx: usize,
    age: f32,
    life: f32,
    vent_start: f32,
    yaw: u16,
    children: ChildClock,
}

pub fn interrupt(ctx: &MonsterContext<'_>, dead: bool) {
    drop(with_state(ctx, |s| {
        core::mem::take(&mut s.combat.tail_effects)
    }));
    let (attached, shells) = with_state(ctx, |s| {
        (
            core::mem::take(&mut s.combat.attached),
            core::mem::take(&mut s.combat.shells),
        )
    });
    for (handle, _) in attached {
        ctx.cancel_world_attack(handle);
    }
    if dead {
        drop(with_state(ctx, |s| core::mem::take(&mut s.combat.flames)));
        for id in with_state(ctx, |s| core::mem::take(&mut s.combat.pending)) {
            ctx.cancel_world_attack(id);
        }
    }
    for shell in shells {
        if dead || matches!(shell.id, 36 | 37 | 39 | 92 | 93) {
            if let Some(id) = shell.contact {
                ctx.cancel_world_attack(id);
            }
        } else {
            with_state(ctx, |s| s.combat.shells.push(shell));
        }
    }
}

fn point(ctx: &MonsterContext<'_>, joint: u16) -> Point {
    ctx.character()
        .joint_position(joint)
        .unwrap_or_else(|| ctx.simulation_position())
}

fn tail_effect(ctx: &MonsterContext<'_>, joint: i16, z: f32, remaining: f32) {
    if ctx.tail_detached() || !ctx.in_active_area() {
        return;
    }
    let Some(parent) = ctx.character().particle_parent() else {
        return;
    };
    let anchor = Anchor::JointPose {
        parent,
        joint,
        offset: Some([0., 0., z]),
    };
    if let Some(fx) = Effect::new(FX_1140_22, anchor) {
        with_state(ctx, |s| s.combat.tail_effects.push((fx, remaining)));
    }
}

// 81ABDFFE/81ABD178/81ABD126 issue two SDT 115 instances at clip
// entry, outside the frame dispatcher. 81DF0688 cases 3 and 4 use
// joint 44 with local Z offsets. 81DF2C70 adds 10 to 99+99 samples.
pub fn spinning_tail(ctx: &MonsterContext<'_>) {
    for z in [-150., -300.] {
        tail_effect(ctx, 44, z, 208.);
    }
}

#[derive(Default)]
struct Launch {
    velocity: Point,
    gravity: f32,
    target: Option<u8>,
    elapsed: f32,
}

// Radii set by the SDT initializers at 8271B2D8[row]. The unscaled
// world sphere is 100 except for the 500-unit breath projectile (44).
fn shell(ctx: &mut MonsterContext<'_>, id: u16, pos: Point, yaw: u16, launch: Launch) {
    let Launch {
        velocity,
        gravity,
        target,
        elapsed,
    } = launch;
    let (scale, route, life) = match id {
        4 => (1., FX_1142_3, 104.),
        36 => (0., FX_1140_3, 180.),
        37 => (0., FX_1140_1, 180.),
        38 => (2.2, FX_1140_0, 162.),
        39 => (4., FX_1140_16, 100.),
        40 => (8.4, FX_1140_17, 60.),
        41 => (1.6, FX_1140_10, 400.),
        42 => (9., FX_1141_0, 40.),
        43 => (3., FX_1141_2, 530.),
        44 => (1., FX_1140_7, 204.),
        45 => (0., usize::MAX, 104.),
        46 => (0., FX_1141_5, 250.),
        47 => (7., FX_1141_10, 40.),
        48 => (12., FX_1141_8, 40.),
        // 81DF1B08 removes 0..19 frames from each mine. Index the
        // action seed by the authored angle, independently of visual RNG.
        49 => (
            1.,
            FX_1142_7,
            802. - (ctx.action_roll(0x490000 + u32::from(yaw.wrapping_sub(ctx.yaw()))) % 20) as f32,
        ),
        50 => (2., FX_1140_18, 40.),
        51 => (1., FX_1142_2, 40.),
        54 => (6., FX_1142_1, 40.),
        80 => (7., FX_1141_7, 40.),
        85 => (6., usize::MAX, 30.),
        87 => (6., FX_1141_7, 40.),
        88 => (0., FX_1141_13, 42.),
        92 => (6., FX_1140_19, 174.),
        93 => (0., FX_1142_0, 114.),
        94 => (10., FX_1141_15, 50.),
        96 => (0., usize::MAX, 32.),
        98 => (8., FX_1140_21, 50.),
        103 => (10., usize::MAX, 20.),
        104 => (10.5, usize::MAX, 30.),
        106 => (15., usize::MAX, 20.),
        108 => (2., FX_1140_20, 34.),
        117 => (0., FX_1141_13, 36.),
        _ => return,
    };
    let (row, len) = strike(id);
    // SDT 43 loads 30 frames as 15 ticks (8183F4DE), then 81EC6EC2
    // divides by the owner's speed, truncating to a whole tick. Freeze
    // that delay when the crack opens, even if the next action changes speed.
    let vent_start = if id == 43 {
        let speed = with_state(ctx, |s| s.motion.speed).max(1.);
        2. * (15. * (1. / speed)) as u16 as f32
    } else {
        0.
    };
    // These are SDT initializers in 8271B2D8, independent of MOT sounds.
    match id {
        88 => BASE.play_monster_at(ctx, 25, pos), // 81DF2162
        98 => BASE.play_monster_at(ctx, 64, pos), // 81DF2536
        _ => {}
    }
    let contact = if scale > 0. && len > 0 {
        let pitch = if id == 44 {
            let horizontal = Bearing::between_xz((0., 0.), (velocity[0], velocity[2])).distance;
            Bearing::between_xz((0., 0.), (-velocity[1], horizontal))
                .yaw
                .units()
        } else {
            0
        };
        ctx.spawn_world_attack_with_pitch(
            &WorldAttack {
                row,
                position: pos,
                yaw,
                scale: scale * shell_scale((row, len)),
                delay: 0.,
                elapsed: elapsed + if id == 43 { 30. - vent_start } else { 0. },
                damage_flags: 0,
            },
            pitch,
        )
    } else {
        None
    };
    let effect = if route == usize::MAX || !ctx.in_active_area() {
        None
    } else if matches!(id, 4 | 36 | 37 | 39 | 41 | 43 | 44 | 46 | 49 | 93) {
        Effect::new(route, Anchor::World(pos, yaw))
    } else {
        emit_world(ctx, route, pos, yaw);
        None
    };
    with_state(ctx, |s| {
        s.combat.shells.push(Shell {
            id,
            pos,
            velocity,
            gravity,
            origin: pos,
            scale,
            target,
            landed: false,
            contact,
            effect,
            fx: route,
            age: elapsed,
            life,
            vent_start,
            yaw,
            children: ChildClock::default(),
        })
    });
}

pub(crate) fn burst(ctx: &mut MonsterContext<'_>, id: u16, pos: Point) {
    shell(ctx, id, pos, ctx.yaw(), Launch::default());
}

pub(crate) fn seed_attack(ctx: &mut MonsterContext<'_>, pos: Point, elapsed: f32) {
    shell(
        ctx,
        85,
        pos,
        ctx.yaw(),
        Launch {
            elapsed,
            ..Launch::default()
        },
    );
}

fn event(ctx: &mut MonsterContext<'_>, clip: u16, frame: u16, id: u16) {
    if matches!(id,5..=35|52..=53|55..=79|81..=83|97|102|107|110|116|118..=120) {
        let (row, ticks) = strike(id);
        if let Some(handle) = ctx.spawn_attached_attack_with_handle(row, 0.) {
            with_state(ctx, |s| {
                let end = ((ticks as f32 / s.motion.speed) as u32).saturating_sub(2);
                s.combat.attached.push((handle, 2. * (end + 1) as f32));
            });
        }
        return;
    }
    let yaw = ctx.yaw();
    let origin = ctx.simulation_position();
    let ground = |joint| ground_point(ctx, point(ctx, joint), 300.);
    let root = ground(0);
    let floor = ground(35);
    match id {
        4 | 49 => {
            // 81DF11E0/81DF1B08 alternate both halves of EMD 0..9,20..24,27..31.
            let launches = match (id, frame) {
                (4, _) => &LAUNCHES[..20],
                (_, 150) => &LAUNCHES[20..30],
                _ => &LAUNCHES[30..],
            };
            let source = if id == 4 {
                offset(point(ctx, 0), yaw, [0., 500., 600.])
            } else {
                ground(39)
            };
            for &[speed, gravity, pitch, angle] in launches {
                let direction = yaw.wrapping_add(deg_to_u16(angle));
                let (sin, cos) = Angle::from_units(deg_to_u16(pitch)).sin_cos();
                let mut velocity = forward_vec(direction, speed * cos);
                velocity[1] = -sin * speed;
                shell(
                    ctx,
                    id,
                    source,
                    direction,
                    Launch {
                        velocity,
                        gravity,
                        ..Launch::default()
                    },
                );
            }
        }
        44 => {
            if ctx.tail_detached() {
                return;
            }
            let Some(target) = ctx.primary_target_position() else {
                return;
            };
            let source =
                joint_world_offset(ctx, 43, [0., 0., 100.]).unwrap_or_else(|| point(ctx, 43));
            let delta = [
                target[0] - source[0],
                target[1] + 100. - source[1],
                target[2] - source[2],
            ];
            let aim = Bearing::between_xz((0., 0.), (delta[0], delta[2]));
            let distance = Bearing::between_xz((0., 0.), (aim.distance, delta[1]))
                .distance
                .max(1.);
            shell(
                ctx,
                id,
                source,
                aim.yaw.units(),
                Launch {
                    velocity: delta.map(|v| v * 200. / distance),
                    ..Launch::default()
                },
            );
        }
        45 => {
            let primary = ctx.primary_hunter();
            for (i, pos) in ctx.hunters_in_area().into_iter().enumerate() {
                if primary != Some(i as u8)
                    && let Some(pos) = pos
                    && distance_sq(origin, pos) <= EMD[35].floats[0] * EMD[35].floats[0]
                {
                    shell(
                        ctx,
                        45,
                        ground_point(ctx, pos, 300.),
                        yaw,
                        Launch {
                            target: Some(i as u8),
                            ..Launch::default()
                        },
                    );
                }
            }
        }
        41 => {
            if !ctx.tail_detached() {
                burst(ctx, id, root);
            }
        }
        36 | 37 => burst(ctx, id, point(ctx, 35)),
        // 81DF0284/03D4/052E use the same joint with three offsets.
        // All three are refreshed until motion 134 ends.
        99..=101 => tail_effect(ctx, 43, -150. * f32::from(id - 99), f32::INFINITY),
        38 => {
            let center = with_state(ctx, |s| {
                s.combat.shells.iter().find(|v| v.id == 92).map(|v| v.pos)
            });
            if let Some(center) = center {
                if frame == 264 {
                    emit_world(ctx, FX_1140_23, center, yaw);
                }
                burst(ctx, id, center);
            }
        }
        39 | 40 => burst(ctx, id, ground(43)),
        42 => burst(ctx, id, ground(28)),
        47 | 48 => burst(ctx, id, root),
        54 => burst(ctx, id, offset(point(ctx, 0), yaw, [0., 500., 600.])),
        80 | 87 | 88 | 117 => burst(ctx, id, floor),
        92 => burst(
            ctx,
            id,
            ground_point(ctx, offset(point(ctx, 35), yaw, [0., 0., 300.]), 300.),
        ),
        93 => burst(ctx, id, offset(point(ctx, 0), yaw, [0., 0., 600.])),
        96 => {
            for [x, z] in VENTS {
                let mut pos = offset(origin, yaw, [x, 1500., z]);
                let Some(y) = ctx.character().floor_at(pos) else {
                    continue;
                };
                if y - origin[1] >= 300. {
                    continue;
                }
                pos[1] = y;
                if !blocked(ctx, origin, pos) {
                    burst(ctx, id, pos);
                }
            }
        }
        103 | 104 | 106 => {
            let center = match clip {
                125 | 126 => ground(43),
                133 => ground(28),
                137 | 139 | 149 => floor,
                _ => root,
            };
            burst(ctx, id, center);
            ctx.shake_camera_at(if id == 106 { 3 } else { 2 }, center);
        }
        _ => burst(ctx, id, root),
    }
}

pub(crate) fn offset(origin: Point, yaw: u16, [x, y, z]: Point) -> Point {
    let (sin, cos) = Angle::from_units(yaw).sin_cos();
    [
        origin[0] + cos * x + sin * z,
        origin[1] + y,
        origin[2] + cos * z - sin * x,
    ]
}

fn distance_sq(a: Point, b: Point) -> f32 {
    let mut n = 0.;
    for i in 0..3 {
        n += (a[i] - b[i]) * (a[i] - b[i]);
    }
    n
}

// m16's perimeter is in w00 (2), not w00-shell (32). Mask 64
// excludes the rim. Include the shell floor (16) and destructible walls.
pub(super) fn arena_hit(ctx: &MonsterContext<'_>, start: Point, end: Point) -> Option<Point> {
    trace_segment(ctx.character().area(), start, end, 2 | 16 | 32, 0).map(|hit| hit.position)
}

fn blocked(ctx: &MonsterContext<'_>, mut start: Point, mut end: Point) -> bool {
    start[1] += 50.;
    end[1] += 50.;
    arena_hit(ctx, start, end).is_some()
}

pub fn sample(ctx: &mut MonsterContext<'_>, sample: f32) {
    let (clip, prev) = with_state(ctx, |s| {
        let old = s.combat.cursor;
        s.combat.cursor = old.max(sample);
        (s.motion.clip, old)
    });
    if sample <= prev {
        return;
    }
    let crossed = |frame: u16| f32::from(frame) > prev && f32::from(frame) <= sample;
    for &(frame, id) in markers(clip) {
        if crossed(frame) {
            event(ctx, clip, frame, id);
        }
    }
    for row in motion_effects(clip).iter().filter(|r| crossed(r.frame)) {
        if row.flags & 2 != 0 {
            emit_joint(ctx, row.route, row.joint as i16, Some(row.offset));
        }
    }
    if clip == 136
        && with_state(ctx, |s| {
            matches!(
                s.motion.sequence.get(s.motion.index.wrapping_sub(1)),
                Some(103)
            )
        })
    {
        crate::flames::emerge(ctx, prev, sample);
    }
    if clip == 132 && crossed(42) {
        crate::cactus::sow(ctx);
    }
    if clip == 135 {
        for (frame, joint) in [(70, 35), (90, 3), (110, 3)] {
            if crossed(frame) {
                emit_world(
                    ctx,
                    FX_1141_17,
                    ground_point(ctx, point(ctx, joint), 200.),
                    ctx.yaw(),
                );
            }
        }
    }
    if clip == 134 && !ctx.tail_detached() {
        for frame in (200..260).step_by(2) {
            if crossed(frame)
                && let Some(p) = joint_world_offset(ctx, 43, [0., 0., -100.])
            {
                emit_world(ctx, FX_1140_8, p, 0);
            }
        }
    }
}

// 81EC71DA updates the shell independently of the current MOT. Keep one
// contact serial while sweeping each 30 Hz step, including skipped samples.
impl Shell {
    // SDT 44 checks the projectile's own height (81DF3D50), not the
    // elevated probe used by the rocks. On m16 a wall can cut through a
    // 200-unit step. Keep the explosion, sound and contact at the same hit.
    fn tail_contact(&mut self, ctx: &MonsterContext<'_>, start: Point) -> bool {
        if let Some(hit) = arena_hit(ctx, start, self.pos) {
            self.pos = hit;
            self.landed = true;
        }
        // 81DF3CB0 retires the shot on a seedling without spawning SDT 98.
        if crate::cactus::hit_seed(ctx, self.pos) {
            return false;
        }
        if !self.landed {
            // 817048F6 returns input Y beyond the floor. Probe g00-shell:
            // the actor floor has a catch plane at -3000 beyond the rim.
            let [x, y, z] = self.pos;
            let floor = trace_segment(
                ctx.character().area(),
                [x, y + 3000., z],
                [x, y - 3000., z],
                16,
                64,
            )
            .map_or(y, |hit| hit.position[1]);
            if floor - y > 250. {
                return false;
            }
            if y <= floor {
                self.pos[1] = floor;
                self.landed = true;
            }
        }
        true
    }

    fn tick(&mut self, ctx: &mut MonsterContext<'_>, frames: f32) -> bool {
        let before = self.age;
        self.age += frames;
        let age = self.age;
        let crossed = |frame: f32| before < frame && age >= frame;
        let clip = with_state(ctx, |s| s.motion.clip);
        let active_sample = ctx.character().motion_sample();
        let mut swept = false;
        match self.id {
            4 | 44 | 49 => {
                for _ in (before * 0.5) as u32..(self.age.min(self.life) * 0.5) as u32 {
                    if self.landed {
                        break;
                    }
                    let start = self.pos;
                    for i in 0..3 {
                        self.pos[i] += self.velocity[i];
                    }
                    self.velocity[1] += self.gravity;
                    if self.id == 44 {
                        if !self.tail_contact(ctx, start) {
                            self.life = self.age;
                            break;
                        }
                    } else {
                        let y =
                            ground_y(ctx, self.pos, 3000.) + if self.id == 49 { 10. } else { 0. };
                        if self.pos[1] <= y && self.velocity[1] <= 0. {
                            self.pos[1] = y;
                            self.landed = true;
                        }
                    }
                    if let Some(id) = self.contact {
                        if self.id == 44 {
                            ctx.sustain_world_attack(id, self.pos);
                        } else {
                            ctx.sustain_world_attack_swept(id, self.pos);
                        }
                        swept = true;
                    }
                    if self.landed {
                        if self.id == 49 {
                            // 81DF41E4 leaves a dormant mine after the airborne hit.
                            if let Some(h) = self.contact.take() {
                                with_state(ctx, |s| s.combat.pending.push(h));
                            }
                            mhfz_sdk::sound::play_random(ctx, &BASE, [32, 52], self.pos);
                        } else {
                            burst(ctx, if self.id == 44 { 98 } else { 51 }, self.pos);
                            if self.id == 44 {
                                ctx.shake_camera_at(2, self.pos);
                            } else {
                                // SDT 4, 81DF30F2..3168. The impact sound
                                // is selected independently of the attack.
                                let cue =
                                    55 + (unsafe { mhgu_sdk::particle::random_u32() } % 3) as u8;
                                BASE.play_monster_at(ctx, cue, self.pos);
                            }
                            self.life = self.age;
                        }
                        break;
                    }
                }
                if self.id == 49 {
                    let close = self.landed
                        && self.life - self.age > 16.
                        && ctx
                            .hunters_in_area()
                            .iter()
                            .flatten()
                            .any(|&p| distance_sq(p, self.pos) <= 40000.);
                    if (close && self.life - self.age >= 152.) || crossed(self.life - 152.) {
                        emit_world(ctx, FX_1142_8, self.pos, self.yaw);
                    }
                    if close {
                        self.life = self.age + 16.;
                    }
                    if self.age >= self.life {
                        burst(ctx, 50, self.pos);
                        mhfz_sdk::sound::play_random(ctx, &BASE, [28, 53], self.pos);
                    }
                }
            }
            36 | 37 => {
                if clip != 123 || active_sample >= 250. {
                    self.life = self.age;
                }
                self.pos = point(ctx, 35);
            }
            38 => {
                // 81DF342E increments a single world sphere. Keep its hit history.
                let from = ((before * 0.5) as u32).max(6);
                let end = (self.age.min(self.life) * 0.5) as u32;
                if end > from {
                    for tick in from..end {
                        let multiplier = if self.scale > 26. { 1.02 } else { 1.08 };
                        self.scale = (self.scale * multiplier).min(60.);
                        if tick % 15 == 0 {
                            BASE.play_monster_at(ctx, 54, self.pos);
                        }
                    }
                    if let Some(h) = self.contact {
                        ctx.set_world_sphere_radius(h, 100. * self.scale);
                    }
                }
            }
            39 => {
                if active_sample >= 140.
                    && let Some(h) = self.contact.take()
                {
                    ctx.cancel_world_attack(h);
                }
                if !matches!(clip, 125 | 126) || active_sample >= 190. {
                    self.life = self.age;
                }
            }
            41 if self.fx == FX_1140_10 => {
                // 81DF3740 renews each segment through the spin. Keep its
                // hit history for the final 100 frames and retire it before
                // starting the harmless 60-frame smoke track.
                if before == 0. || (before / 120.) as u32 != (self.age / 120.) as u32 {
                    BASE.play_monster_at(ctx, 58, self.pos);
                }
                if self.life - before > 100. {
                    if matches!(clip, 127 | 128) || clip == 129 && active_sample < 270. {
                        self.life = self.age + 200.;
                    } else {
                        self.life = before + 100.;
                    }
                }
                if self.age < self.life {
                    if let Some(h) = self.contact {
                        ctx.sustain_world_attack(h, self.pos);
                    }
                } else {
                    if let Some(h) = self.contact.take() {
                        ctx.cancel_world_attack(h);
                    }
                    self.effect = None;
                    self.fx = FX_1140_11;
                    self.age = 0.;
                    self.life = 60.;
                    self.children = ChildClock::default();
                    emit_world(ctx, self.fx, self.pos, self.yaw);
                }
            }
            43 => {
                if crossed(2.) {
                    BASE.play_monster_at(ctx, 61, self.pos);
                }
                // At +104 == 2, one more tick follows this callback.
                if crossed(self.vent_start - 2.) {
                    BASE.play_monster_at(ctx, 62, self.pos);
                }
                if crossed(140.)
                    && let Some(h) = self.contact.take()
                {
                    ctx.cancel_world_attack(h);
                }
                if crossed(160.) {
                    BASE.play_monster_at(ctx, 51, self.pos);
                }
                if crossed(210.) {
                    self.effect = Effect::new(FX_1141_5, Anchor::World(self.pos, self.yaw));
                }
                if self.age >= self.life {
                    emit_world(ctx, FX_1141_6, self.pos, self.yaw);
                }
            }
            45 => {
                // Follow a secondary hunter up to the warning. Then fix the
                // ground point even when the hunter changes direction.
                if before < 60.
                    && let Some(slot) = self.target
                {
                    let Some(p) = ctx.hunters_in_area()[usize::from(slot)] else {
                        return false;
                    };
                    self.pos = ground_point(ctx, p, 300.);
                }
                for frame in [60., 65., 70.] {
                    if crossed(frame) {
                        self.warning(ctx);
                    }
                }
                if self.age >= self.life {
                    burst(ctx, 46, self.pos);
                }
            }
            46 => {
                if crossed(2.) {
                    BASE.play_monster_at(ctx, 51, self.pos);
                }
                if self.age >= self.life {
                    emit_world(ctx, FX_1141_6, self.pos, self.yaw);
                }
            }
            92 => {
                if clip != 123 || active_sample >= 386. {
                    self.life = self.age;
                } else if let Some(h) = self.contact {
                    self.life = self.age + 60.;
                    // 81DF4C66 refreshes the original SDT 92 serial
                    // until its fourth child has been emitted.
                    ctx.sustain_world_attack(h, self.pos);
                }
            }
            93 => {
                let t = ((active_sample - 104.) * 0.5).clamp(0., 57.);
                let i = (t as usize).min(56);
                let d = t - i as f32;
                let local = core::array::from_fn(|axis| {
                    FLIGHT[i][axis] * (1. - d) + FLIGHT[i + 1][axis] * d
                });
                self.pos = offset(self.origin, self.yaw, local);
                if clip != 124 || t >= 57. {
                    self.life = self.age;
                }
            }
            96 => {
                if crossed(2.) || crossed(12.) {
                    self.warning(ctx);
                }
                if self.age >= self.life {
                    burst(ctx, 43, self.pos);
                }
            }
            _ => {}
        }
        if let Some(fx) = &self.effect
            && fx.is_alive()
        {
            fx.move_to(self.pos, [0, self.yaw, 0]);
        }
        self.children
            .advance(frames, child_tracks(self.fx), self.life, |child| {
                emit_world(ctx, child.route, child.world_position(self.pos), self.yaw);
            });
        if self.age >= self.life {
            if let Some(handle) = self.contact.take() {
                if swept {
                    with_state(ctx, |s| s.combat.pending.push(handle));
                } else {
                    ctx.cancel_world_attack(handle);
                }
            }
            return false;
        }
        true
    }

    fn warning(&self, ctx: &MonsterContext<'_>) {
        emit_world(ctx, FX_1141_9, self.pos, self.yaw);
        BASE.play_monster_at(ctx, 60, self.pos);
    }

    fn burns(&self) -> bool {
        (self.id == 43 && self.age > 210.) || (self.id == 46 && self.age > 50.)
    }
}

// Source reaction 82 is environmental heat. All overlapping vents advance
// GU's single heat timer once per controlled hunter, including local bots.
fn scorched(ctx: &MonsterContext<'_>, shells: &[Shell], frames: f32) {
    if !shells.iter().any(Shell::burns) {
        return;
    }
    let Some(roster) = (unsafe { Roster::current() }) else {
        return;
    };
    for member in roster.iter().filter(|m| m.role.controlled()) {
        let Some(hunter) = (unsafe { member.hunter() }) else {
            continue;
        };
        if hunter.area() != ctx.character().area()
            || matches!(hunter.current_action().0, 6 | 9)
            || unsafe { !hunter.is_alive() || hunter.has_heat_immunity() }
        {
            continue;
        }
        let pos = hunter.character().position();
        if !shells
            .iter()
            .any(|s| s.burns() && distance_sq(pos, s.pos) <= 360. * 360.)
        {
            continue;
        }
        let interval = if unsafe { hunter.has_heat_surge() } {
            11.
        } else {
            22.
        };
        if unsafe { hunter.tick_environment_heat(frames, interval) } {
            emit_world(ctx, FX_1141_18, pos, 0);
            unsafe { hunter.deal_environment_damage(1) };
        }
    }
}

pub fn update(ctx: &mut MonsterContext<'_>, frames: f32) {
    let mut combat = with_state(ctx, |s| core::mem::take(&mut s.combat));
    for handle in combat.pending.drain(..) {
        ctx.cancel_world_attack(handle);
    }
    if !combat.tail_effects.is_empty() {
        let visible = !ctx.tail_detached() && ctx.in_active_area();
        combat.tail_effects.retain_mut(|(fx, remaining)| {
            *remaining -= frames;
            visible && *remaining > 0. && fx.is_alive()
        });
    }
    combat.attached.retain_mut(|(handle, left)| {
        *left -= frames;
        if *left <= 0. {
            ctx.cancel_world_attack(*handle);
            false
        } else {
            true
        }
    });
    combat.shells.retain_mut(|shell| shell.tick(ctx, frames));
    scorched(ctx, &combat.shells, frames);
    combat.flames.tick(ctx, frames);
    with_state(ctx, |s| {
        combat.pending.append(&mut s.combat.pending);
        combat.shells.append(&mut s.combat.shells);
        s.combat = combat;
    });
}
