//! Source-clock aura layers and pose-triggered effects.
use super::{fx, joint_on_owner_ground, port, state};
use mhgu_sdk::{monster::context::MonsterContext, particle::Anchor};

// 81B42410 uses a continuous source tick. Advancing past a skipped visual
// period submits one current particle instead of replaying stale particles.
pub(super) fn aura(ctx: &MonsterContext<'_>, clip: Option<u16>, delta: f32) {
    let Some((before, after, special, flight)) = state(ctx, |s| {
        let before = s.aura_age;
        s.aura_age += delta;
        let after = s.aura_age;
        // Common period of the visual and audio layers, in GU frames.
        s.aura_age %= 16560. * 11.;
        (
            before,
            after,
            s.aim.synced.charge.special,
            s.bugs.flight_position(),
        )
    }) else {
        return;
    };
    if ctx.health().0 == 0 {
        return;
    }
    let due =
        |period: u32| (before / (2 * period) as f32) as u32 != (after / (2 * period) as f32) as u32;
    // 81B35D7E uses a common 11-tick period for all live shells, including
    // those still flying while the owner has disappeared into a jump.
    if let Some(position) = flight
        && due(11)
        && ctx.in_active_area()
    {
        crate::sound::plus(ctx, 13, position);
    }
    if clip == Some(182) {
        return;
    }
    // 81B42410: program 243 discharges on two independent source clocks.
    for (period, cue) in [(23, 22), (24, 4)] {
        if due(period) {
            crate::sound::plus(ctx, cue, ctx.character().position());
        }
    }
    if !ctx.in_active_area() || (!due(9) && !due(15) && !(special && due(5))) {
        return;
    }
    let Some(parent) = ctx.character().particle_parent() else {
        return;
    };
    let emit = |route, joint, offset| unsafe {
        port::EFFECTS.emit(
            route,
            Anchor::JointYaw {
                parent,
                joint,
                offset: Some(offset),
                yaw: 0,
            },
        )
    };
    if due(9) {
        for (joint, p) in [
            (port::JOINT_4, [0., 100., 200.]),
            (port::JOINT_4, [0., 150., 50.]),
            (port::JOINT_26, [0., 150., 0.]),
            (port::JOINT_27, [0., 150., -50.]),
        ] {
            emit(port::FX_1230_11, joint, p);
        }
    }
    if due(15) {
        emit(port::FX_1230_16, port::JOINT_4, [0., 100., 50.]);
    }
    if special && due(5) {
        emit(port::FX_1233_15, port::JOINT_4, [0.; 3]);
    }
    if special && due(10) {
        for route in [port::FX_1233_16, port::FX_1233_17] {
            emit(route, port::JOINT_26, [0., -200., 0.]);
        }
    }
}

const fn periodic(f: u32, first: u32, last: u32, interval: u32) -> bool {
    f >= first && f <= last && (f - first).is_multiple_of(interval)
}
pub(super) const fn visual_marker(f: u32) -> bool {
    periodic(f, 62, 86, 4)
        || periodic(f, 36, 60, 4)
        || periodic(f, 138, 178, 4)
        || f == 148
        || periodic(f, 298, 326, 4)
        || periodic(f, 298, 408, 10)
        || f == 438
        || periodic(f, 210, 300, 10)
}
pub(super) const fn telegraph_marker(f: u32) -> bool {
    periodic(f, 10, 100, 10) || periodic(f, 12, 42, 10) || periodic(f, 18, 48, 10)
}
pub(super) fn visuals(ctx: &MonsterContext<'_>, clip: u16, f: u32) {
    if !ctx.in_active_area() {
        return;
    }
    let joint = |id: i16, route| {
        if let Some(p) = ctx.character().joint_position(id as u16) {
            fx(ctx, route, p, 1.);
        }
    };
    if clip == 173 && periodic(f, 62, 86, 4) || clip == 195 && periodic(f, 36, 60, 4) {
        joint(port::JOINT_4, port::FX_1231_24);
    }
    let telegraph_spark = (clip == 199 && periodic(f, 210, 300, 10))
        || (clip == 174 && periodic(f, 10, 100, 10))
        || (matches!(clip, 189 | 194) && periodic(f, 10, 40, 10))
        || (clip == 126 && periodic(f, 12, 42, 10))
        || (clip == 127 && periodic(f, 18, 48, 10));
    if telegraph_spark {
        for id in [
            port::JOINT_8,
            port::JOINT_15,
            port::JOINT_37,
            port::JOINT_43,
        ] {
            joint(id, port::FX_1231_8);
        }
    }
    if clip != 177 {
        return;
    }
    if periodic(f, 138, 178, 4)
        && let Some(p) = joint_on_owner_ground(ctx, port::JOINT_9)
    {
        fx(ctx, port::FX_1231_23, p, 1.);
    }
    if f == 148 {
        fx(ctx, port::FX_1231_30, ctx.simulation_position(), 1.);
    }
    if f == 438
        && let Some(p) = joint_on_owner_ground(ctx, port::JOINT_4)
    {
        fx(ctx, port::FX_1230_21, p, 1.);
    }
    if let Some(parent) = ctx.character().particle_parent() {
        for (due, route) in [
            (periodic(f, 298, 326, 4), port::FX_1231_20),
            (periodic(f, 298, 408, 10), port::FX_1231_21),
        ] {
            if due {
                unsafe {
                    port::EFFECTS.emit(
                        route,
                        Anchor::JointYaw {
                            parent,
                            joint: port::JOINT_21,
                            offset: Some([0., -50., 100.]),
                            yaw: 0,
                        },
                    )
                };
            }
        }
    }
}
