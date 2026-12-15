//! Species 158 SDT. One traversal per Vita tick, with head insertion for
//! direct spawns and deferred initialization of updater-created children.
use crate::{BASE, MonsterContext, particle::*, port::*, with_state};
use alloc::vec::Vec;
use mhfz_sdk::effects::ChildClock;
use mhgu_sdk::{geometry::Angle, monster::world::WorldAttack, particle::Anchor};

type Point = [f32; 3];

#[derive(Default)]
pub struct ShellEngine {
    fraction: f32,
    pending: Vec<SpawnArgs>,
    live: Vec<Shell>,
}

pub struct SpawnArgs {
    pub id: u8,
    pub pos: [f32; 3],
    pub pitch: u16,
    pub yaw: u16,
    pub w0: i32,
    pub w76: f32,
    pub source_clip: u16,
    pub speed: f32,
}

pub fn spawn(ctx: &mut MonsterContext<'_>, args: SpawnArgs) {
    with_state(ctx, |s| s.shells.pending.push(args));
}

pub fn clear(ctx: &mut MonsterContext<'_>) {
    let mut engine = with_state(ctx, |s| core::mem::take(&mut s.shells));
    for shell in &mut engine.live {
        shell.cancel(ctx);
    }
}

// The beam occupies a GU contact even on frames without a Vita shell tick.
// A cut must retire both a live beam and a spawn still waiting for that tick.
pub fn stop_beam(ctx: &MonsterContext<'_>) {
    let mut engine = with_state(ctx, |s| core::mem::take(&mut s.shells));
    engine.pending.retain(|a| a.id != 59);
    engine.live.retain_mut(|s| {
        if s.args.id != 59 {
            return true;
        }
        s.cancel(ctx);
        emit_world(ctx, FX_1310_68, s.beam_start(ctx), s.args.yaw);
        false
    });
    with_state(ctx, |s| s.shells = engine);
}

pub fn update(ctx: &mut MonsterContext<'_>, clip: u16, sample: f32, frames: f32) {
    let mut engine = with_state(ctx, |s| core::mem::take(&mut s.shells));
    engine.fraction += frames * 0.5;
    while engine.fraction >= 1. {
        engine.fraction -= 1.;
        let previous = engine.live.len();
        while let Some(args) = engine.pending.pop() {
            if let Some(shell) = Shell::new(ctx, args) {
                engine.live.push(shell);
            }
        }
        // 81DBAD70 prepends new shells ahead of older waves.
        if engine.live.len() > previous {
            engine.live.rotate_left(previous);
        }
        engine.live.retain_mut(|s| {
            if !s.tick(ctx, clip, sample, &mut engine.pending) {
                s.cancel(ctx);
                return false;
            }
            s.age += 1;
            true
        });
    }
    // Re-arm swept flame beam (SDT 59) before every 60 Hz GU collision pass so
    // `world.rs` never collapses the P->Q capsule to a sphere at Q on odd frames.
    for shell in &mut engine.live {
        if shell.args.id == 59
            && let Some(handle) = shell.contact
        {
            shell.pose(ctx);
            let a = &shell.args;
            let reach = (shell.age.saturating_sub(2) as f32 * 240.).min(3500.);
            let q = add(a.pos, forward_vec(a.yaw, reach));
            ctx.sustain_world_attack(handle, shell.beam_start(ctx));
            ctx.sustain_world_attack_swept(handle, q);
        }
    }
    with_state(ctx, |s| s.shells = engine);
}

fn add(a: Point, b: Point) -> Point {
    core::array::from_fn(|i| a[i] + b[i])
}

fn child(ctx: &MonsterContext<'_>, id: u8, pos: Point) -> SpawnArgs {
    let (source_clip, speed) = with_state(ctx, |s| (s.clip, s.speed));
    SpawnArgs {
        id,
        pos,
        pitch: ctx.pitch(),
        yaw: ctx.yaw(),
        w0: 0,
        w76: 0.,
        source_clip,
        speed,
    }
}

