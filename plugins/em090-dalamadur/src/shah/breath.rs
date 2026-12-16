//! 77250C and 773E00 aim on the firing pose. uShell001 88/89 travel along
//! that bearing even if an interrupt or the next action moves the head.
use super::{PAIR, fx};
use crate::common::{effects::Effect, encounter::transform_point, meteors::burst};
use alloc::vec::Vec;
use mhgu_sdk::{
    geometry::{Angle, Bearing},
    monster::{context::MonsterContext, world::WorldAttack},
    particle::Anchor,
    stage::trace_segment,
    sync::Shared,
};

static SHOTS: Shared<Shots> = Shared::new(Shots {
    flying: Vec::new(),
    chains: Vec::new(),
});

#[derive(Default)]
struct Shots {
    flying: Vec<Shot>,
    chains: Vec<Chain>,
}

// C4F13C → 661EA0 → C5EE0C. uShell009 no.2 places four uShell003
// no.159 explosions in the original firing direction (1026A20).
struct Chain {
    origin: [f32; 3],
    yaw: u16,
    elapsed: f32,
    next: usize,
}

impl Chain {
    fn update(&mut self, ctx: &mut MonsterContext<'_>, dt: f32) -> bool {
        const PATTERN: [(f32, f32, f32); 4] = [
            (0., 0., 0.),
            (25., 500., 120.),
            (40., -570., 180.),
            (55., 0., 500.),
        ];
        self.elapsed += dt;
        let [x, y, z] = self.origin;
        let (sin, cos) = Angle::from_units(self.yaw).sin_cos();
        while let Some(&(time, dx, dz)) = PATTERN.get(self.next) {
            if self.elapsed <= time {
                return true;
            }
            self.next += 1;
            let x = x + cos * dx + sin * dz;
            let z = z + cos * dz - sin * dx;
            // A gap in one of the side platforms skips just that explosion.
            let Some(hit) = trace_segment(
                ctx.character().area(),
                [x, y + 600., z],
                [x, y - 600., z],
                16,
                64,
            ) else {
                continue;
            };
            burst(ctx, fx::FX_BREATH_CHAIN, hit.position);
            ctx.world_attack_at(
                fx::HDE_BREATH_CHAIN,
                hit.position,
                1.,
                0.,
                self.elapsed - time,
            );
        }
        false
    }
}

struct Shot {
    position: [f32; 3],
    velocity: [f32; 3],
    angles: [u16; 3],
    remaining: f32,
    contact: Option<u32>,
    flight: Option<Effect>,
    large: bool,
}

pub fn reset() {
    SHOTS.with(|s| *s = Shots::default());
}

pub fn fire_if_crossed(
    ctx: &mut MonsterContext<'_>,
    slot: u8,
    clip: u16,
    previous: f32,
    sample: f32,
) {
    let (marker, pitch_limit, yaw_limit, overhead) = match clip {
        513 => (318., 3641, 56435, true),
        534 | 537 => (382., 4551, 12743, false),
        555 => (380., 4551, 9102, false),
        522 => (210., 3641, 56435, true),
        542 | 547 => (212., 4551, 12743, false),
        559 => (204., 5461, 3641, false),
        _ => return,
    };
    if !(previous < marker && marker <= sample) {
        return;
    }
    let Some(joint) = ctx.character().joint_transform(5) else {
        return;
    };
    let (enraged, last) = PAIR
        .encounter
        .with(|e| (e.synced.enraged, e.has_target.then_some(e.target_pos)));
    let Some([x, y, z]) = ctx.primary_target_position().or(last) else {
        return;
    };
    let large = matches!(slot, 2 | 4 | 23 | 26 | 43 | 46) || (slot >= 86 && enraged);
    let row = if large {
        fx::HDE_BREATH_88
    } else {
        fx::HDE_BREATH_89
    };
    // The alternate muzzle in slot 86 affects emission only. 4U always
    // computes the aim from the normal muzzle to a point 100 above the feet.
    let origin = transform_point(&joint, [0., -573., 100.]);
    let position = if slot == 86 {
        transform_point(&joint, [0., 300., 250.])
    } else {
        origin
    };
    let forward = Bearing::between_xz((0., 0.), (joint[8], joint[10])).yaw;
    let aim = Bearing::between_xz((origin[0], origin[2]), (x, z));
    let pitch = Bearing::between_xz((0., 0.), (origin[1] - y - 100., aim.distance)).yaw;
    let pitch = if overhead && forward.delta_to(aim.yaw).unsigned_abs() >= 0x4000 {
        pitch.units().max(0x4000)
    } else {
        (pitch.units() as i16).clamp(-pitch_limit, 0x4000 - pitch_limit) as u16
    };
    let yaw = forward.step_toward(aim.yaw, yaw_limit);
    let (sy, cy) = yaw.sin_cos();
    let (sp, cp) = Angle::from_units(pitch).sin_cos();
    let angles = [pitch, yaw.units(), 0];
    let contact = ctx.spawn_world_attack(&WorldAttack {
        row,
        position,
        yaw: angles[1],
        scale: 1.,
        delay: 0.,
        elapsed: 0.,
        damage_flags: 0,
    });
    let flight = Effect::spawn(ctx, fx::FX_BREATH, Anchor::RotatedWorld(position, angles));
    PAIR.assets
        .body_sound
        .play_monster_cue_at(ctx, 202, position);
    SHOTS.with(|s| {
        s.flying.push(Shot {
            position,
            velocity: [120. * sy * cp, -120. * sp, 120. * cy * cp],
            angles,
            remaining: 300.,
            contact,
            flight,
            large,
        })
    });
}

