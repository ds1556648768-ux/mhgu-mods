//! The original encounter macro advances only after its requested action ends.
use mhfz_sdk::monster::target::{Targeting, bearing};
use mhgu_sdk::{geometry::Angle, monster::context::MonsterContext, scene::random_u32};

use crate::{Target, flight, routes::{self, Condition, MacroOp}, with_state};

#[derive(Clone, Copy)]
pub struct SourceAction {
    pub group: u8,
    pub slot: u8,
    pub bearing: u16,
    pub arena_target: bool,
}

impl SourceAction {
    pub fn encode(self) -> u32 {
        u32::from(self.group) | (u32::from(self.slot) << 8) | (u32::from(self.bearing) << 16)
    }

    pub fn decode(word: u32, arena_target: bool) -> Option<Self> {
        let group = word as u8;
        (group <= 6).then_some(Self {
            group,
            slot: (word >> 8) as u8,
            bearing: (word >> 16) as u16,
            arena_target,
        })
    }
}

#[derive(Clone, Copy)]
struct Cursor {
    id: u8,
    pc: u16,
    roll: u8,
    reference: [f32; 3],
    temporary_target: Option<[f32; 3]>,
}

#[derive(Default)]
pub struct Brain {
    cursor: Option<Cursor>,
    turn_sample: f32,
    turn_fraction: f32,
}

impl Brain {
    pub fn begin_clip(&mut self, start: u32) {
        self.turn_sample = start as f32;
        self.turn_fraction = 0.;
    }

    pub fn interrupt(&mut self) {
        self.cursor = None;
    }


}

fn distance_sq(from: [f32; 3], to: [f32; 3]) -> f32 {
    let [x, y, z] = core::array::from_fn(|i| to[i] - from[i]);
    x * x + y * y + z * z
}

fn band(from: [f32; 3], to: [f32; 3]) -> usize {
    let distance = distance_sq(from, to);
    routes::DISTANCE_LIMITS.partition_point(|&limit| distance > limit * limit)
}

