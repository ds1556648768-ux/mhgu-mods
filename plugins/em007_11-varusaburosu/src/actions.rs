//! Vita 8261A8A8 dispatch. GU action 3:128 is the only EMC decision point.
use crate::{
    ActionId, BASE, MonsterContext, advance, ai, combat, play_monster_event, port, with_state,
};

use mhgu_sdk::geometry::{Angle, Bearing};

pub const IDLE: ActionId = ActionId::new(3, 128);
pub const WAIT: ActionId = ActionId::new(3, 129);
pub const PAUSE: ActionId = ActionId::new(3, 130);
pub const ROAR: ActionId = ActionId::new(3, 131);
pub const FEED: ActionId = ActionId::new(3, 132);
pub const DIVE: ActionId = ActionId::new(3, 133);
pub const REKINDLE: ActionId = ActionId::new(3, 147);
pub const fn walk(n: u8) -> ActionId {
    ActionId::new(3, 134 + n)
}
pub const fn attack(n: u8) -> ActionId {
    ActionId::new(3, 160 + n)
}

#[derive(Default)]
pub struct Motion {
    pub clip: u16,
    pub speed: f32,
    pub finished: bool,
    pub hidden: bool,
    pub hold: f32,
    pub prone: f32,
    pub index: usize,
    pub sequence: &'static [u16],
    pub origin: [f32; 3],
    pub goal: [f32; 3],
    pub yaw: u16,
    pub elapsed: f32,
    pub turn: i32,
    pub stop: f32,
    pub timeout: f32,
    pub run_frames: f32,
    pub rush_left: f32,
    pub last_position: [f32; 3],
}

pub fn start(ctx: &mut MonsterContext<'_>, clip: u16, first: u32) {
    ctx.take_action_entry();
    let pos = ctx.simulation_position();
    let facing = ctx.yaw();
    let action = ctx.current_action();
    let (blend, due) = with_state(ctx, |s| {
        let m = &mut s.motion;
        let prev = m.clip;
        m.clip = clip;
        m.yaw = facing;
        m.origin = pos;
        m.elapsed = 0.;
        m.hold = 0.;
        m.hidden = false;
        m.speed = match clip {
            103 => 1.4,
            68 | 80 | 81 | 135 | 136 | 147 => 1.,
            111 if action == ROAR => 1.,
            _ if action.group != 3 => 1.,
            _ => port::EMD[43 + s.synced.heat as usize].floats[2],
        };
        let delta = Bearing::between_xz((pos[0], pos[2]), (m.goal[0], m.goal[2]))
            .yaw
            .units()
            .wrapping_sub(facing);
        let bias = match clip {
            // 816A368C -> 816A35A6. Use opposite offsets from the
            // hunter bearing to line up each flank before 141/142.
            7 | 8 if action == walk(11) => 16384,
            7 | 8 if action == walk(12) => -16384,
            137 => 7282,
            149 => -10012,
            139 | 140 => -3641,
            _ => 0,
        };
        m.turn = i32::from(delta.wrapping_add_signed(bias) as i16);
        let (entry, _) = port::BLEND[clip as usize];
        let exit = port::BLEND[prev as usize].1;
        let raw = if entry == 0 { exit } else { entry };
        let blend = if clip == 127 {
            8.
        } else if prev == 0 || raw < 2 {
            0.
        } else {
            2. * f32::from(raw / 2 + 1)
        };
        s.audio.begin(clip, port::motion_sounds(clip), first, None);
        s.combat.cursor = first as f32 - 1.;
        (
            blend,
            s.audio.sample(port::motion_sounds(clip), first as f32),
        )
    });
    ctx.play_clip_blended(clip, first, blend);
    if matches!(clip, 127..=129) {
        combat::spinning_tail(ctx);
    }
    for &ev in due {
        play_monster_event(ctx, ev, &BASE, &BASE);
    }
}

pub fn play(ctx: &mut MonsterContext<'_>, seq: &'static [u16]) {
    with_state(ctx, |s| {
        s.motion.sequence = seq;
        s.motion.index = 0;
    });
    start(ctx, seq[0], 0);
}

fn sequence(n: u8) -> &'static [u16] {
    match n {
        0 => &[36],
        6 => &[42, 42],
        15 => &[17, 100],
        16 => &[17, 106],
        17 => &[17, 107],
        26 => &[106],
        27 => &[107],
        28 => &[108],
        29 => &[109],
        30 => &[111],
        39 | 61 => &[118],
        45 => &[123],
        46 => &[124],
        47 => &[125],
        48 => &[126],
        49 => &[51, 127, 128, 129],
        50 => &[148, 130, 131, 132],
        51 => &[133],
        52 => &[134],
        53 => &[135, 136],
        54 => &[136],
        55 => &[137, 149, 139],
        56 => &[139],
        57 => &[140, 70, 71],
        58 => &[141],
        59 => &[142],
        60 => &[143],
        62 => &[144, 70, 71],
        63 => &[145, 146, 70, 71],
        64 => &[138],
        65 => &[17, 100],
        66 => &[131, 132],
        67 => &[149, 139],
        68 => &[42],
        69 => &[137, 149, 140, 70, 71],
        70 => &[149, 140, 70, 71],
        _ => &[1],
    }
}

