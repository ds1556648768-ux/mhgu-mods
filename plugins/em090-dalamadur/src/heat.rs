//! Dalamadur blue-flame proximity heat aura (MH4U `0x774AA8`, `0x689C08`, `0xB2F73C`).
//!
//! - Mode 0 (Enraged): logical bone `4`, local `(0, -500, 1100)`, radius `1250 * scale`.
//! - Mode 1 (`clip == 3`, or `clip == 516` at sample `>= 400`): logical bone `101`,
//!   local `(500, 1300, -700)`, radius `1700 * scale`.
//! - Deals `-1` HP every `22` frames (`11` with Heat Surge) via `Hunter::deal_environment_damage(1)`,
//!   skipping hunters with GU heat immunity or Felyne Fur Coating (`food skill 24`).
use crate::{
    port,
    shared::{ENCOUNTER, dist_sq, transform_point},
};
use mhgu_sdk::{hunter::Hunter, monster::context::MonsterContext, particle::Anchor, sync::Shared};

const NORMAL_INTERVAL: f32 = 22.0;
const SURGE_INTERVAL: f32 = 11.0;
const FX_REFRESH_INTERVAL: f32 = 45.0;

struct HeatState {
    tick_timer: f32,
    fx_timer: f32,
}

static HEAT: Shared<HeatState> = Shared::new(HeatState {
    tick_timer: 0.0,
    fx_timer: 0.0,
});

pub fn reset() {
    HEAT.with(|h| {
        h.tick_timer = 0.0;
        h.fx_timer = 0.0;
    });
}

pub fn update(ctx: &MonsterContext<'_>, clip: u16, sample: f32, dt: f32) {
    let (enraged, dead) = ENCOUNTER.with(|e| (e.enraged, e.is_dead()));
    if dead {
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
        HEAT.with(|h| h.tick_timer = 0.0);
        return;
    };

    let (logical_bone, local_center, base_radius): (u16, [f32; 3], f32) = if mode == 0 {
        (4, [0.0, -500.0, 1100.0], 1250.0)
    } else {
        (101, [500.0, 1300.0, -700.0], 1700.0)
    };
    let Some(mat) = ctx.character().joint_transform(logical_bone) else {
        return;
    };
    let center = transform_point(&mat, local_center);
    let scale = ctx.character().scale()[0].max(0.1);
    let radius = base_radius * scale;

    // Emit blue-flame aura VFX (`em024_016`) periodically while aura is active.
    let emit_fx = HEAT.with(|h| {
        h.fx_timer -= dt;
        if h.fx_timer <= 0.0 {
            h.fx_timer = FX_REFRESH_INTERVAL;
            true
        } else {
            false
        }
    });
    if emit_fx && let Some(parent) = ctx.character().particle_parent() {
        unsafe {
            port::EFFECTS.emit(
                port::FX_EM024_016,
                Anchor::Joint {
                    parent,
                    joint: logical_bone as i16,
                    offset: Some(local_center),
                },
            );
        }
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
        HEAT.with(|h| h.tick_timer = 0.0);
        return;
    }

    let interval = if unsafe { hunter.has_heat_surge() } {
        SURGE_INTERVAL
    } else {
        NORMAL_INTERVAL
    };
    let should_tick = HEAT.with(|h| {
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
