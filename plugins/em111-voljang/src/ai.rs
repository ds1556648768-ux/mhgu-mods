//! Exact Vita 301/302 combat selector and stateful `MacroOp` interpreter (0..=26).
use crate::target::Target;
use crate::{
    port::{ACTION_MACROS, DISTANCE_LIMITS, MacroOp, SELECTOR},
    with_state,
};
use mhfz_sdk::monster::target::Targeting;
use mhgu_sdk::{
    geometry::{Angle, Bearing},
    monster::context::MonsterContext,
    scene::random_u32,
};

#[derive(Default)]
pub struct AiState {
    /// Vita `actor+1096`: 16-bit selection RNG register incremented by opcode `84` (`BumpRng`).
    rng: u16,
    /// Active action macro continuation `(macro_id, next_pc)`.
    active: Option<(u8, u8)>,
}

impl AiState {
    pub fn clear(&mut self) {
        self.active = None;
    }
}

/// Map `(distance_3d, abs_angle_u16, target_airborne)` onto one of the 8 Voljang selector buckets A..=H.
pub fn bucket(distance_3d: f32, abs_angle: u16, target_airborne: bool) -> usize {
    // 816ABB2E / 8169C81C: threshold equality falls into the nearer band (`<=`).
    let band = DISTANCE_LIMITS.partition_point(|&limit| distance_3d > limit);
    match band {
        0 => {
            if target_airborne {
                0 // A: d <= 600, airborne hunter (9B)
            } else if abs_angle >= 0x4000 {
                1 // B: d <= 600, angle >= 90 deg
            } else {
                2 // C: d <= 600, angle < 90 deg
            }
        }
        1 => {
            if abs_angle >= 0x4000 {
                3 // D: 600 < d <= 1200, angle >= 90 deg
            } else {
                4 // E: 600 < d <= 1200, angle < 90 deg
            }
        }
        2 => 5, // F: 1200 < d <= 2700
        3 => 6, // G: 2700 < d <= 5000
        _ => 7, // H: d > 5000
    }
}

/// Evaluate live target geometry for the selector and macro branches.
struct Probe {
    distance_3d: f32,
    abs_angle: u16,
    rel_yaw: u16,
    airborne: bool,
    enraged: bool,
}

fn probe(ctx: &MonsterContext<'_>, (to, dy): (Bearing, f32)) -> Probe {
    let distance_3d = Bearing::between_xz((0.0, 0.0), (to.distance, dy)).distance;
    let actor_yaw = ctx.yaw();
    let target_yaw = to.yaw.units();
    let abs_angle = Angle::from_units(actor_yaw).delta_to(to.yaw).unsigned_abs();
    // 816AB6B2 (opcode 78): unsigned `uint16(targetYaw - actorYaw)` in `[lo, hi]`.
    let rel_yaw = target_yaw.wrapping_sub(actor_yaw);
    Probe {
        distance_3d,
        abs_angle,
        rel_yaw,
        airborne: Target::primary_is_airborne(ctx),
        enraged: ctx.is_enraged(),
    }
}

struct MacroStep {
    request: (u8, u8),
    continuation: Option<(u8, u8)>,
}

/// Execute `ACTION_MACROS[macro_id]` from `pc` until it emits a `(group, slot)` request or returns.
fn step_macro(
    macro_id: u8,
    mut pc: u8,
    p: &Probe,
    cd_rush: f32,
    cd_meteor: f32,
    rng: &mut u16,
) -> Option<MacroStep> {
    let ops = *ACTION_MACROS.get(usize::from(macro_id))?;
    let mut fuel = 64u8;
    while (usize::from(pc) < ops.len()) && fuel > 0 {
        fuel -= 1;
        match ops[usize::from(pc)] {
            MacroOp::Request(group, slot) => {
                let next_pc = pc + 1;
                return Some(MacroStep {
                    request: (group, slot),
                    continuation: (usize::from(next_pc) < ops.len()).then_some((macro_id, next_pc)),
                });
            }
            MacroOp::JumpIfNotAngle { threshold, target } => {
                pc = if p.abs_angle >= threshold {
                    pc + 1
                } else {
                    target
                };
            }
            MacroOp::JumpIfNotRage { target } => {
                pc = if p.enraged { pc + 1 } else { target };
            }
            MacroOp::JumpIfNotDistLe { dist, target } => {
                pc = if p.distance_3d <= f32::from(dist) {
                    pc + 1
                } else {
                    target
                };
            }
            MacroOp::JumpIfNotRelYaw { lo, hi, target } => {
                let in_range = if lo <= hi {
                    p.rel_yaw >= lo && p.rel_yaw <= hi
                } else {
                    p.rel_yaw >= lo || p.rel_yaw <= hi
                };
                pc = if in_range { pc + 1 } else { target };
            }
            MacroOp::JumpIfNotQuery { query, target } => {
                // 8109975C: query 1 => cd_rush (+1346) <= 0, query 2 => cd_meteor (+1348) <= 0.
                let ok = match query {
                    1 => cd_rush <= 0.0,
                    2 => cd_meteor <= 0.0,
                    _ => false,
                };
                pc = if ok { pc + 1 } else { target };
            }
            MacroOp::Jump { target } => pc = target,
            MacroOp::BumpRng => {
                *rng = rng.wrapping_add(1);
                pc += 1;
            }
        }
    }
    None
}

/// Resume an in-progress action macro (e.g. Macro 21 after `3:27` or Macro 26 after `1:3`).
/// Evaluates live target geometry just like Vita's `816AA9C0` interpreter.
pub fn next_continuation(ctx: &MonsterContext<'_>) -> Option<(u8, u8)> {
    let p = probe(ctx, Target::geometry(ctx)?);
    with_state(ctx, |s| {
        let (macro_id, pc) = s.ai.active.take()?;
        let step = step_macro(
            macro_id,
            pc,
            &p,
            s.synced.cd_rush,
            s.synced.cd_meteor,
            &mut s.ai.rng,
        )?;
        s.ai.active = step.continuation;
        Some(step.request)
    })
}

/// Choose a new primary target and select the next `(group, slot)` request from EMD 301/302.
/// If a macro hits `BumpRng` (cooldown query failed on Macro 8 or 10) and returns without a request,
/// loops with the incremented `rng & 31` just like Vita's `root[0][3]` interpreter.
pub fn select(ctx: &mut MonsterContext<'_>) -> Option<(u8, u8)> {
    let chosen = Target::choose(ctx)?;
    let p = probe(ctx, chosen);
    let roll = (unsafe { random_u32() } & 0xFFFF) as u16;
    with_state(ctx, |s| {
        s.ai.active = None;
        s.ai.rng = roll;
        let phase = usize::from(p.enraged);
        let b = bucket(p.distance_3d, p.abs_angle, p.airborne);
        for _ in 0..32 {
            let slot = SELECTOR[phase][b][usize::from(s.ai.rng & 31)];
            if let Some(step) = step_macro(
                slot,
                0,
                &p,
                s.synced.cd_rush,
                s.synced.cd_meteor,
                &mut s.ai.rng,
            ) {
                s.ai.active = step.continuation;
                return Some(step.request);
            }
        }
        None
    })
}