// HDE delays use scene frames; the generated active lengths use Vita ticks.
fn attack(a: &SpawnArgs) -> Option<((u16, u32), f32)> {
    Some(match a.id {
        6 => (ATTACK_SHELL_6, 4.),
        7 => (ATTACK_SHELL_7, 6.),
        8 => (ATTACK_SHELL_8, 10.),
        9 => (ATTACK_SHELL_9, DELAY_SHELL_9),
        12 => (ATTACK_SHELL_12, DELAY_SHELL_12),
        14 => (ATTACK_SHELL_14, DELAY_SHELL_14),
        43 => (ATTACK_SHELL_43, DELAY_SHELL_43),
        46 => (ATTACK_SHELL_46, 10.),
        47 => (ATTACK_SHELL_47, DELAY_SHELL_47),
        49 => (ATTACK_SHELL_49, 0.),
        52 => (ATTACK_SHELL_52, DELAY_SHELL_52),
        54 => (ATTACK_SHELL_54, DELAY_SHELL_54),
        56 => (ATTACK_SHELL_56, DELAY_SHELL_56),
        58 => (ATTACK_SHELL_58, DELAY_SHELL_58),
        59 => (ATTACK_SHELL_59, 12.),
        60 => (ATTACK_SHELL_60, DELAY_SHELL_60),
        63 => (ATTACK_SHELL_63, DELAY_SHELL_63),
        70 => (ATTACK_SHELL_70, DELAY_SHELL_70),
        71 => (ATTACK_SHELL_71, DELAY_SHELL_71),
        73 => (ATTACK_SHELL_73, 4.),
        76 => (
            match a.w76 {
                6. => ATTACK_TREMOR_6,
                8. => ATTACK_TREMOR_8,
                10. => ATTACK_TREMOR_10,
                12. => ATTACK_TREMOR_12,
                15. => ATTACK_TREMOR_15,
                _ => return None,
            },
            0.,
        ),
        _ => return None,
    })
}

fn trajectory(ctx: &MonsterContext<'_>, a: &SpawnArgs) -> Option<(Point, f32)> {
    match a.id {
        6 | 73 => {
            let (speed, gravity) = if a.id == 6 {
                (160., 0.)
            } else {
                let e = EMD[35 + a.w0 as usize].floats;
                (e[0] * 2., e[3] * 2.)
            };
            let (sin, cos) = Angle::from_units(a.pitch).sin_cos();
            let mut v = forward_vec(a.yaw, cos * speed);
            v[1] = -sin * speed;
            Some((v, gravity))
        }
        46 => {
            let i = a.w0 as usize;
            let [vy, duration, distance, degrees] = EMD[8 + i].floats;
            let t = duration * 0.5;
            let p = a.pos;
            let target = if i < 4 {
                let target = ctx.hunters_in_area()[i]?;
                if !ctx.in_active_area()
                    || mhfz_sdk::monster::target::bearing(p, target).distance < 1000.
                {
                    return None;
                }
                target
            } else {
                let yaw = a.yaw.wrapping_add(deg_to_u16(degrees));
                ground_point(ctx, add(p, forward_vec(yaw, distance)), 0.)
            };
            let ay = -2. * (p[1] - target[1] + t * vy) / (t * t);
            Some(([(target[0] - p[0]) / t, vy, (target[2] - p[2]) / t], ay))
        }
        _ => Some(([0.; 3], 0.)),
    }
}

// 82B39744 retains the spawn angles. Only 82B3975C reads the joint axis.
fn attachment(a: &SpawnArgs) -> Option<(u16, Point, bool)> {
    Some(match a.id {
        1 => (7, [0., -120., 0.], true),
        2 => (12, [0., -120., 0.], true),
        3 => (6, [0., -100., 0.], false),
        4 => (13, [0., -100., 0.], false),
        53 => (15, [0., -100., 50.], true),
        59 => (18, [0., 0., 50.], false),
        61 if a.w0 == 1 => (31, [0., 0., -150.], false),
        61 => (16, [0.; 3], false),
        62 => (19, [0.; 3], false),
        65 => (0, [0.; 3], false),
        66 => (0, [0., 150., 0.], true),
        68 => (if a.w0 == 1 { 12 } else { 7 }, [0., -90., 0.], true),
        _ => return None,
    })
}