pub fn next(ctx: &mut MonsterContext<'_>, phase: u8) -> Option<(SourceAction, u16)> {
    let mut cursor = with_state(ctx, |s| s.brain.cursor.take());
    let origin = ctx.simulation_position();
    if cursor.is_none() && flight::is_airborne(ctx) {
        return Some((SourceAction { group: 2, slot: 1, bearing: 0, arena_target: false }, ctx.yaw()));
    }
    if cursor.is_none() {
        with_state(ctx, |s| s.recovery_slot = None);
        if Target::choose(ctx).is_none() {
            // Long airborne scenes can exhaust perception. Only recover an ongoing fight.
            if !with_state(ctx, |s| s.engaged || phase > 1) { return None; }
            let (slot, _) = ctx.hunters_in_area().into_iter().enumerate()
                .filter_map(|(i, p)| Some((i, distance_sq(origin, p?))))
                .min_by(|a,b| a.1.total_cmp(&b.1))?;
            ctx.engage_hunter(slot as u8);
            ctx.track_hunter(slot as u8);
            with_state(ctx, |s| s.recovery_slot = Some(slot));
        }
        let target = Target::position(ctx)?;
        let roll = unsafe { random_u32() } as u8 & 31;
        cursor = Some(Cursor {
            id: routes::selected_macro(phase, band(origin, target), usize::from(roll)),
            pc: 0,
            roll,
            reference: target,
            temporary_target: None,
        });
    }
    let mut cursor = cursor?;
    // A lost target cancels the remainder of its macro. A cached point is
    // an action reference, not evidence of a hunter still in this area.
    let target = Target::position(ctx)?;
    loop {
        let point = cursor.temporary_target.unwrap_or(target);
        let aim = bearing(origin, point);
        let relative = aim.yaw.units().wrapping_sub(ctx.yaw());
        match routes::macro_op(cursor.id, cursor.pc)? {
            MacroOp::Request { group, slot, next } => {
                let debug_pc = cursor.pc;
                let debug_slot = slot;
                cursor.pc = next;
                // 81696E72 snapshots the active target before dispatching 05.
                cursor.reference = point;
                // Native opcode 05 refreshes the actor's random word.
                cursor.roll = unsafe { random_u32() } as u8 & 31;
                let mut slot = routes::request_slot(phase, group, slot, u16::from(cursor.roll));
                if group == 3 && slot == 4 && cursor.temporary_target.is_none() {
                    let height = if aim.distance <= 1000. { 150. }
                        else if aim.distance <= 2000. { 300. } else { 400. };
                    if point[1] - origin[1] > height {
                        slot = 25;
                    }
                }
                with_state(ctx, |s| s.brain.cursor = Some(cursor));
                let source = SourceAction { group, slot, bearing: relative, arena_target: cursor.temporary_target.is_some() };
                crate::debug_hud::selected(ctx,group,debug_slot,source,cursor.id,debug_pc);
                return Some((source, aim.yaw.units()));
            }
            MacroOp::Jump { next } => cursor.pc = next,
            MacroOp::Branch { condition, yes, no } => {
                let passes = match condition {
                    Condition::AngleGe(units) => (relative as i16).unsigned_abs() >= units,
                    Condition::HorizontalLe(range) => aim.distance <= f32::from(range),
                    Condition::DistanceFromReferenceLe(range) => {
                        let range = f32::from(range);
                        distance_sq(origin, cursor.reference) <= range * range
                    }
                    // 819BD51A checks two counters initialized to zero.
                    // The nonzero writers are exclusive to source quest 53189.
                    Condition::QueryReady(query) => matches!(query, 1 | 2),
                    Condition::DistanceBand(index) => band(origin, point) == usize::from(index),
                    Condition::RollBelow(end) => cursor.roll < end,
                };
                cursor.pc = if passes { yes } else { no };
            }
            MacroOp::Tail { id } => { cursor.id = id; cursor.pc = 0; }
            MacroOp::SetTarget { kind, parameter, index, next } => {
                // Native table 825D88E4[1][0] marks the tower centre.
                // Opcode 05 subsequently snapshots that navigation target.
                if (kind, parameter, index) == (2, 1, 0)
                    && let Some(center) = with_state(ctx, |s| s.flight.arena_center)
                {
                    cursor.temporary_target = Some(center);
                }
                cursor.pc = next;
            }
            MacroOp::Return => return None,
        }
    }
}



pub fn cached_target(ctx: &MonsterContext<'_>) -> Option<[f32; 3]> {
    with_state(ctx, |state| state.brain.cursor.map(|cursor| cursor.reference))
}

pub fn after_charge(ctx: &MonsterContext<'_>) -> Option<(SourceAction, u16)> {
    let source = with_state(ctx, |s| s.source)?;
    if source.group != 3 || source.slot != 73 {
        return None;
    }
    let heading = action_aim(ctx, source)?.yaw.units();
    Some((SourceAction {
        group: 3,
        slot: 46,
        bearing: heading.wrapping_sub(ctx.yaw()),
        arena_target: source.arena_target,
    }, heading))
}

pub fn action_aim(ctx: &MonsterContext<'_>, source: SourceAction) -> Option<mhgu_sdk::geometry::Bearing> {
    let point = if source.arena_target {
        with_state(ctx, |state| state.flight.arena_center)
    } else if ctx.locally_owned() {
        Target::position(ctx)
    } else {
        ctx.primary_target_position()
    }?;
    Some(bearing(ctx.simulation_position(), point))
}

// Source common turn helper 816A35A6 snapshots the target heading at entry.
// 816A36CA uses that fixed heading across both near and side animations.
fn turn_goal(ctx: &MonsterContext<'_>) -> Option<u16> {
    with_state(ctx, |s| s.heading)
}

// Original source turn table 825D7F84/FA0/FBC supplies angular units;
// original MOT counts (convert-final.log) give terminal sample N-1.
// 816A36CA angular quantum: units / (motion_span * 0.5) * speed.
fn turn_quantum(ctx: &MonsterContext<'_>, slot: u8, clip: u16, phase: u8) -> Option<u16> {
    let (_, near, left, right) = routes::turn_clips(slot)?;
    if clip != near && clip != left && clip != right { return None; }
    let units = if slot == 15 { 32768. } else { 16384. };
    let span = match clip {
        2 | 136 => 58.,
        5 | 6 => 70.,
        7 | 8 => 48.,
        119 | 120 => 92.,
        _ => return None,
    };
    Some((units / (span * 0.5) * crate::motion_speed(ctx, phase, clip)) as u16)
}

