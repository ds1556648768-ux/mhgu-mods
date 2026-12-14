//! Dalamadur sweeping hyperbeam (`uShell016` subtype 21, MH4U `0xC6AC64` / `0xC6C050`).
//!
//! - Fires at LMT `576` frame `248` from logical bone `5`, local origin `(0, -273, 751)`.
//! - Length `12000`, radius `800`, lifetime `320` frames.
//! - Uses appended HDE row `69` (power `120`, Guard Up), upgrading to row `70` (power `150`)
//!   at action frame `>= 380` via GU's native swept `WorldAttack` capsule (`sustain_world_attack`
//!   + `sustain_world_attack_swept`).
//! - Emits spatial beam sound cues `208` and `212` re-submitted every `48` frames plus beam VFX.
use crate::{
    port,
    shared::{SOUND_BODY, transform_dir, transform_point},
};
use mhgu_sdk::{
    monster::{context::MonsterContext, world::WorldAttack},
    particle::Anchor,
    sync::Shared,
};

const BEAM_LOGICAL_BONE: u16 = 5;
const BEAM_ORIGIN_LOCAL: [f32; 3] = [0.0, -273.0, 751.0];
const BEAM_LENGTH: f32 = 12000.0;
const BEAM_LIFETIME: f32 = 320.0;
const BEAM_SURGE_SAMPLE: f32 = 380.0;
const BEAM_SOUND_INTERVAL: f32 = 48.0;
const BEAM_FX_INTERVAL: f32 = 16.0;
const CUE_BEAM_SPATIAL: u16 = 208;
const CUE_BEAM_LOOP: u16 = 212;

struct BeamState {
    active: bool,
    upgraded: bool,
    remaining: f32,
    sound_timer: f32,
    fx_timer: f32,
    contact: Option<u32>,
}

static BEAM: Shared<BeamState> = Shared::new(BeamState {
    active: false,
    upgraded: false,
    remaining: 0.0,
    sound_timer: 0.0,
    fx_timer: 0.0,
    contact: None,
});

pub fn reset_state() {
    BEAM.with(|b| {
        b.active = false;
        b.upgraded = false;
        b.remaining = 0.0;
        b.sound_timer = 0.0;
        b.fx_timer = 0.0;
        b.contact = None;
    });
}

pub fn stop(ctx: &MonsterContext<'_>) {
    let contact = BEAM.with(|b| {
        b.active = false;
        b.upgraded = false;
        b.remaining = 0.0;
        b.contact.take()
    });
    if let Some(id) = contact {
        ctx.cancel_world_attack(id);
    }
}

fn sqrtf(x: f32) -> f32 {
    if x <= 0.0 || !x.is_finite() {
        return 0.0;
    }
    let mut g = f32::from_bits((x.to_bits() >> 1) + 0x1fc0_0000);
    for _ in 0..4 {
        g = 0.5 * (g + x / g);
    }
    g
}

fn beam_endpoints(ctx: &MonsterContext<'_>) -> Option<([f32; 3], [f32; 3])> {
    let mat = ctx.character().joint_transform(BEAM_LOGICAL_BONE)?;
    let near = transform_point(&mat, BEAM_ORIGIN_LOCAL);
    let forward = transform_dir(&mat, [0.0, 0.0, 1.0]);
    let len = sqrtf(forward[0] * forward[0] + forward[1] * forward[1] + forward[2] * forward[2]);
    let dir = if len > 1e-4 {
        [forward[0] / len, forward[1] / len, forward[2] / len]
    } else {
        [0.0, 0.0, 1.0]
    };
    let far = [
        near[0] + dir[0] * BEAM_LENGTH,
        near[1] + dir[1] * BEAM_LENGTH,
        near[2] + dir[2] * BEAM_LENGTH,
    ];
    Some((near, far))
}

