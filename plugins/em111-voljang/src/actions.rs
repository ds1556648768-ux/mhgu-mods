//! Voljang group 0/1/3/4/5 action playback, speeds, steering, sky-dive, charged rush, and parabolic falls.
use crate::target::Target;
use crate::{
    HOP, IDLE, PAUSE, RAGE_END, RAGE_IGNITE, TURN, combat, network, particle, port, request,
    start_clip, with_state,
};
use mhfz_sdk::monster::target::Targeting;
use mhgu_sdk::{
    geometry::Angle,
    monster::{
        ActionId,
        context::{MonsterContext, MotionSegment},
    },
};

const _: () = {
    assert!(port::RAGE_SPEED.to_bits() == port::EMD[32].floats[0].to_bits());
    assert!(port::PARABOLA_Z[0].is_empty());
};

pub(crate) const GROUP3_BASE: u8 = 140;

pub(crate) const fn group3(slot: u8) -> ActionId {
    ActionId::new(3, GROUP3_BASE + slot)
}

pub(crate) fn decode_group3(action: ActionId) -> Option<u8> {
    (action.group == 3 && action.slot >= GROUP3_BASE && action.slot < GROUP3_BASE + 28)
        .then(|| action.slot - GROUP3_BASE)
}

/// Resolve a Vita group-3 slot request. Enraged `3:21` remaps to `3:27` (`80 -> 138`).
pub(crate) fn request_group3(ctx: &MonsterContext<'_>, slot: u8) -> ActionId {
    let resolved = if slot == 21 && ctx.is_enraged() {
        27
    } else {
        slot.min(27)
    };
    group3(resolved)
}

pub(crate) const fn clip(number: u16) -> MotionSegment<'static> {
    MotionSegment {
        clip: number,
        markers: &[],
        transition: MotionSegment::ON_END,
    }
}

const fn until(number: u16, transition: u32) -> MotionSegment<'static> {
    MotionSegment {
        clip: number,
        markers: &[],
        transition,
    }
}

macro_rules! clips {
    ($($number:expr),+ $(,)?) => { const { &[ $(clip($number)),+ ] } }
}