fn attached_fx(a: &SpawnArgs) -> Option<usize> {
    Some(match a.id {
        1 => FX_1310_0,
        2 => FX_1310_5,
        3 => FX_1310_6,
        4 => FX_1310_7,
        6 => FX_1310_1,
        8 => FX_1310_8,
        11 => FX_1310_34,
        13 => FX_1310_28,
        44 => FX_1310_53,
        46 if a.w0 < 4 => FX_1310_54,
        46 => [FX_1310_54, FX_1310_55, FX_1310_56, FX_1310_57, FX_1310_58][a.w0 as usize % 5],
        53 => FX_1310_59,
        57 => FX_1310_44,
        59 => FX_1310_51,
        61 => FX_1310_62,
        62 => FX_1310_65,
        65 => FX_1310_48,
        66 => FX_1310_26,
        68 if a.w0 == 1 => FX_1310_70,
        68 => FX_1310_69,
        73 => FX_1310_72,
        74 => FX_1310_75,
        _ => return None,
    })
}

fn one_shot(id: u8) -> Option<usize> {
    Some(match id {
        5 => FX_1310_38,
        7 => FX_1310_3,
        9 => FX_1310_13,
        10 => FX_1310_16,
        12 => FX_1310_18,
        14 => FX_1310_29,
        43 => FX_1310_21,
        45 => FX_1310_22,
        47 => FX_1310_27,
        52 => FX_1310_4,
        54 => FX_1310_60,
        56 => FX_1310_47,
        60 => FX_1310_61,
        63 => FX_1310_64,
        70 => FX_1310_71,
        _ => return None,
    })
}

fn sounds(ctx: &MonsterContext<'_>, a: &SpawnArgs) {
    if !ctx.in_active_area() && !matches!(a.id, 8 | 11 | 13 | 57) {
        return;
    }
    let play = |id| BASE.play_monster_at(ctx, id, a.pos);
    let pair = |even: u8| play(even - u8::from(with_state(ctx, |s| s.next_sound_parity())));
    match a.id {
        7 => pair(27),
        8 => {
            if matches!(a.source_clip, 135 | 144) {
                pair(32);
            }
            play(18);
        }
        9 | 56 | 70 => pair(17),
        11 => play(28),
        12 => play(29),
        13 => play(35),
        14 => {
            play(30);
            play(36);
        }
        47 => pair(69),
        52 => play(18),
        57 => play(67),
        _ => {}
    }
}

struct Shell {
    args: SpawnArgs,
    age: u32,
    velocity: Point,
    gravity: f32,
    end: u32,
    contact: Option<u32>,
    effect: Option<Effect>,
    shadow: Option<Effect>,
    children: ChildClock,
    extra: bool,
}

impl Shell {
    fn new(ctx: &mut MonsterContext<'_>, args: SpawnArgs) -> Option<Self> {
        let (velocity, gravity) = trajectory(ctx, &args)?;
        let mut s = Self {
            args,
            age: 0,
            velocity,
            gravity,
            end: 0,
            contact: None,
            effect: None,
            shadow: None,
            children: ChildClock::default(),
            extra: true,
        };
        let a = &s.args;
        if let Some(route) = one_shot(a.id) {
            emit_world(ctx, route, a.pos, a.yaw);
        }
        sounds(ctx, a);
        if a.id == 12 {
            emit_world(ctx, FX_1310_19, ground_point(ctx, a.pos, 0.), a.yaw);
        }
        if matches!(a.id, 5 | 45) {
            return None;
        }
        if let Some((atk, delay)) = attack(a) {
            let d = (delay * 0.5) as u32;
            // Inclusive last active tick. For ordinary bursts the converter
            // has already removed the last two ticks of the source length.
            s.end = d + atk.1;
            let shift = match a.id {
                6 | 46 | 73 | 54 => {
                    s.end = if a.id == 54 {
                        s.scaled(s.end + 2).saturating_sub(2)
                    } else {
                        s.scaled(d) + s.scaled(atk.1)
                    };
                    2. * s.scaled(d) as f32 - delay
                }
                _ => 0.,
            };
            s.contact = ctx.spawn_world_attack(&WorldAttack {
                row: atk.0,
                position: a.pos,
                yaw: a.yaw,
                scale: shell_scale(atk),
                delay: shift.max(0.),
                elapsed: (-shift).max(0.),
                damage_flags: 0,
            });
        }
        Some(s)
    }

