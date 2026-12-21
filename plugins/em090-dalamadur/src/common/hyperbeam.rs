//! Dalamadur sweeping hyperbeam (`uShell016` subtypes 21/39, MH4U `0xC6AC64` / `0xC6C050`).
//!
//! - Fires at LMT `576` frame `248` from logical bone `5`, local origin `(0, -273, 751)`.
//! - Length `12000`, radius `800`, lifetime `320` frames.
//! - Uses appended HDE row `69` (power `120`, Guard Up), upgrading to row `70` (power `150`)
//!   at action frame `>= 380` via GU's native swept `WorldAttack` capsule (`sustain_world_attack`
//!   + `sustain_world_attack_swept`).
//! - Emits spatial beam sound cues `208` and `212` re-submitted every `48` frames plus beam VFX.
use super::{effects::Effect, encounter::transform_point};
use mhgu_sdk::{
    geometry::{Angle, Bearing},
    hunter::Hunter,
    monster::{context::MonsterContext, world::WorldAttack},
    particle::Anchor,
};

const BEAM_LOGICAL_BONE: u16 = 5;
const BEAM_ORIGIN_LOCAL: [f32; 3] = [0.0, -273.0, 751.0];
const BEAM_LENGTH: f32 = 12000.0;
const BEAM_LIFETIME: f32 = 320.0;
const BEAM_SURGE_SAMPLE: f32 = 380.0;
const BEAM_SOUND_INTERVAL: f32 = 48.0;
const CUE_BEAM_SPATIAL: u16 = 208;
const CUE_BEAM_LOOP: u16 = 212;

pub(super) struct BeamState {
    active: bool,
    upgraded: bool,
    remaining: f32,
    sound_timer: f32,
    beam: Option<Effect>,
    contact: Option<u32>,
}

impl BeamState {
    pub(super) const EMPTY: Self = Self {
        active: false,
        upgraded: false,
        remaining: 0.0,
        sound_timer: 0.0,
        beam: None,
        contact: None,
    };
}

pub fn reset_state(pair: &super::Pair) {
    pair.beam.with(|b| {
        b.beam = None;
        b.active = false;
        b.upgraded = false;
        b.remaining = 0.0;
        b.sound_timer = 0.0;
        b.contact = None;
    });
}

pub fn stop(ctx: &MonsterContext<'_>) {
    let pair = crate::pair(ctx);
    let contact = pair.beam.with(|b| {
        b.beam = None;
        b.active = false;
        b.upgraded = false;
        b.remaining = 0.0;
        b.contact.take()
    });
    if let Some(id) = contact {
        ctx.cancel_world_attack(id);
    }
}

// C6C0A4..C6C27C rotates only the extended local endpoint. Rotating
// a direction about the muzzle also rotates the wrong pivot.
fn beam_endpoints(ctx: &MonsterContext<'_>) -> Option<([f32; 3], [f32; 3])> {
    let mat = ctx.character().joint_transform(BEAM_LOGICAL_BONE)?;
    let near = transform_point(&mat, BEAM_ORIGIN_LOCAL);
    let [x, y, z] = BEAM_ORIGIN_LOCAL;
    let z = z + BEAM_LENGTH;
    // 568BF0 / 568BB8 interpolate the high-byte sine and cosine
    // samples with the low eight bits. A continuous sine misses by 0.62.
    let angle = ctx.pitch().wrapping_add(0xe39);
    let base = Angle::from_units(angle & 0xff00);
    let t = f32::from(angle as u8) / 256.;
    let (s, c) = base.sin_cos();
    let (s1, c1) = base.offset(256).sin_cos();
    let (sin, cos) = (s + t * (s1 - s), c + t * (c1 - c));
    Some((
        near,
        transform_point(&mat, [x, cos * y - sin * z, sin * y + cos * z]),
    ))
}

