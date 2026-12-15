use crate::target::Target;
use crate::{actions, advance, begin_clip, combat, port::*, with_state};
use mhfz_sdk::monster::target::Targeting;
use mhgu_sdk::{
    geometry::Angle,
    monster::context::{MonsterContext, MotionSegment},
};

#[derive(Default)]
pub(super) struct Flight {
    height: f32,
    rise_elapsed: f32,
    dive_started: bool,
    descent: Descent,
    pub airborne: bool,
    landing_speed: f32,
    landing_time: Option<f32>,
    landing_sample: f32,
}

#[derive(Default)]
struct Descent {
    vertical: f32,
    forward: f32,
    yaw: Angle,
    fraction: f32,
}

fn segment(clip: u16, transition: u32) -> MotionSegment<'static> {
    MotionSegment {
        clip,
        transition,
        markers: combat::markers(clip),
    }
}

fn terrain(ctx: &MonsterContext<'_>, [x, y, z]: [f32; 3]) -> f32 {
    ctx.character()
        .floor_at([x, y + 500., z])
        .unwrap_or_else(|| ctx.ground_height())
}

// 81D50716 ascends during 106, holds altitude during 107, then hands off to
// 81D5097E, which applies downward and forward velocity until the floor.
pub(super) fn tick(ctx: &mut MonsterContext<'_>, frames: f32) {
    let [hover_ticks, hover_turn, ..] = EMD[107].shorts;
    let [dive_ticks, dive_start, ..] = EMD[108].shorts;
    let current = with_state(ctx, |s| s.audio.clip);
    let sample = ctx.character().motion_sample();
    let owned = ctx.locally_owned();
    let mut pose = ctx.simulation_position();
    let mut heading = Angle::from_units(ctx.yaw());
    let dt = frames * 0.5;
    let ground = terrain(ctx, pose);
    let target = Target::current(ctx);
    let enter = ctx.entering_action();
    let ended = !enter && ctx.character().motion_ended();

    let hover = actions::after_end(ctx, 107, hover_ticks);
    let diving = with_state(ctx, |s| {
        let f = &mut s.flight;
        if enter {
            *f = Flight {
                height: ground,
                // 81D50716 calls 8168CC3E(2) before requesting clip 106.
                airborne: true,
                ..Flight::default()
            };
            return false;
        }
        match current {
            106 => {
                let [start, end, ..] = EMD[106].shorts;
                let ticks = f32::from((end - start) / 2);
                // 81D50716 checks the start sample, then counts simulation ticks.
                // Faster playback shortens the ascent before clip 107 takes over.
                if sample >= f32::from(start) && !ended {
                    f.rise_elapsed = (f.rise_elapsed + dt).min(ticks - 1.);
                }
                let t = f.rise_elapsed;
                let v = EMD[106].floats[0] / ticks;
                pose[1] = f.height + t * v + (t * (t - 1.)).max(0.) * v / 30.;
            }
            107 => {
                pose[1] = f.height.max(ground);
                if s.motion.ended_for.is_none()
                    && let Some(target) = target.filter(|to| to.distance >= 100.)
                {
                    heading = heading.step_toward(target.yaw, (f32::from(hover_turn) * dt) as u16);
                }
            }
            108 => {
                pose[1] = f.height;
                if f.dive_started {
                    return true;
                }
                f.dive_started = sample >= f32::from(dive_start) || ended;
            }
            _ => return false,
        }
        false
    });

    let landed = if diving {
        descend(ctx, frames, -0.02)
    } else {
        if owned && !enter && matches!(current, 106..=108) {
            pose[1] = pose[1].max(ground);
            ctx.set_simulation_position(pose);
            ctx.set_yaw(heading);
        }
        false
    };
    let waiting = u32::MAX - 1;
    let segments = [
        segment(106, MotionSegment::ON_END),
        segment(107, hover),
        segment(108, if landed { 0 } else { waiting }),
        segment(109, MotionSegment::ON_END),
        segment(51, MotionSegment::ON_END),
    ];
    actions::play(
        ctx,
        &segments,
        |ctx, clip| {
            if clip == 107 {
                with_state(ctx, |s| s.flight.height = pose[1]);
            } else if clip == 108 {
                let [min, max, ..] = EMD[108].floats;
                let distance = target.map_or(min, |to| to.distance).clamp(min, max);
                with_state(ctx, |s| {
                    s.flight.height = pose[1];
                    s.flight.descent = Descent {
                        vertical: -(pose[1] - ground).max(0.) / f32::from(dive_ticks),
                        forward: distance * 0.8 / f32::from(dive_ticks),
                        yaw: Angle::from_units(ctx.yaw()),
                        fraction: 0.,
                    };
                });
            }
            begin_clip(ctx, clip)
        },
        combat::tick,
        advance,
    );
}