    fn scaled(&self, n: u32) -> u32 {
        (n as f32 * (1. / self.args.speed)) as u32
    }

    fn cancel(&mut self, ctx: &MonsterContext<'_>) {
        if let Some(handle) = self.contact.take() {
            ctx.cancel_world_attack(handle);
        }
    }

    fn pose(&mut self, ctx: &MonsterContext<'_>) {
        if let Some((joint, offset, orient)) = attachment(&self.args) {
            if let Some(p) = joint_world_offset(ctx, joint, offset) {
                self.args.pos = p;
            }
            if orient && let Some([pitch, yaw, _]) = joint_forward_angles(ctx, joint) {
                self.args.pitch = pitch;
                self.args.yaw = yaw;
            }
        }
    }

    fn draw(&mut self, ctx: &MonsterContext<'_>) {
        let a = &self.args;
        let active = ctx.in_active_area();
        if !active {
            self.effect = None;
            self.shadow = None;
        }
        let angles = [a.pitch, a.yaw, 0];
        let attached = attached_fx(a);
        if active && let Some(route) = attached {
            follow(&mut self.effect, route, a.pos, angles);
        }
        if let Some(route) = attached.or_else(|| one_shot(a.id)) {
            self.children.advance(
                if self.age == 0 { 0. } else { 2. },
                child_tracks(route),
                f32::INFINITY,
                |child| {
                    emit_world(ctx, child.route, child.world_position(a.pos), a.yaw);
                },
            );
        }
        if !active {
            return;
        }
        let (route, lift) = match a.id {
            6 => (FX_SHADOW_6, 5.),
            44 => (FX_SHADOW_44, 8.),
            46 => (FX_SHADOW_46, 5.),
            _ => return,
        };
        let mut floor = ground_point(ctx, a.pos, 0.);
        floor[1] += lift;
        // `assets/src/main.rs` already bakes +pi/2 around X into the shadow decal EFL.
        follow(&mut self.shadow, route, floor, [0, 0, 0]);
    }

    fn flight(&mut self, ctx: &MonsterContext<'_>, pending: &mut Vec<SpawnArgs>) -> bool {
        let (delay, length) = if self.args.id == 46 {
            (5, 125)
        } else {
            (2, 100)
        };
        // K, D and L are independently truncated, not scaled as one window.
        if self.age + 1 >= self.scaled(delay + length + 10) {
            return false;
        }
        if self.age > self.end {
            self.cancel(ctx);
        }
        let a = &mut self.args;
        let floor = ground_y(ctx, a.pos, 500.);
        if a.pos[1] <= floor {
            a.pos[1] = floor;
            pending.push(child(ctx, if a.id == 46 { 47 } else { 7 }, a.pos));
            return false;
        }
        self.velocity[1] += self.gravity;
        a.pos = add(a.pos, self.velocity);
        // Preserve every step of the parabola across a slow scene frame.
        if let Some(handle) = self.contact
            && !ctx.sustain_world_attack_swept(handle, a.pos)
        {
            ctx.sustain_world_attack(handle, a.pos);
        }
        true
    }

    fn beam_start(&self, ctx: &MonsterContext<'_>) -> Point {
        let a = &self.args;
        add(a.pos, forward_vec(a.yaw, 250. * ctx.character().scale()[0]))
    }

