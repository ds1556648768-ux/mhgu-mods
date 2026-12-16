//! Dalamadur blue-flame proximity heat aura (MH4U `0x774AA8`, `0x689C08`, `0xB2F73C`).
//!
//! - Mode 0 (Enraged): logical bone `4`, local `(0, -500, 1100)`, radius `1250 * scale`.
//! - Mode 1 (`clip == 3`, or `clip == 516` at sample `>= 400`): logical bone `101`,
//!   local `(500, 1300, -700)`, radius `1700 * scale`.
//! - Deals `-1` HP every `22` frames (`11` with Heat Surge) via `Hunter::deal_environment_damage(1)`,
//!   skipping hunters with GU heat immunity or Felyne Fur Coating (`food skill 24`).
use super::{
    effects::Effect,
    encounter::{dist_sq, transform_point},
};
use mhgu_sdk::{hunter::Hunter, monster::context::MonsterContext, particle::Anchor};

const NORMAL_INTERVAL: f32 = 22.0;
const SURGE_INTERVAL: f32 = 11.0;

pub(super) struct HeatState {
    tick_timer: f32,
    fx: Option<Effect>,
    bone: u16,
}

impl HeatState {
    pub(super) const EMPTY: Self = Self {
        tick_timer: 0.0,
        fx: None,
        bone: 0,
    };
}

pub fn reset(pair: &super::Pair) {
    pair.heat.with(|h| {
        h.tick_timer = 0.0;
        h.fx = None;
    });
}

pub fn update(ctx: &MonsterContext<'_>, clip: u16, sample: f32, dt: f32) {
    let pair = crate::pair(ctx);
    let (enraged, dead) = pair.encounter.with(|e| (e.synced.enraged, e.is_dead()));
    if dead {
        reset(pair);
        return;
    }

    // Mode 0 (enraged) overrides Mode 1 (`clip == 3` directly, or `clip == 516` at sample >= 400),
    // matching MH4U `0x774AA8`.
    let active_mode: Option<u8> = if enraged {
        Some(0)
    } else if clip == 3 || (clip == 516 && sample >= 400.0) {
        Some(1)
    } else {
        None
    };

    let Some(mode) = active_mode else {
        reset(pair);
        return;
    };

    let (logical_bone, local_center, base_radius): (u16, [f32; 3], f32) = if mode == 0 {
        (4, [0.0, -500.0, 1100.0], 1250.0)
    } else {
        (101, [500.0, 1300.0, -700.0], 1700.0)
    };
    let Some(mat) = ctx.character().joint_transform(logical_bone) else {
        pair.heat.with(|h| h.fx = None);
        return;
    };
    let center = transform_point(&mat, local_center);
    let scale = ctx.character().scale()[0].max(0.1);
    let radius = base_radius * scale;

    // MH4U 0x326C40 / 0x326A6C retain one generator while its mask is unchanged.
    let visible = ctx.in_active_area();
    let needs_fx = pair.heat.with(|h| {
        if !visible || h.bone != logical_bone {
            h.fx = None;
            h.bone = logical_bone;
        }
        visible && !h.fx.as_ref().is_some_and(Effect::live)
    });
    if needs_fx && let Some(parent) = ctx.character().particle_parent() {
        let route = if mode == 0 {
            pair.assets.heat_fx[0]
        } else {
            pair.assets.heat_fx[1]
        };
        let fx = Effect::spawn(
            ctx,
            route,
            Anchor::Joint {
                parent,
                joint: logical_bone as i16,
                offset: Some(local_center),
            },
        );
        pair.heat.with(|h| h.fx = fx);
    }

    // Apply environmental heat drain locally to the local quest hunter in the same area.
    let Some(hunter) = (unsafe { Hunter::local() }) else {
        return;
    };
    if !hunter.is_quest() || hunter.area() != ctx.character().area() {
        return;
    }
    if unsafe { !hunter.is_alive() || hunter.has_heat_immunity() || hunter.has_food_skill(24) } {
        return;
    }

    let hpos = hunter.character().position();
    if dist_sq(hpos, center) > radius * radius {
        pair.heat.with(|h| h.tick_timer = 0.0);
        return;
    }

    let interval = if unsafe { hunter.has_heat_surge() } {
        SURGE_INTERVAL
    } else {
        NORMAL_INTERVAL
    };
    let should_tick = pair.heat.with(|h| {
        h.tick_timer += dt;
        if h.tick_timer >= interval {
            h.tick_timer -= interval;
            true
        } else {
            false
        }
    });
    if should_tick {
        unsafe { hunter.deal_environment_damage(1) };
    }
}