// FZ 2:1 (81D4FDCC): descend through clip 15, settle for 31 ticks, then play 19.
pub(super) fn land(ctx: &mut MonsterContext<'_>, frames: f32) {
    let [x, y, z] = ctx.simulation_position();
    let ground = terrain(ctx, [x, y, z]);
    let sample = ctx.character().motion_sample();
    let entering = ctx.entering_action();
    let descending = with_state(ctx, |s| s.audio.clip == 15);
    let [speed, accel, ..] = EMD[19].floats;
    let dt = frames * 0.5;
    let (height, landed) = with_state(ctx, |s| {
        let f = &mut s.flight;
        if entering {
            f.airborne = true;
            f.landing_speed = speed;
            f.landing_time = None;
            f.landing_sample = 0.;
            let mut excess = y - ground - 1000.;
            while excess > 0. && f.landing_speed > -200. {
                f.landing_speed -= accel;
                excess += f.landing_speed;
            }
        } else if descending {
            let height = (y + f.landing_speed * dt).max(ground);
            if let Some(elapsed) = &mut f.landing_time {
                *elapsed += dt;
                if *elapsed >= 31. {
                    f.airborne = false;
                    return (ground, true);
                }
            } else {
                f.landing_speed = (f.landing_speed + accel * dt).min(speed);
                let crossed = |stamp| f.landing_sample < stamp && sample >= stamp;
                if height < ground + 630.
                    && (crossed(10.) || crossed(86.) || crossed(160.) || height == ground)
                {
                    f.landing_speed = ((ground - height) / 30.).min(speed);
                    f.landing_time = Some(0.);
                }
            }
            f.landing_sample = sample;
            return (height, false);
        }
        (y, false)
    });
    if ctx.locally_owned() && descending && !entering {
        ctx.set_simulation_position([x, height, z]);
    }
    let segments = [
        segment(15, if landed { 0 } else { u32::MAX - 1 }),
        segment(19, MotionSegment::ON_END),
    ];
    actions::play(ctx, &segments, begin_clip, combat::tick, advance);
}

// 81698346 moves first and adds acceleration once per 30 Hz tick. Test
// the floor at each new position, even when a large step spans touchdown.
fn descend(ctx: &mut MonsterContext<'_>, frames: f32, acceleration: f32) -> bool {
    let mut pos = ctx.simulation_position();
    let mut motion = with_state(ctx, |s| {
        pos[1] = s.flight.height;
        core::mem::take(&mut s.flight.descent)
    });
    let (sin, cos) = motion.yaw.sin_cos();
    let mut remaining = frames * 0.5;
    let mut landed = false;
    while remaining > 0. {
        let dt = remaining.min(1. - motion.fraction);
        let distance = motion.forward * dt;
        let next = [pos[0] + sin * distance, pos[1], pos[2] + cos * distance];
        if distance != 0. && ctx.terrain_blocks_path(pos, next) != Some(true) {
            pos = next;
        }
        let floor = terrain(ctx, pos);
        pos[1] += motion.vertical * dt;
        if pos[1] <= floor {
            pos[1] = floor;
            landed = true;
            break;
        }
        remaining -= dt;
        motion.fraction += dt;
        if motion.fraction >= 1. {
            motion.fraction = 0.;
            motion.vertical += acceleration;
        }
    }
    with_state(ctx, |s| {
        s.flight.height = pos[1];
        s.flight.airborne = !landed;
        s.flight.descent = motion;
    });
    ctx.set_simulation_position(pos);
    landed
}

fn start_fall(ctx: &MonsterContext<'_>) {
    with_state(ctx, |s| {
        let f = &mut s.flight;
        f.height = ctx.simulation_position()[1];
        // 81D50F54 / 81D56BC2 clamp +1132 from above and leave +1136
        // untouched. A dive already has both velocities on entering 108.
        if s.audio.clip != 108 {
            f.descent = Descent::default();
        }
        f.descent.vertical = f.descent.vertical.min(EMD[131].floats[0]);
        f.descent.yaw = Angle::from_units(ctx.yaw());
        f.descent.fraction = 0.;
    });
}

// 81D4E4DE air stagger selects group 4 slot 8.
pub(super) fn flinch(ctx: &mut MonsterContext<'_>, frames: f32) {
    let grounded = !ctx.entering_action()
        && with_state(ctx, |s| s.audio.clip == 131)
        && descend(ctx, frames, EMD[131].floats[1]);
    let queued = ctx.current_action().slot == 37;
    let segments = [
        segment(131, if grounded { 0 } else { u32::MAX - 1 }),
        segment(133, MotionSegment::ON_END),
        segment(70, actions::after_end(ctx, 70, EMD[131].shorts[1])),
        segment(71, MotionSegment::ON_END),
    ];
    actions::play(
        ctx,
        if queued { &segments[..2] } else { &segments },
        |ctx, clip| {
            if clip == 131 {
                start_fall(ctx);
            }
            begin_clip(ctx, clip)
        },
        combat::tick,
        crate::control::recover,
    );
}

// Vita 81D56BC2, group 5 slot 2: midair death, free fall, ground impact and corpse.
pub(super) fn death(ctx: &mut MonsterContext<'_>, frames: f32) {
    let grounded =
        with_state(ctx, |s| s.audio.clip == 132) && descend(ctx, frames, EMD[131].floats[1]);
    let segments = [
        segment(131, MotionSegment::ON_END),
        segment(132, if grounded { 0 } else { u32::MAX - 1 }),
        segment(133, EMD[134].shorts[0] as u32),
        segment(134, MotionSegment::ON_END),
    ];
    ctx.tick_motion_sequence_with(
        0,
        &segments,
        |ctx, clip| {
            if clip == 131 {
                start_fall(ctx);
            }
            begin_clip(ctx, clip)
        },
        combat::tick,
        |_| {},
    );
    if with_state(ctx, |s| s.audio.clip == 134) {
        ctx.finish_slain_motion();
    }
}