pub fn enter(ctx: &mut MonsterContext<'_>, action: ActionId) {
    let origin = ctx.simulation_position();
    let goal = if action == attack(65) {
        with_state(ctx, |s| s.synced.plant.pos)
            .or_else(|| ai::target(ctx))
            .unwrap_or(origin)
    } else if matches!(action, FEED | DIVE) {
        // 81ABC82A targets the EMD 41 arena centre, independent of the hunter.
        [0., origin[1], 0.]
    } else {
        ai::target(ctx).unwrap_or(origin)
    };
    let to = Bearing::between_xz((origin[0], origin[2]), (goal[0], goal[2]));
    let delta = Angle::from_units(ctx.yaw()).delta_to(to.yaw);
    let slot = action.slot;
    let seq: &'static [u16] = match action {
        IDLE | WAIT => &[1],
        PAUSE => &[51],
        ROAR => &[80, 111],
        REKINDLE => &[80, 81],
        FEED => &[147, 103, 136, 123],
        DIVE => &[103, 136],
        _ if action == attack(65) && delta.unsigned_abs() >= 3641 => {
            if delta < 0 {
                &[7, 17, 100]
            } else {
                &[8, 17, 100]
            }
        }
        _ if slot == walk(2).slot => &[17],
        _ if slot == walk(4).slot => &[17, 100],
        _ if slot == walk(3).slot && !ctx.in_battle() => {
            if delta < 0 {
                &[5]
            } else {
                &[6]
            }
        }
        _ if action == walk(11) => {
            if delta.wrapping_add(16384) < 0 {
                &[7]
            } else {
                &[8]
            }
        }
        _ if action == walk(12) => {
            if delta.wrapping_sub(16384) < 0 {
                &[7]
            } else {
                &[8]
            }
        }
        _ if slot == walk(5).slot || slot == walk(3).slot => {
            if delta < 0 {
                &[7]
            } else {
                &[8]
            }
        }
        _ if slot >= 160 => sequence(slot - 160),
        _ => &[1],
    };
    with_state(ctx, |s| {
        let stop = if action == attack(65) {
            0.
        } else if action == attack(16) || action == attack(17) {
            if s.synced.heat == 2 { 1000. } else { 100. }
        } else if action == attack(15) {
            100.
        } else {
            400.
        };
        // The timer belongs to the run, not to one cycle of the 167-sample clip.
        let timeout = if action == attack(16) || action == attack(17) {
            (to.distance / 30. + 30.) * 2.
        } else if action == attack(65) {
            (to.distance / 8. + 60.).min(600.)
        } else {
            300.
        };
        s.motion = Motion {
            goal,
            // 81AC49AE sets a distance budget. 81ABD41C refreshes the
            // direction to the fruit even if someone lifts it mid-charge.
            rush_left: (to.distance - 500.).max(100.),
            last_position: origin,
            stop,
            timeout,
            clip: s.motion.clip,
            ..Motion::default()
        };
        if ctx.locally_owned() {
            s.synced.planting =
                crate::cactus::Planting::reserve(action, s.synced.plant.seed_mask());
        }
        if matches!(slot, 209 | 211 | 215 | 229) {
            let cd = match slot {
                209 => 0,
                211 => 3,
                _ => 2,
            };
            s.synced.cool[cd] = 600.;
        }
    });
    play(ctx, seq);
}

pub fn next(ctx: &mut MonsterContext<'_>) -> bool {
    let next = with_state(ctx, |s| {
        let m = &mut s.motion;
        let next = m.sequence.get(m.index + 1).copied()?;
        m.index += 1;
        if next == 131 {
            s.synced.cool[1] = 600.;
        }
        if next == 136 && matches!(m.clip, 103) {
            s.synced.change(2);
        }
        Some(next)
    });
    if let Some(n) = next {
        start(ctx, n, if n == 127 { 4 } else { 0 });
        true
    } else {
        false
    }
}

// 81693396 receives s0/s1 in MOT samples. Absolute interpolation prevents
// drift on a repeated sample and still reaches the final angle after a skip.
fn rotation(m: &Motion, t: f32) -> i32 {
    let sweep =
        |lo: f32, hi: f32, amount: i32| ((t - lo) / (hi - lo)).clamp(0., 1.) * amount as f32;
    let sign = if matches!(m.clip, 125 | 141) { 1 } else { -1 };
    let delta = match m.clip {
        // Both turn rows specify a full-clip 0x4000 sweep. The Vita
        // saturates at the requested bearing and can repeat the clip.
        5..=8 => {
            let limit = sweep(0., if m.clip < 7 { 70. } else { 48. }, 16384);
            (m.turn as f32).clamp(-limit, limit)
        }
        125 | 126 => {
            sweep(86., 116., 8192 * sign)
                + sweep(232., 274., -32768 * sign)
                + sweep(350., 390., 16384 * sign)
        }
        127 => sweep(30., 60., -7282) + sweep(74., 104., 20025),
        128 => sweep(36., 67., 20025),
        134 => sweep(194., 259., -65536),
        137 => sweep(78., 102., m.turn.clamp(-21845, 21845)),
        139 | 140 => {
            sweep(44., 72., m.turn.clamp(-27307, 27307))
                + if m.clip == 140 {
                    sweep(82., 112., 20571)
                } else {
                    0.
                }
        }
        141 | 142 => sweep(114., 132., -16384 * sign) + sweep(154., 182., 32768 * sign),
        147 => sweep(190., 230., 31312),
        149 => sweep(60., 84., m.turn.clamp(-21845, 21845)),
        _ => 0.,
    };
    delta as i32
}