pub fn fire(ctx: &mut MonsterContext<'_>) {
    stop(ctx);
    let Some((near, far)) = beam_endpoints(ctx) else {
        return;
    };
    let contact = ctx.spawn_world_attack(&WorldAttack {
        row: port::HDE_SHELL_BEAM_NORMAL,
        yaw: ctx.yaw(),
        position: near,
        scale: 1.0,
        delay: 0.0,
        elapsed: 0.0,
        damage_flags: 0,
    });
    if let Some(id) = contact {
        ctx.sustain_world_attack(id, near);
        ctx.sustain_world_attack_swept(id, far);
    }
    SOUND_BODY.play_monster_cue_at(ctx, CUE_BEAM_SPATIAL, near);
    SOUND_BODY.play_monster_cue_at(ctx, CUE_BEAM_LOOP, near);
    if let Some(parent) = ctx.character().particle_parent() {
        unsafe {
            port::EFFECTS.emit(
                port::FX_EM024_012,
                Anchor::Joint {
                    parent,
                    joint: BEAM_LOGICAL_BONE as i16,
                    offset: Some(BEAM_ORIGIN_LOCAL),
                },
            );
        }
    }
    BEAM.with(|b| {
        b.active = true;
        b.upgraded = false;
        b.remaining = BEAM_LIFETIME;
        b.sound_timer = BEAM_SOUND_INTERVAL;
        b.fx_timer = BEAM_FX_INTERVAL;
        b.contact = contact;
    });
}

pub fn update(ctx: &mut MonsterContext<'_>, clip: u16, sample: f32, dt: f32) {
    let (active, expired, needs_upgrade, do_sound, do_fx, old_contact) = BEAM.with(|b| {
        if !b.active {
            return (false, false, false, false, false, None);
        }
        b.remaining -= dt;
        if b.remaining <= 0.0 || clip != 576 {
            return (true, true, false, false, false, b.contact.take());
        }
        let upgrade = !b.upgraded && sample >= BEAM_SURGE_SAMPLE;
        if upgrade {
            b.upgraded = true;
        }
        b.sound_timer -= dt;
        let sound = if b.sound_timer <= 0.0 {
            b.sound_timer = BEAM_SOUND_INTERVAL;
            true
        } else {
            false
        };
        b.fx_timer -= dt;
        let fx = if b.fx_timer <= 0.0 {
            b.fx_timer = BEAM_FX_INTERVAL;
            true
        } else {
            false
        };
        (true, false, upgrade, sound, fx, b.contact)
    });

    if !active {
        return;
    }
    if expired {
        BEAM.with(|b| b.active = false);
        if let Some(id) = old_contact {
            ctx.cancel_world_attack(id);
        }
        return;
    }

    let Some((near, far)) = beam_endpoints(ctx) else {
        return;
    };

    let mut handle = old_contact;
    if needs_upgrade {
        if let Some(id) = handle {
            ctx.cancel_world_attack(id);
        }
        handle = ctx.spawn_world_attack(&WorldAttack {
            row: port::HDE_SHELL_BEAM_SURGE,
            yaw: ctx.yaw(),
            position: near,
            scale: 1.0,
            delay: 0.0,
            elapsed: 0.0,
            damage_flags: 0,
        });
        BEAM.with(|b| b.contact = handle);
    }

    if let Some(id) = handle {
        ctx.sustain_world_attack(id, near);
        ctx.sustain_world_attack_swept(id, far);
    }

    if do_sound {
        let mid = [
            (near[0] + far[0]) * 0.5,
            (near[1] + far[1]) * 0.5,
            (near[2] + far[2]) * 0.5,
        ];
        SOUND_BODY.play_monster_cue_at(ctx, CUE_BEAM_SPATIAL, mid);
        SOUND_BODY.play_monster_cue_at(ctx, CUE_BEAM_LOOP, near);
    }

    if do_fx {
        for frac in [0.15f32, 0.45, 0.75] {
            let p = [
                near[0] + (far[0] - near[0]) * frac,
                near[1] + (far[1] - near[1]) * frac,
                near[2] + (far[2] - near[2]) * frac,
            ];
            unsafe {
                port::EFFECTS.emit(port::FX_EM024_012, Anchor::World(p, ctx.yaw()));
            }
        }
    }
}