// C6F0AC projects the local listener onto the actual beam segment.
fn sound(ctx: &MonsterContext<'_>, near: [f32; 3], far: [f32; 3]) {
    let listener = unsafe { Hunter::local() }.map_or(near, |h| h.character().position());
    let delta: [f32; 3] = core::array::from_fn(|i| far[i] - near[i]);
    let dot = (0..3)
        .map(|i| delta[i] * (listener[i] - near[i]))
        .sum::<f32>();
    let length = delta.iter().map(|d| d * d).sum::<f32>();
    let t = (dot / length.max(f32::EPSILON)).clamp(0., 1.);
    let point = core::array::from_fn(|i| near[i] + delta[i] * t);
    for cue in [CUE_BEAM_SPATIAL, CUE_BEAM_LOOP] {
        crate::pair(ctx)
            .assets
            .body_sound
            .play_monster_cue_at(ctx, cue, point);
    }
}

pub fn fire(ctx: &mut MonsterContext<'_>) {
    let pair = crate::pair(ctx);
    stop(ctx);
    let Some((near, far)) = beam_endpoints(ctx) else {
        return;
    };
    let contact = ctx.spawn_world_attack(&WorldAttack {
        row: pair.assets.beam_rows[0],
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
    sound(ctx, near, far);
    let beam = spawn_beam(ctx, near, beam_angles(near, far));
    pair.beam.with(|b| {
        b.beam = beam;
        b.active = true;
        b.upgraded = false;
        b.remaining = BEAM_LIFETIME;
        b.sound_timer = BEAM_SOUND_INTERVAL;
        b.contact = contact;
    });
}

pub fn update(ctx: &mut MonsterContext<'_>, clip: u16, sample: f32, dt: f32) {
    let pair = crate::pair(ctx);
    let (active, expired, needs_upgrade, do_sound, old_contact) = pair.beam.with(|b| {
        if !b.active {
            return (false, false, false, false, None);
        }
        b.remaining -= dt;
        if b.remaining <= 0.0 || clip != 576 {
            return (true, true, false, false, b.contact.take());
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
        (true, false, upgrade, sound, b.contact)
    });

    if !active {
        return;
    }
    if expired {
        reset_state(pair);
        if let Some(id) = old_contact {
            ctx.cancel_world_attack(id);
        }
        return;
    }

    // A hidden beam must still sweep in the arena for other hunters.
    let visible = ctx.in_active_area();
    if !visible {
        drop(pair.beam.with(|b| b.beam.take()));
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
            row: pair.assets.beam_rows[1],
            yaw: ctx.yaw(),
            position: near,
            scale: 1.0,
            delay: 0.0,
            elapsed: 0.0,
            damage_flags: 0,
        });
        pair.beam.with(|b| b.contact = handle);
    }

    if let Some(id) = handle {
        ctx.sustain_world_attack(id, near);
        ctx.sustain_world_attack_swept(id, far);
    }

    if do_sound {
        sound(ctx, near, far);
    }

    if !visible {
        return;
    }
    // Follow both endpoints without restarting the nine EFL generators.
    let angles = beam_angles(near, far);
    if !pair
        .beam
        .with(|b| b.beam.as_ref().is_some_and(|fx| fx.pose(near, angles)))
    {
        let beam = spawn_beam(ctx, near, angles);
        pair.beam.with(|b| b.beam = beam);
    }
}

// 4U 0xC69DDC -> uEffect015 row 2 (0xFD16B0). The shell owns a single
// em024_009 oriented along +Z, with its origin one beam length behind the tip.
fn beam_angles(near: [f32; 3], far: [f32; 3]) -> [u16; 3] {
    let horizontal = Bearing::between_xz((near[0], near[2]), (far[0], far[2]));
    let pitch = Bearing::between_xz((0., 0.), (near[1] - far[1], horizontal.distance));
    [pitch.yaw.units(), horizontal.yaw.units(), 0]
}

fn spawn_beam(ctx: &MonsterContext<'_>, near: [f32; 3], angles: [u16; 3]) -> Option<Effect> {
    let pair = crate::pair(ctx);
    Effect::spawn(ctx, pair.assets.beam_fx, Anchor::RotatedWorld(near, angles))
}