// Exact wrapped comparison at 816A3790/37F0 (negative equality included,
// positive equality excluded). This avoids a spurious second near clip.
fn turn_aligned(relative: u16, quantum: u16) -> bool {
    u32::from(relative.wrapping_add(quantum)) < u32::from(quantum) * 2
}

pub fn turn(ctx: &mut MonsterContext<'_>, action: Option<SourceAction>, clip: u16, sample: f32, frames: f32) {
    let Some(action) = action else { return };
    if !sample.is_finite() {
        return;
    }
    let delta = with_state(ctx, |state| {
        let delta = (sample - state.brain.turn_sample).max(0.);
        state.brain.turn_sample = sample;
        delta
    });
    if delta == 0. {
        return;
    }
    let partial = |span: f32, units: f32| {
        let previous = ((sample - delta).clamp(0., span) * units / span) as i32;
        let now = (sample.clamp(0., span) * units / span) as i32;
        now - previous
    };
    let scripted_turn = match (action.group, action.slot, clip) {
        (3, 6, 43) | (3, 37, 43) => Some((-256. * frames) as i32),
        (3, 6, 42) | (3, 37, 42) => Some((256. * frames) as i32),
        (3, 58, 157) => Some(partial(50., 32768.)),
        (1, 18, 145) => Some(partial(74., -16384.)),
        (1, 19, 146) => Some(partial(74., 16384.)),
        _ => None,
    };
    if let Some(turn) = scripted_turn {
        ctx.set_yaw(Angle::from_units(ctx.yaw().wrapping_add(turn as u16)));
        return;
    }
    if action.group != 1 {
        return;
    }
    let phase = with_state(ctx, |s| s.phase);
    let Some(quantum) = turn_quantum(ctx, action.slot, clip, phase) else { return };
    let Some(goal) = turn_goal(ctx) else { return };
    // Source 816A3786 skips rotation at actual terminal receipt or the
    // table's explicit check sample (110 for 1:3; zero for 1:5/15).
    if ctx.character().motion_ended() || (action.slot == 3 && sample >= 110.) { return; }
    let ticks = with_state(ctx, |s| {
        s.brain.turn_fraction += frames.max(0.) * 0.5;
        let ticks = s.brain.turn_fraction as u32;
        s.brain.turn_fraction -= ticks as f32;
        ticks
    });
    for _ in 0..ticks {
        let yaw = ctx.yaw();
        let relative = goal.wrapping_sub(yaw);
        if turn_aligned(relative, quantum) {
            ctx.set_yaw(Angle::from_units(goal));
            break;
        }
        let next = if relative < 32768 { yaw.wrapping_add(quantum) }
            else { yaw.wrapping_sub(quantum) };
        ctx.set_yaw(Angle::from_units(next));
    }
}

pub fn turn_continuation(ctx: &MonsterContext<'_>, clip: u16) -> Option<crate::playback::Step> {
    let (phase, action) = with_state(ctx, |state| (state.phase, state.source));
    let action = action?;
    if action.group != 1 {
        return None;
    }
    let quantum = turn_quantum(ctx, action.slot, clip, phase)?;
    let relative = turn_goal(ctx)?.wrapping_sub(ctx.yaw());
    if turn_aligned(relative, quantum) {
        forge::log::prelude::info!("23605 R32 source turn done slot={} clip={clip} relative={relative} quantum={quantum}",action.slot);
        return None;
    }
    // Only unfinished source turns re-enter the original near/side table;
    // near clips are not special-cased into a no-rotation idle animation.
    let step = routes::action_steps(phase, action.group, action.slot, relative).first()?;
    forge::log::prelude::info!("23605 R32 source turn continue slot={} clip={clip} relative={relative} quantum={quantum} next={}",action.slot,step.clip);
    Some(crate::playback::Step::from_source(step))
}