pub fn tick_motion(ctx: &mut MonsterContext<'_>, action: ActionId, frames: f32, sample: f32) {
    let ended = ctx.character().motion_ended();
    let (clip, base, turn) = with_state(ctx, |s| {
        let m = &mut s.motion;
        m.elapsed += frames;
        (m.clip, m.yaw, rotation(m, sample))
    });
    if turn != 0 {
        ctx.set_yaw(Angle::from_units(base).offset(turn));
    }
    if clip == 17 {
        let pos = ctx.simulation_position();
        let (goal, stop, timed_out, interrupted) = with_state(ctx, |s| {
            let m = &mut s.motion;
            m.run_frames += frames;
            let rush = action == attack(65);
            if rush {
                let [x, _, z] = m.last_position;
                m.rush_left -= Bearing::between_xz((x, z), (pos[0], pos[2])).distance;
                m.last_position = pos;
                if let Some(fruit) = s.synced.plant.pos {
                    m.goal = fruit;
                }
            }
            (
                m.goal,
                m.stop,
                m.run_frames >= m.timeout,
                rush && (s.synced.plant.swallowed || m.rush_left <= 0.),
            )
        });
        let target = Bearing::between_xz((pos[0], pos[2]), (goal[0], goal[2]));
        if !interrupted && !timed_out && target.distance > stop {
            ctx.set_yaw(
                Angle::from_units(ctx.yaw()).step_toward(target.yaw, (frames * 32.) as u16),
            );
            if ended {
                start(ctx, clip, 0);
            }
            return;
        }
    } else if matches!(clip, 103 | 135) {
        let duration = port::EMD[35].shorts[0] as f32;
        // 81ABDDC2 samples the target as the digging clip ends.
        let destination = if clip == 135 && ended {
            ai::target(ctx)
        } else {
            None
        };
        let hidden = with_state(ctx, |s| {
            let m = &mut s.motion;
            if clip == 103 && sample >= 120. {
                m.hidden = true;
            }
            if !ended && m.hold == 0. {
                return None;
            }
            if m.hold == 0. {
                m.origin = ctx.simulation_position();
                if let Some(p) = destination {
                    m.goal = p;
                }
            }
            m.hidden = true;
            m.hold += frames;
            let t = (m.hold / duration).min(1.);
            Some((m.origin, m.goal, t, m.hold))
        });
        let Some((from, to, t, hold)) = hidden else {
            return;
        };
        if clip == 135 && hold == frames {
            let bearing = Bearing::between_xz((from[0], from[2]), (to[0], to[2]));
            if bearing.distance > 0. {
                ctx.set_yaw(bearing.yaw);
            }
        }
        let x = from[0] + (to[0] - from[0]) * t;
        let z = from[2] + (to[2] - from[2]) * t;
        let y = ctx
            .character()
            .floor_at([x, from[1] + 300., z])
            .unwrap_or(from[1]);
        // 81ABC890 and 81ABDE40 sample every 4/6 source ticks.
        // Sweep all crossed positions even when GU skips several ticks.
        let interval = if clip == 103 { 8. } else { 12. };
        for i in (1 + ((hold - frames).max(0.) / interval) as u32)
            ..=(hold.min(duration) / interval) as u32
        {
            let t = (i as f32 * interval) / duration;
            let p = crate::particle::ground_point(
                ctx,
                [
                    from[0] + (to[0] - from[0]) * t,
                    from[1],
                    from[2] + (to[2] - from[2]) * t,
                ],
                300.,
            );
            if clip == 103 {
                combat::burst(ctx, 108, p);
            } else {
                crate::particle::emit_world(ctx, port::FX_1141_17, p, ctx.yaw());
            }
            BASE.play_monster_at(ctx, if clip == 103 { 21 } else { 20 }, p);
            ctx.shake_camera_at(3, p);
        }
        ctx.set_motion_position([x, y, z]);
        if t < 1. {
            return;
        }
    } else {
        let early = matches!(clip, 51) && action == attack(49) && sample >= 90.
            || clip == 130 && sample >= 90.
            || clip == 137 && sample >= 128.
            || clip == 149 && sample >= 256.;
        if !ended && !early {
            return;
        }
        if matches!(clip, 5..=8) {
            let full = with_state(ctx, |s| s.motion.turn);
            ctx.set_yaw(Angle::from_units(base).offset(full.clamp(-16384, 16384)));
            if full.unsigned_abs() > 16384 {
                start(ctx, clip, 0);
                return;
            }
        }
    }
    if !next(ctx) {
        advance(ctx);
    }
}