pub(crate) const WAIT: &[MotionSegment<'static>] = clips![1];
pub(crate) const PAUSE_SEQ: &[MotionSegment<'static>] = clips![51];
pub(crate) const HOP_SEQ: &[MotionSegment<'static>] = clips![16];
pub(crate) const RAGE_END_SEQ: &[MotionSegment<'static>] = clips![62];
pub(crate) const FLINCH_SMALL: &[MotionSegment<'static>] = clips![61];
pub(crate) const FLINCH_NORMAL: &[MotionSegment<'static>] = clips![60];
pub(crate) const DEATH_GROUND: &[MotionSegment<'static>] = clips![68, 71];

pub(crate) fn sequence(slot: u8) -> &'static [MotionSegment<'static>] {
    match slot {
        0 => clips![134],
        1 => clips![135],
        2 => clips![136],
        3 => clips![137],
        4 => clips![138],
        5 => clips![139],
        6 => const { &[until(140, 230), clip(141)] },
        8 => clips![144],
        9 => clips![145],
        12 => clips![40, 41],
        13 => clips![42, 88],
        14 => clips![48],
        15 => clips![43, 44],
        16 => clips![86],
        17 => clips![91],
        18 => clips![109],
        21 => clips![80, 81],
        22 => const { &[until(16, 60), clip(48)] },
        24 => clips![108],
        26 => clips![107],
        27 => const { &[until(80, 130), clip(138)] },
        // Custom-driven state machines: 7 (142->3:25), 10 (146->147->3:11),
        // 11 (149->148), 19 (19->20), 20 (92->93), 23 (43->2-tick wait->44), 25 (151->143).
        _ => &[],
    }
}

/// Vita `810919C8` + action-specific motion speed overrides (`actor+2848`).
/// Base = 0.8 (calm) / 0.8 * EMD[32].f16 = 0.92 (enraged). Never re-multiply EMD speed!
pub(crate) fn motion_speed(ctx: &MonsterContext<'_>, action: ActionId, clip: u16) -> f32 {
    if ctx.health().0 == 0 || action.group == 10 || action.group == 11 {
        return 1.0;
    }
    let r = if ctx.is_enraged() {
        port::EMD[32].floats[0]
    } else {
        1.0
    };
    if action == HOP {
        return r;
    }
    if matches!(action, RAGE_IGNITE | RAGE_END | IDLE | PAUSE | TURN) {
        return 0.8 * r;
    }
    match decode_group3(action) {
        Some(0) => 0.8,                        // 3:0 clip 134 fixed 0.8
        Some(6 | 7 | 20 | 25) => 1.0,          // 3:6, 3:7, 3:20, 3:25 fixed 1.0
        Some(2 | 3 | 12 | 14 | 21 | 27) => 0.9 * r, // 136, 137, 40->41, 48, 80->81, 80->138
        Some(22) => {
            if clip == 16 {
                r
            } else {
                0.9 * r
            }
        }
        Some(10) => {
            if with_state(ctx, |s| s.motion.rush_pause_freeze) {
                1e-6 // Freeze pose during 147 pause window (Vita writes 1e-8)
            } else {
                0.8 * r
            }
        }
        _ => 0.8 * r,
    }
}

/// Compute entry blend in GU frames from `MOTION_BLEND` (`824B1540`) + explicit action cuts.
pub(crate) fn blend_frames(action: ActionId, previous: u16, clip: u16) -> f32 {
    // Explicit Vita overrides:
    //   0:19 (85 -> 150 at frame 86): blend 6
    //   3:22 (16 -> 48 at frame 60) and 3:27 (80 -> 138 at frame 130): blend 4
    //   3:25 (151 entry): forced 0 blend
    if action == RAGE_IGNITE && clip == 150 {
        return 6.0;
    }
    if decode_group3(action) == Some(25) && clip == 151 {
        return 0.0;
    }
    if matches!(decode_group3(action), Some(22 | 27)) && matches!(clip, 48 | 138) {
        return 4.0;
    }
    let (entry, _) = port::MOTION_BLEND
        .get(usize::from(clip))
        .copied()
        .unwrap_or((0, 0));
    let (_, exit) = port::MOTION_BLEND
        .get(usize::from(previous))
        .copied()
        .unwrap_or((0, 0));
    let raw = if entry == 0 { exit } else { entry };
    if previous == 0 || raw < 2 {
        0.0
    } else {
        2.0 * f32::from(raw / 2 + 1)
    }
}

#[derive(Default)]
pub struct Motion {
    pub elapsed: f32,
    pub prev_sample: f32,
    pub prev_pos: Option<[f32; 3]>,
    pub stage: u8,
    pub wait_frames: f32,
    pub vy: f32,
    pub rush_pause_freeze: bool,
    pub approach_dist: f32,
    pub approach_stop: f32,
    pub approach_ready: bool,
    pub parabola_t: f32,
    pub parabola_vy: f32,
}

pub(crate) fn on_clip_change(ctx: &MonsterContext<'_>, previous: u16, clip: u16) {
    let pos = ctx.simulation_position();
    with_state(ctx, |s| {
        s.motion.prev_sample = 0.0;
        s.motion.prev_pos = Some(pos);
        if clip != previous {
            s.motion.elapsed = 0.0;
        }
    });
}

/// Update airborne flag for standard actions (`3:1` 135, `3:17` 91, `3:26` 107).
pub(crate) fn update_airborne_window(ctx: &MonsterContext<'_>, action: ActionId, clip: u16) {
    let sample = ctx.character().motion_sample();
    let in_air = match (decode_group3(action), clip) {
        (Some(1), 135) => (72.0..122.0).contains(&sample),
        (Some(17), 91) => (54.0..110.0).contains(&sample),
        (Some(26), 107) => (100.0..152.0).contains(&sample),
        (Some(7 | 25), _) => return, // managed by sky-dive state machine
        _ => false,
    };
    with_state(ctx, |s| s.airborne = in_air);
}

/// Steer yaw and apply `-0.2` root-motion correction for standard group-3 / `1:6` actions.
pub(crate) fn steer_standard(
    ctx: &mut MonsterContext<'_>,
    action: ActionId,
    clip: u16,
    frames: f32,
    speed: f32,
) {
    let sample = ctx.character().motion_sample();
    let pos = ctx.simulation_position();
    let (prev_sample, prev_pos) = with_state(ctx, |s| {
        s.motion.elapsed += frames;
        let ps = core::mem::replace(&mut s.motion.prev_sample, sample);
        let pp = s.motion.prev_pos.replace(pos);
        (ps, pp)
    });
    if !ctx.locally_owned() {
        return;
    }

    // 1:6 and 3:22 clip 16 frames [20, 46): 81699568 applies -0.2 root-motion correction.
    if clip == 16
        && (action == HOP || decode_group3(action) == Some(22))
        && (20.0..46.0).contains(&sample)
        && let Some(prev) = prev_pos
    {
        let dx = pos[0] - prev[0];
        let dz = pos[2] - prev[2];
        let adjusted = [pos[0] - 0.2 * dx, pos[1], pos[2] - 0.2 * dz];
        ctx.set_simulation_position(adjusted);
        with_state(ctx, |s| s.motion.prev_pos = Some(adjusted));
    }

    let ticks = frames * 0.5;
    let inside = |start: f32, end: f32| -> f32 {
        if sample > prev_sample {
            ticks * (sample.min(end) - prev_sample.max(start)).max(0.0) / (sample - prev_sample)
        } else if (start..end).contains(&sample) {
            ticks
        } else {
            0.0
        }
    };

    let rate_per_tick: Option<(f32, f32)> = match (decode_group3(action), clip) {
        // 3:0 clip 134: track 512/tick in [114,122), [144,152), [176,184), [208,216)
        (Some(0), 134) => {
            let active = inside(114.0, 122.0)
                + inside(144.0, 152.0)
                + inside(176.0, 184.0)
                + inside(208.0, 216.0);
            (active > 0.0).then_some((512.0, active))
        }
        // 3:12 clip 40: track 128/tick from frame 54 onward
        (Some(12), 40) => {
            let active = inside(54.0, 9999.0);
            (active > 0.0).then_some((128.0, active))
        }
        // 3:21 / 3:27 clip 80: track 1024/tick before frame 44
        (Some(21 | 27), 80) => {
            let active = inside(0.0, 44.0);
            (active > 0.0).then_some((1024.0, active))
        }
        // 3:22 clip 16 (>=50) & clip 48 (<16): track 256/tick
        (Some(22), 16) => {
            let active = inside(50.0, 9999.0);
            (active > 0.0).then_some((256.0, active))
        }
        (Some(22), 48) => {
            let active = inside(0.0, 16.0);
            (active > 0.0).then_some((256.0, active))
        }
        // 3:23 clip 43: continuous track 128/tick
        (Some(23), 43) => Some((128.0, ticks)),
        _ => None,
    };

    if let Some((rate, active_ticks)) = rate_per_tick
        && let Some(to) = Target::current(ctx)
    {
        let step = (rate * active_ticks * speed.max(0.5)) as u16;
        if step > 0 {
            let heading = Angle::from_units(ctx.yaw());
            let next = heading.step_toward(to.yaw, step);
            if next != heading {
                ctx.set_yaw(next);
            }
        }
    }
}

/// `0:19` Rage Ignition (`85 -> 150`, cut at frame 86 with blend 6 & start frame 2; glow at 150 >= 102).
pub(crate) fn tick_rage_ignite(ctx: &mut MonsterContext<'_>, on_done: impl FnOnce(&mut MonsterContext<'_>)) {
    let entering = ctx.entering_action();
    let stage = with_state(ctx, |s| {
        if entering {
            s.motion.stage = 0;
            s.rage_visual_unlocked = false;
        }
        s.motion.stage
    });
    if entering {
        start_clip(ctx, 85, 0);
        return;
    }
    let sample = ctx.character().motion_sample();
    match stage {
        0 => {
            if sample >= 86.0 || ctx.character().motion_ended() {
                with_state(ctx, |s| s.motion.stage = 1);
                start_clip(ctx, 150, 2);
            }
        }
        _ => {
            if sample >= 102.0 {
                with_state(ctx, |s| s.rage_visual_unlocked = true);
            }
            if ctx.character().motion_ended() {
                on_done(ctx);
            }
        }
    }
}

/// `1:3` Turn (`7`/`8` clips, `816A35A6` / `816A36CA`: rotates in `[2, 30)` at ~1170/tick, repeats if needed).
pub(crate) fn tick_turn(
    ctx: &mut MonsterContext<'_>,
    frames: f32,
    speed: f32,
    on_done: impl FnOnce(&mut MonsterContext<'_>),
) {
    let heading = Angle::from_units(ctx.yaw());
    let entering = ctx.entering_action();
    let target_yaw = entering
        .then(|| Target::current(ctx).map(|b| b.yaw))
        .flatten();

    // Positive delta (0 < diff < 0x8000) -> clip 8 (left turn), negative -> clip 7 (right turn).
    let clip_for = |delta: i16| if delta >= 0 { 8u16 } else { 7u16 };

    let (turn_clip, goal, prev_elapsed, now_elapsed) = with_state(ctx, |s| {
        if entering {
            s.turn_target = target_yaw;
            s.turn_clip = s.turn_target.map_or(8, |t| clip_for(heading.delta_to(t)));
            s.turn_elapsed = 0.0;
        }
        let prev = s.turn_elapsed;
        if !entering {
            s.turn_elapsed = prev + frames * speed;
        }
        (s.turn_clip, s.turn_target, prev, s.turn_elapsed)
    });

    if entering {
        start_clip(ctx, turn_clip, 0);
        return;
    }

    // 816A36CA rotates during sample window [2, 30) at 16384 / 14 per Vita tick (= 585.14 / GU frame).
    let win_start = 2.0f32;
    let win_end = 30.0f32;
    let active_samples = (now_elapsed.min(win_end) - prev_elapsed.max(win_start)).max(0.0);
    if ctx.locally_owned()
        && active_samples > 0.0
        && let Some(target_angle) = goal
    {
        let step = (active_samples * (16384.0 / 28.0)) as u16;
        let facing = heading.step_toward(target_angle, step);
        if facing != heading {
            ctx.set_yaw(facing);
        }
    }

    if ctx.character().motion_ended() {
        let facing = Angle::from_units(ctx.yaw());
        if ctx.locally_owned()
            && let Some(target_angle) = goal
            && facing.delta_to(target_angle).unsigned_abs() > 1820
        {
            let next_clip = clip_for(facing.delta_to(target_angle));
            with_state(ctx, |s| {
                s.turn_clip = next_clip;
                s.turn_elapsed = 0.0;
            });
            start_clip(ctx, next_clip, 0);
            return;
        }
        on_done(ctx);
    }
}

/// `3:7` Sky Leap (`142 -> 3:25`: lifts off at 80, rises `vy=76/tick` at 102 for 20 ticks,
/// vanishes for 15 ticks, teleports XZ to target, then requests `3:25`).
pub(crate) fn tick_sky_leap(ctx: &mut MonsterContext<'_>, frames: f32) {
    let entering = ctx.entering_action();
    let stage = with_state(ctx, |s| {
        if entering {
            s.motion.stage = 0;
            s.motion.wait_frames = 0.0;
            s.airborne = false;
            s.vanished = false;
        }
        s.motion.stage
    });
    if entering {
        start_clip(ctx, 142, 0);
        return;
    }
    let sample = ctx.character().motion_sample();
    match stage {
        0 => {
            if sample >= 80.0 {
                with_state(ctx, |s| {
                    s.airborne = true;
                    s.motion.stage = 1;
                });
            }
        }
        1 => {
            if sample >= 102.0 || ctx.character().motion_ended() {
                with_state(ctx, |s| {
                    s.airborne = true;
                    s.motion.stage = 2;
                    s.motion.wait_frames = 40.0; // 20 Vita ticks
                    s.motion.vy = 76.0;
                });
            }
        }
        2 => {
            // Rise straight up at 76 units/Vita tick (38/GU frame) for 20 ticks.
            if ctx.locally_owned() {
                let mut pos = ctx.simulation_position();
                pos[1] += 38.0 * frames;
                ctx.set_simulation_position(pos);
            }
            let done = with_state(ctx, |s| {
                let expired = s.motion.wait_frames <= 0.0;
                s.motion.wait_frames = (s.motion.wait_frames - frames).max(0.0);
                if expired {
                    s.vanished = true;
                    s.motion.stage = 3;
                    s.motion.wait_frames = 30.0; // 15 Vita ticks vanished
                }
                expired
            });
            let _ = done;
        }
        3 => {
            let ready = with_state(ctx, |s| {
                let expired = s.motion.wait_frames <= 0.0;
                s.motion.wait_frames = (s.motion.wait_frames - frames).max(0.0);
                expired
            });
            if ready && ctx.locally_owned() {
                if let Some(target_pos) = Target::position(ctx) {
                    let pos = ctx.simulation_position();
                    ctx.set_simulation_position([target_pos[0], pos[1], target_pos[2]]);
                }
                request(ctx, group3(25));
            }
        }
        _ => {}
    }
}

/// `3:25` Sky Meteor Drop (`151 -> 143`: sets `cd_meteor=1050` ticks, drops from `ground+8000`
/// at `vy=-360/tick`, reveals after 5 ticks, lands into clip `143`).
pub(crate) fn tick_sky_drop(
    ctx: &mut MonsterContext<'_>,
    frames: f32,
    on_done: impl FnOnce(&mut MonsterContext<'_>),
) {
    let entering = ctx.entering_action();
    let stage = with_state(ctx, |s| {
        if entering {
            s.cd_meteor = 2100.0; // 1050 Vita ticks = 35 s
            s.airborne = true;
            s.vanished = true;
            s.motion.stage = 0;
            s.motion.wait_frames = 10.0; // 5 Vita ticks hidden
            s.motion.vy = -360.0;
        }
        s.motion.stage
    });
    if entering {
        if ctx.locally_owned() {
            let pos = ctx.simulation_position();
            let g = particle::ground_y(ctx, pos, 200.0);
            ctx.set_simulation_position([pos[0], g + 8000.0, pos[2]]);
        }
        start_clip(ctx, 151, 0);
        return;
    }
    match stage {
        0 => {
            let reveal = with_state(ctx, |s| {
                let expired = s.motion.wait_frames <= 0.0;
                s.motion.wait_frames = (s.motion.wait_frames - frames).max(0.0);
                if expired {
                    s.vanished = false;
                }
                expired
            });
            let _ = reveal;
            let mut landed = false;
            if ctx.locally_owned() {
                let mut pos = ctx.simulation_position();
                let g = particle::ground_y(ctx, pos, 200.0);
                pos[1] -= 180.0 * frames; // -360/tick = -180/GU frame
                if pos[1] <= g {
                    pos[1] = g;
                    landed = true;
                }
                ctx.set_simulation_position(pos);
            } else {
                let pos = ctx.simulation_position();
                let g = particle::ground_y(ctx, pos, 200.0);
                if pos[1] <= g + 50.0
                    || network::remote_stage(ctx, group3(25)).is_some_and(|st| st >= 1)
                {
                    landed = true;
                }
            }
            if landed {
                with_state(ctx, |s| {
                    s.vanished = false;
                    s.airborne = false;
                    s.motion.stage = 1;
                });
                start_clip(ctx, 143, 0);
            }
        }
        _ => {
            if ctx.character().motion_ended() {
                on_done(ctx);
            }
        }
    }
}

/// `3:10` Charged Rush Prep (`146 -> 147 -> 3:11`: cut 146->147 at 160, track 1536/tick until 38,
/// freeze pose & wait 30 ticks, then request `3:11`).
pub(crate) fn tick_rush_prep(ctx: &mut MonsterContext<'_>, frames: f32) {
    let entering = ctx.entering_action();
    let stage = with_state(ctx, |s| {
        if entering {
            s.motion.stage = 0;
            s.motion.wait_frames = 0.0;
            s.motion.rush_pause_freeze = false;
        }
        s.motion.stage
    });
    if entering {
        start_clip(ctx, 146, 0);
        return;
    }
    let sample = ctx.character().motion_sample();
    match stage {
        0 => {
            if sample >= 160.0 || ctx.character().motion_ended() {
                with_state(ctx, |s| s.motion.stage = 1);
                start_clip(ctx, 147, 0);
            }
        }
        1 => {
            if sample < 38.0 {
                if ctx.locally_owned()
                    && let Some(to) = Target::current(ctx)
                {
                    let step = (1536.0 * (frames * 0.5)) as u16;
                    let heading = Angle::from_units(ctx.yaw());
                    let next = heading.step_toward(to.yaw, step);
                    if next != heading {
                        ctx.set_yaw(next);
                    }
                }
            } else {
                with_state(ctx, |s| {
                    s.motion.stage = 2;
                    s.motion.rush_pause_freeze = true;
                    s.motion.wait_frames = 60.0; // 30 Vita ticks
                });
            }
        }
        2 => {
            let ready = with_state(ctx, |s| {
                let expired = s.motion.wait_frames <= 0.0;
                s.motion.wait_frames = (s.motion.wait_frames - frames).max(0.0);
                expired
            });
            if ready {
                with_state(ctx, |s| s.motion.rush_pause_freeze = false);
                if ctx.locally_owned() {
                    request(ctx, group3(11));
                }
            }
        }
        _ => {}
    }
}

/// `3:11` Charged Flame Rush (`149 -> 148`: sets `cd_rush=1500` ticks, spawns SDT 26 at entry,
/// rushes at speed `2*EMD[43].f16 = 192/tick`, tracks 256/tick, cuts to 148 when distance spent).
pub(crate) fn tick_rush(
    ctx: &mut MonsterContext<'_>,
    frames: f32,
    on_done: impl FnOnce(&mut MonsterContext<'_>),
) {
    let entering = ctx.entering_action();
    if entering {
        let scale = ctx.character().scale()[0].max(0.5);
        let stop = port::EMD[26].floats[0] * (scale / 1.3); // 700 * scale / 1.3
        let dist = Target::current(ctx).map_or(500.0, |b| (b.distance - stop).max(0.0));
        with_state(ctx, |s| {
            s.cd_rush = 3000.0; // 1500 Vita ticks = 50 s
            s.motion.stage = 0;
            s.motion.approach_dist = dist;
            s.motion.approach_stop = stop;
            s.motion.elapsed = 0.0;
        });
        start_clip(ctx, 149, 0);
        combat::spawn_rush_body(ctx);
        return;
    }
    let stage = with_state(ctx, |s| s.motion.stage);
    match stage {
        0 => {
            // Track target 256/tick and advance forward at 192/tick (= 96/GU frame).
            let rush_speed_per_frame = port::EMD[43].floats[0]; // 96.0/GU frame = 192.0/Vita tick
            if ctx.locally_owned() {
                if let Some(to) = Target::current(ctx) {
                    let step = (256.0 * (frames * 0.5)) as u16;
                    let heading = Angle::from_units(ctx.yaw());
                    let next = heading.step_toward(to.yaw, step);
                    if next != heading {
                        ctx.set_yaw(next);
                    }
                }
                let advance = rush_speed_per_frame * frames;
                let dir = particle::forward_vec(ctx.yaw(), advance);
                let pos = ctx.simulation_position();
                let next_pos = [pos[0] + dir[0], pos[1], pos[2] + dir[2]];
                ctx.set_simulation_position(next_pos);
                let done = with_state(ctx, |s| {
                    s.motion.approach_dist -= advance;
                    s.motion.elapsed += frames;
                    s.motion.approach_dist <= 0.0 || s.motion.elapsed >= 180.0
                });
                if done {
                    with_state(ctx, |s| s.motion.stage = 1);
                    start_clip(ctx, 148, 0);
                    return;
                }
            } else if network::remote_stage(ctx, group3(11)).is_some_and(|st| st >= 1) {
                with_state(ctx, |s| s.motion.stage = 1);
                start_clip(ctx, 148, 0);
                return;
            }
            if ctx.character().motion_ended() {
                start_clip(ctx, 149, 0);
            }
        }
        _ => {
            if ctx.character().motion_ended() {
                on_done(ctx);
            }
        }
    }
}

/// `3:19` Approach Rush (`19 -> 20`: `816A2C1E(800, 100)`, tracks 256/tick, cuts at frame 50 when done).
pub(crate) fn tick_approach_19(
    ctx: &mut MonsterContext<'_>,
    frames: f32,
    on_done: impl FnOnce(&mut MonsterContext<'_>),
) {
    let entering = ctx.entering_action();
    if entering {
        let dist = Target::current(ctx).map_or(800.0, |b| (b.distance - 100.0).max(0.0));
        let pos = ctx.simulation_position();
        with_state(ctx, |s| {
            s.motion.stage = 0;
            s.motion.approach_dist = dist;
            s.motion.approach_stop = 100.0;
            s.motion.approach_ready = dist <= 0.0;
            s.motion.prev_pos = Some(pos);
            s.motion.prev_sample = 0.0;
            s.motion.elapsed = 0.0;
        });
        start_clip(ctx, 19, 0);
        return;
    }
    let stage = with_state(ctx, |s| s.motion.stage);
    match stage {
        0 => {
            let sample = ctx.character().motion_sample();
            let pos = ctx.simulation_position();
            let (sin, cos) = Angle::from_units(ctx.yaw()).sin_cos();
            if ctx.locally_owned()
                && let Some(to) = Target::current(ctx)
            {
                let step = (256.0 * (frames * 0.5)) as u16;
                let heading = Angle::from_units(ctx.yaw());
                let next = heading.step_toward(to.yaw, step);
                if next != heading {
                    ctx.set_yaw(next);
                }
            }
            let cut = with_state(ctx, |s| {
                s.motion.elapsed += frames;
                let prev_s = core::mem::replace(&mut s.motion.prev_sample, sample);
                if let Some(last) = s.motion.prev_pos.replace(pos) {
                    let forward = (pos[0] - last[0]) * sin + (pos[2] - last[2]) * cos;
                    s.motion.approach_dist -= forward.max(0.0);
                }
                if s.motion.approach_dist <= 0.0 || s.motion.elapsed >= 180.0 {
                    s.motion.approach_ready = true;
                }
                s.motion.approach_ready && prev_s < 50.0 && sample >= 50.0
            });
            let remote_cut = !ctx.locally_owned()
                && network::remote_stage(ctx, group3(19)).is_some_and(|st| st >= 1);
            if remote_cut
                || cut
                || (with_state(ctx, |s| s.motion.approach_ready) && ctx.character().motion_ended())
            {
                with_state(ctx, |s| s.motion.stage = 1);
                start_clip(ctx, 20, 0);
            } else if ctx.character().motion_ended() {
                start_clip(ctx, 19, 0);
            }
        }
        _ => {
            if ctx.character().motion_ended() {
                on_done(ctx);
            }
        }
    }
}

/// `3:20` Heavy Charge Slam (`92 -> 93`: fixed speed 1.0, `816A2C1E(800, 500)`, moves at 100/tick
/// from frame 18 onward while tracking 128/tick, cuts to 93 once distance <= 0 and sample >= 18).
pub(crate) fn tick_approach_20(
    ctx: &mut MonsterContext<'_>,
    frames: f32,
    on_done: impl FnOnce(&mut MonsterContext<'_>),
) {
    let entering = ctx.entering_action();
    if entering {
        let dist = Target::current(ctx).map_or(800.0, |b| (b.distance - 500.0).max(0.0));
        with_state(ctx, |s| {
            s.motion.stage = 0;
            s.motion.approach_dist = dist;
            s.motion.approach_stop = 500.0;
            s.motion.elapsed = 0.0;
        });
        start_clip(ctx, 92, 0);
        return;
    }
    let stage = with_state(ctx, |s| s.motion.stage);
    match stage {
        0 => {
            let sample = ctx.character().motion_sample();
            if sample >= 18.0 && ctx.locally_owned() {
                if let Some(to) = Target::current(ctx) {
                    let step = (128.0 * (frames * 0.5)) as u16;
                    let heading = Angle::from_units(ctx.yaw());
                    let next = heading.step_toward(to.yaw, step);
                    if next != heading {
                        ctx.set_yaw(next);
                    }
                }
                let advance = 50.0 * frames; // 100/Vita tick = 50/GU frame
                let dir = particle::forward_vec(ctx.yaw(), advance);
                let pos = ctx.simulation_position();
                ctx.set_simulation_position([pos[0] + dir[0], pos[1], pos[2] + dir[2]]);
                let done = with_state(ctx, |s| {
                    s.motion.approach_dist -= advance;
                    s.motion.elapsed += frames;
                    s.motion.approach_dist <= 0.0 || s.motion.elapsed >= 180.0
                });
                if done {
                    with_state(ctx, |s| s.motion.stage = 1);
                    start_clip(ctx, 93, 0);
                    return;
                }
            } else if !ctx.locally_owned()
                && network::remote_stage(ctx, group3(20)).is_some_and(|st| st >= 1)
            {
                with_state(ctx, |s| s.motion.stage = 1);
                start_clip(ctx, 93, 0);
                return;
            }
            if ctx.character().motion_ended() {
                start_clip(ctx, 92, 0);
            }
        }
        _ => {
            if ctx.character().motion_ended() {
                on_done(ctx);
            }
        }
    }
}

/// `3:23` Tracking Uppercut (`43 -> 2-tick post-decrement wait -> 44`, tracks 128/tick while in stage 0).
/// Matches Vita `decompiled.c:146307-146330` where `*(a1+8) = 2` post-decrements after clip 43 ends.
pub(crate) fn tick_action_23(
    ctx: &mut MonsterContext<'_>,
    frames: f32,
    on_done: impl FnOnce(&mut MonsterContext<'_>),
) {
    if ctx.entering_action() {
        with_state(ctx, |s| {
            s.motion.stage = 0;
            s.motion.wait_frames = 4.0; // 2 Vita ticks post-decremented after clip 43 ends
        });
        start_clip(ctx, 43, 0);
        return;
    }
    let stage = with_state(ctx, |s| s.motion.stage);
    match stage {
        0 => {
            if ctx.locally_owned()
                && let Some(to) = Target::current(ctx)
            {
                let step = (128.0 * (frames * 0.5)) as u16;
                let heading = Angle::from_units(ctx.yaw());
                let next = heading.step_toward(to.yaw, step);
                if next != heading {
                    ctx.set_yaw(next);
                }
            }
            let cut = if !ctx.locally_owned()
                && network::remote_stage(ctx, group3(23)).is_some_and(|st| st >= 1)
            {
                true
            } else if ctx.character().motion_ended() {
                with_state(ctx, |s| {
                    let expired = s.motion.wait_frames <= 0.0;
                    s.motion.wait_frames = (s.motion.wait_frames - frames).max(0.0);
                    expired
                })
            } else {
                false
            };
            if cut {
                with_state(ctx, |s| s.motion.stage = 1);
                start_clip(ctx, 44, 0);
            }
        }
        _ => {
            if ctx.character().motion_ended() {
                on_done(ctx);
            }
        }
    }
}

/// Evaluate Vita `8109208E` vertical parabolic displacement curve (`PARABOLA_Y[0]`) for `4:5` / `5:3`.
/// `vy` is velocity in units per 30 Hz Vita tick; integrating over `ticks = frames * 0.5` yields
/// identical total displacement at both 30 Hz (`frames = 2`) and 60 Hz (`frames = 1`).
fn step_parabola_y(t: &mut f32, vy: &mut f32, frames: f32) -> f32 {
    let curve = port::PARABOLA_Y[0];
    let ticks = frames * 0.5;
    let step_motion = 2.0 * ticks; // clip 66 at speed 1.0 advances 2 motion frames per Vita tick
    if *t > 1.0 {
        if let Some(idx) = curve.iter().position(|&(fr, _)| fr >= *t) {
            if idx > 0 {
                let (f0, v0) = curve[idx - 1];
                let (f1, v1) = curve[idx];
                let df = (f1 - f0).max(1.0);
                // Vita 30 Hz velocity: (v1 - v0) / ((f1 - f0) / 2.0) = 2.0 * (v1 - v0) / df.
                *vy = 2.0 * (v1 - v0) / df;
            }
        } else {
            *vy = (*vy - ticks).max(-50.0);
        }
    }
    *t += step_motion;
    *vy * ticks
}

/// `4:5` Air Fall (`66 -> 67 -> 63 (60 ticks) -> 64`) or `5:3` Air Death (`66 -> 67 -> slain`).
pub(crate) fn tick_air_fall(
    ctx: &mut MonsterContext<'_>,
    frames: f32,
    is_death: bool,
    on_done: impl FnOnce(&mut MonsterContext<'_>),
) {
    let entering = ctx.entering_action();
    if entering {
        with_state(ctx, |s| {
            s.motion.stage = 0;
            s.motion.parabola_t = 0.0;
            s.motion.parabola_vy = 0.0;
            s.motion.wait_frames = 120.0; // 60 Vita ticks on ground for 4:5
            s.vanished = false;
        });
        start_clip(ctx, 66, 0);
        return;
    }
    let stage = with_state(ctx, |s| s.motion.stage);
    match stage {
        0 => {
            // Descending in clip 66 using PARABOLA_Y[0]; snap at Y <= ground + scale*180.
            let scale = ctx.character().scale()[0].max(0.5);
            let mut landed = false;
            if ctx.locally_owned() {
                let dy = with_state(ctx, |s| {
                    step_parabola_y(&mut s.motion.parabola_t, &mut s.motion.parabola_vy, frames)
                });
                let mut pos = ctx.simulation_position();
                let g = particle::ground_y(ctx, pos, 200.0);
                pos[1] += dy;
                if pos[1] <= g + scale * 180.0 {
                    pos[1] = g;
                    landed = true;
                }
                ctx.set_simulation_position(pos);
            } else {
                let pos = ctx.simulation_position();
                let g = particle::ground_y(ctx, pos, 200.0);
                if pos[1] <= g + scale * 180.0 {
                    landed = true;
                }
            }
            if landed {
                with_state(ctx, |s| {
                    s.airborne = false;
                    s.motion.stage = 1;
                });
                start_clip(ctx, 67, 0);
            } else if ctx.character().motion_ended() {
                start_clip(ctx, 66, 0);
            }
        }
        1 => {
            if ctx.character().motion_ended() {
                if is_death {
                    on_done(ctx);
                } else {
                    with_state(ctx, |s| s.motion.stage = 2);
                    start_clip(ctx, 63, 0);
                }
            }
        }
        2 => {
            let done_wait = with_state(ctx, |s| {
                s.motion.wait_frames = (s.motion.wait_frames - frames).max(0.0);
                s.motion.wait_frames <= 0.0
            });
            if ctx.character().motion_ended() {
                if done_wait {
                    with_state(ctx, |s| s.motion.stage = 3);
                    start_clip(ctx, 64, 0);
                } else {
                    start_clip(ctx, 63, 0);
                }
            }
        }
        _ => {
            if ctx.character().motion_ended() {
                on_done(ctx);
            }
        }
    }
}
