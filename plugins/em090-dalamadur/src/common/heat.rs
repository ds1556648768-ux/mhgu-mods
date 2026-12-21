//! Dalamadur blue-flame proximity heat aura (MH4U `0x774AA8`, `0x689C08`, `0xB2F73C`).
//!
//! - Mode 0 (Enraged): logical bone `4`, local `(0, -500, 1100)`, radius `1250 * scale`.
//! - Mode 1 (`clip == 3`, or `clip == 516` at sample `< 400`): logical bone `101`,
//!   local `(500, 1300, -700)`, radius `1700 * scale`.
//! - Deals `-1` HP every `22` frames (`11` with Heat Surge) via `Hunter::deal_environment_damage(1)`,
//!   subject to heat immunity. The ground and aura share the hunter countdown.
use super::{
    effects::Effect,
    encounter::{dist_sq, transform_point},
};
use mhgu_sdk::{hunter::Hunter, monster::context::MonsterContext, particle::Anchor};

const NORMAL_INTERVAL: f32 = 22.0;
const SURGE_INTERVAL: f32 = 11.0;

pub(super) struct HeatState {
    pulse: u8,
    mode: u8,
    fx: Option<Effect>,
    bone: u16,
}

impl HeatState {
    pub(super) const EMPTY: Self = Self {
        pulse: 0,
        mode: 0,
        fx: None,
        bone: 0,
    };
}

pub fn reset(pair: &super::Pair) {
    pair.heat.with(|h| {
        *h = HeatState::EMPTY;
    });
}

pub fn update(ctx: &MonsterContext<'_>, clip: u16, sample: f32, dt: f32) {
    let pair = crate::pair(ctx);
    let (enraged, dead) = pair.encounter.with(|e| (e.synced.enraged, e.is_dead()));
    if dead {
        reset(pair);
        return;
    }

    // 934048 refreshes a two-update pulse. 917358 counts updates, not
    // animation samples. Rage is written last and overrides the coil.
    let active_mode = pair.heat.with(|h| {
        h.pulse = h.pulse.saturating_sub(1);
        if enraged || clip == 3 || (clip == 516 && sample < 400.) {
            h.mode = u8::from(!enraged);
            h.pulse = 2;
        }
        (h.pulse > 0).then_some(h.mode)
    });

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
    // B2F73C: the extra food protection check is bypassed for aura
    // sources (689C08 returns 2), unlike a scorched floor.
    if matches!(hunter.current_action().0, 6 | 9)
        || unsafe { !hunter.is_alive() || hunter.has_heat_immunity() }
    {
        return;
    }

    let hpos = hunter.character().position();
    if dist_sq(hpos, center) > radius * radius {
        return;
    }

    let interval = if unsafe { hunter.has_heat_surge() } {
        SURGE_INTERVAL
    } else {
        NORMAL_INTERVAL
    };
    if unsafe { hunter.tick_environment_heat(dt, interval) } {
        feedback(
            ctx,
            hunter,
            pair.assets.aura_hit,
            mhgu_sdk::sound::WorldBank::Quest,
            59,
        );
        unsafe { hunter.deal_environment_damage(1) };
    }
}

// Both calls use table EF895C[1][114] = qe008_020. Only the generator
// bit and sound bank differ. Follow the hunter's root when available.
pub(crate) fn feedback(
    ctx: &MonsterContext<'_>,
    player: Hunter<'_>,
    route: usize,
    bank: mhgu_sdk::sound::WorldBank,
    cue: u16,
) {
    let pos = player.character().position();
    let anchor = player
        .character()
        .particle_parent()
        .map_or(Anchor::World(pos, 0), |parent| Anchor::Joint {
            parent,
            joint: -1,
            offset: None,
        });
    super::meteors::burst_at(ctx, crate::pair(ctx), route, anchor);
    bank.play_at(player.area(), cue, pos);
}