pub fn update(ctx: &mut MonsterContext<'_>, dt: f32) {
    let dead = PAIR.encounter.with(|e| e.is_dead());
    let mut shots = SHOTS.with(core::mem::take);
    shots
        .chains
        .retain_mut(|chain| !dead && chain.update(ctx, dt));
    shots.flying.retain_mut(|shot| {
        // Retain the final sweep for one collision pass, then retire the
        // original serial. An impact has a separate delayed HDE window.
        if dead || shot.remaining <= 0. {
            if let Some(id) = shot.contact {
                ctx.cancel_world_attack(id);
            }
            return false;
        }
        // C4D940 treats a hit on an actor as impact type 2. It stops
        // the shell without triggering the terrain explosion table.
        if let Some(id) = shot.contact
            && ctx
                .world_attack_contact(id)
                .is_some_and(|result| result != 255)
        {
            ctx.cancel_world_attack(id);
            let route = if shot.large {
                fx::FX_BREATH_HIT_88
            } else {
                fx::FX_BREATH_HIT_89
            };
            burst(ctx, route, shot.position);
            PAIR.assets
                .body_sound
                .play_monster_cue_at(ctx, 203, shot.position);
            return false;
        }
        let mut elapsed = dt.min(shot.remaining);
        while elapsed > 0. {
            let step = elapsed.min(1.);
            let start = shot.position;
            let mut end = core::array::from_fn(|i| start[i] + shot.velocity[i] * step);
            // GU 1838FC and 4U 2B96E4 both take an unprojected
            // segment. A wall can intercept a shot above the arena floor.
            let hit = trace_segment(ctx.character().area(), start, end, 48, 64);
            if let Some(hit) = &hit {
                end = hit.position;
            }
            if let Some(id) = shot.contact {
                ctx.sustain_world_attack_swept(id, end);
            }
            shot.position = end;
            shot.remaining -= step;
            elapsed -= step;
            if let Some(hit) = hit {
                shot.flight = None;
                shot.remaining = 0.;
                PAIR.assets.body_sound.play_monster_cue_at(ctx, 203, end);
                ctx.shake_camera_at(1, end);
                // 0xC4E4AC selects table 1019A70 for floors (r5=1)
                // and 1019C60 for wall hits (r5=0).
                let floor = hit.kind & 0x22 == 0;
                if floor && shot.large {
                    shots.chains.push(Chain {
                        origin: end,
                        yaw: shot.angles[1],
                        elapsed: 0.,
                        next: 0,
                    });
                } else {
                    let route = match (floor, shot.large) {
                        (true, _) => fx::FX_BREATH_FLOOR,
                        (_, true) => fx::FX_BREATH_HIT_88,
                        _ => fx::FX_BREATH_HIT_89,
                    };
                    burst(ctx, route, end);
                    ctx.world_attack_at(fx::HDE_BREATH_IMPACT, end, 1., 0., 0.);
                }
                return true;
            }
        }
        if !ctx.in_active_area() {
            shot.flight = None;
        } else if let Some(effect) = shot.flight.as_ref().filter(|e| e.live()) {
            effect.follow(shot.position);
        } else {
            shot.flight = Effect::spawn(
                ctx,
                fx::FX_BREATH,
                Anchor::RotatedWorld(shot.position, shot.angles),
            );
        }
        true
    });
    SHOTS.with(|s| *s = shots);
}