    fn tick(
        &mut self,
        ctx: &MonsterContext<'_>,
        clip: u16,
        sample: f32,
        pending: &mut Vec<SpawnArgs>,
    ) -> bool {
        self.pose(ctx);
        let t = self.age;
        let a = &self.args;
        let p = a.pos;
        let extra = || with_state(ctx, |s| s.enraged);
        let play = |id| BASE.play_monster_at(ctx, id, p);
        let alive = match a.id {
            1..=4 | 68 => t + 1 < self.scaled(15),
            61 | 62 => t + 1 < self.scaled(20),
            65 | 66 => t + 1 < self.scaled(30),
            6 | 46 | 73 => {
                // Bind at the launch point before the first V += a, P += V.
                // Draw and pulse children at the resulting position once per tick.
                if t == 0
                    && ctx.in_active_area()
                    && let Some(route) = attached_fx(a)
                {
                    follow(&mut self.effect, route, p, [a.pitch, a.yaw, 0]);
                }
                self.flight(ctx, pending)
            }
            7 => {
                if t <= 6 {
                    self.extra &= extra();
                }
                if self.extra && t == 6 {
                    pending.push(child(ctx, 52, p));
                }
                if self.extra {
                    t < 8
                } else {
                    if t == 9 {
                        self.cancel(ctx);
                    }
                    t < 17
                }
            }
            8 => {
                if t == 75 && ctx.in_active_area() {
                    emit_world(ctx, FX_1310_10, p, a.yaw);
                    play(19);
                }
                t < 76
            }
            9 | 70 => {
                let chain_tick = (EMD[6].shorts[0] / 2) as u32;
                if t == chain_tick && ctx.in_active_area() && a.w0 > 1 {
                    let next = ground_point(ctx, add(p, forward_vec(a.yaw, 500.)), 200.);
                    if ((p[1] - next[1]) as i32).abs() < 100 {
                        pending.push(SpawnArgs {
                            pitch: 0,
                            yaw: a.yaw,
                            w0: a.w0 - 1,
                            ..child(ctx, a.id, next)
                        });
                    }
                }
                if t == chain_tick + 1 && extra() {
                    pending.push(child(ctx, 8, p));
                }
                t <= self.end
            }
            10 => {
                if t == 2 {
                    pending.push(child(ctx, 11, p));
                }
                t < 4
            }
            11 => {
                if clip != 139 {
                    return false;
                }
                if sample >= 182. {
                    pending.push(child(ctx, 12, p));
                    if extra() {
                        for i in 0..6 {
                            let [_, pitch, yaw, _] = EMD[35 + i].floats;
                            pending.push(SpawnArgs {
                                w0: i as i32,
                                pitch: deg_to_u16(pitch),
                                yaw: ctx.yaw().wrapping_add(deg_to_u16(yaw)),
                                ..child(ctx, 73, p)
                            });
                        }
                    }
                    play(25);
                    return false;
                }
                true
            }
            13 => {
                if t == 18 {
                    for id in [14, 74, 71] {
                        pending.push(child(ctx, id, p));
                    }
                }
                t < 20
            }
            14 => {
                if matches!(t, 0 | 61 | 122) {
                    play(37);
                }
                t <= self.end
            }
            44 => {
                if clip == 141
                    && sample >= 20.
                    && let Some(origin) = ctx.character().joint_position(14)
                {
                    pending.push(child(ctx, 45, origin));
                    for w0 in 0..12 {
                        pending.push(SpawnArgs {
                            pitch: 0,
                            w0,
                            ..child(ctx, 46, origin)
                        });
                    }
                }
                clip == 140 || (clip == 141 && sample < 20.)
            }
            53 => {
                if clip == 108 && sample >= 82. {
                    pending.push(child(ctx, 54, ground_point(ctx, p, 200.)));
                }
                clip == 108 && sample < 82.
            }
            54 => {
                if let Some(handle) = self.contact {
                    ctx.sustain_world_attack(handle, p);
                }
                t <= self.end
            }
            57 => {
                if t == 8 {
                    pending.push(child(ctx, 56, p));
                }
                t < 10
            }
            59 => true, // Lifetime follows the 60 Hz clip, independent of shell age.
            74 => {
                let hold = matches!(clip, 146 | 147);
                if !hold && ctx.in_active_area() {
                    emit_world(ctx, FX_1310_76, p, a.yaw);
                    play(21);
                }
                hold
            }
            12 | 43 | 47 | 49 | 52 | 56 | 58 | 60 | 63 | 71 | 76 => t <= self.end,
            _ => false,
        };
        if alive {
            self.draw(ctx);
        }
        alive
    }
}

fn follow(effect: &mut Option<Effect>, route: usize, pos: Point, angles: [u16; 3]) {
    if let Some(existing) = effect.as_ref()
        && existing.is_alive()
    {
        existing.move_to(pos, angles);
    } else {
        *effect = Effect::new(route, Anchor::RotatedWorld(pos, angles));
    }
}
