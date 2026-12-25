use crate::{port, with_state};
use mhgu_sdk::{
    geometry::Bearing,
    monster::{ActionId, context::MonsterContext},
    particle::{self, Anchor},
};

// Vita 819B7368 applies these native table predicates after updates to the
// actor's stage and break flags. The converter resolves local FMOD indices to
// GU draw groups so the runtime has no dependence on converted mesh ordering.
pub fn update_model(ctx: &mut MonsterContext<'_>, phase: u8) {
    let above_break_gate = phase >= 5;
    let mut mask = u16::from(ctx.tail_detached());
    if above_break_gate {
        for (part, threshold, bit) in [(6, 2, 2), (1, 1, 4), (2, 1, 8)] {
            if ctx.part_break_state(part) >= threshold {
                mask |= bit;
            }
        }
    }
    mask |= if phase >= 3 { 16 } else { 0 };
    mask |= if phase >= 6 { 32 } else { 0 };
    mask |= if phase >= 8 { 64 } else { 0 };
    // 819B7368 uses its zero-based phase >= 5 for the eye socket's
    // bright material. The source renderer treats a slain actor as phase 0.
    let alive = ctx.health().0 > 0;
    if alive && phase >= 3 {
        // Object 10 has its own native visibility gate. Do not repurpose
        // the body-wide phase-3 bit or show either eye material on a corpse.
        mask |= 256;
    }
    if alive && phase >= 6 {
        mask |= 128;
    }
    for &(group, phases, required, forbidden) in port::BODY_GROUPS {
        // Use the generated original stage/break predicates for both socket passes.
        let visible = phases != 0 && mask & required == required && mask & forbidden == 0;
        if ctx.character().draw_group_visible(group) != visible {
            ctx.set_draw_group_visible(group, visible);
        }
    }
    static LAST:core::sync::atomic::AtomicU32=core::sync::atomic::AtomicU32::new(u32::MAX);
    let lit=ctx.character().draw_group_visible(17);
    let eye_dormant=ctx.character().draw_group_visible(port::EYE_DORMANT_DRAW);
    let eye_active=ctx.character().draw_group_visible(port::EYE_ACTIVE_DRAW);
    let key=u32::from(phase)*8+u32::from(lit)+2*u32::from(eye_dormant)+4*u32::from(eye_active);
    if LAST.swap(key,core::sync::atomic::Ordering::Relaxed)!=key {
        forge::log::prelude::info!("23605 R13 eyes phase={phase} socket={lit} dormant={eye_dormant} active={eye_active} requested={}",mask&128!=0);
    }
}

pub fn update_tail(ctx: &mut MonsterContext<'_>, phase: u8, action: ActionId) {
    if !crate::tail_sever::open(ctx, phase) || action.group == 11 || !ctx.locally_owned() || ctx.tail_detached() {
        return;
    }
    if ctx.part_break_stage(port::TAIL_PART).is_some_and(|count| count > 0)
        && let Some(position) = ctx.character().joint_position(port::TAIL_JOINT.into())
    {
        // The source gathering entry has no local offset from this joint.
        ctx.detach_tail(port::TAIL_JOINT, position);
    }
}

pub fn update_effects(ctx: &MonsterContext<'_>, clip: u16, sample: f32) {
    if !sample.is_finite() {
        return;
    }
    // Preserve every original recorded sample, including rows outside the
    // original clip. An overshot sample must not replay beyond a live primary
    // native terminal. This is not a new clock or a change to attack windows.
    let native_end=ctx.character().motion_frame().end;
    let sample=if native_end.is_finite()&&native_end>0.{sample.min(native_end)}else{sample};
    let rows = port::motion_effects(clip);
    let due = with_state(ctx, |state| {
        let start = state.effects;
        state.effects += rows[start..].partition_point(|row| f32::from(row.frame) <= sample);
        &rows[start..state.effects]
    });
    if !crate::battle_visible(ctx) {
        return;
    }
    for row in due {
        let anchor = if row.flags & 2 != 0 {
            let Some(parent) = ctx.character().particle_parent() else {
                continue;
            };
            Anchor::Joint {
                parent,
                joint: row.joint as i16,
                offset: Some(row.offset),
            }
        } else {
            let Some(transform) = ctx.character().joint_transform(row.joint) else {
                continue;
            };
            let position = particle::transform_offset(&transform, row.offset);
            let [x, y, z] = position;
            let position = if row.flags & 8 != 0 {
                [x, ctx.character().floor_at(position).unwrap_or(y), z]
            } else {
                position
            };
            if row.flags & 0x20 != 0 {
                let dir = Bearing::between_xz((0., 0.), (transform[8], transform[10]));
                let pitch = Bearing::between_xz((0., 0.), (-transform[9], dir.distance)).yaw;
                Anchor::RotatedWorld(position, [pitch.units(), dir.yaw.units(), 0])
            } else {
                Anchor::World(position, 0)
            }
        };
        unsafe { crate::particle::burst(row.route, anchor) };
    }
}
