//! 77250C and 773E00 aim on the firing pose. uShell001 24/25 and 88/89 travel along
//! that bearing even if an interrupt or the next action moves the head.
use crate::common::{effects::Effect, encounter::transform_point, meteors::burst};
use alloc::vec::Vec;
use mhgu_sdk::{
    geometry::{Angle, Bearing},
    monster::{context::MonsterContext, world::WorldAttack},
    particle::Anchor,
    stage::trace_segment,
};

pub(crate) struct Resources {
    pub multi: u16,
    pub single: u16,
    pub impact: u16,
    pub chain: u16,
    pub flight_fx: usize,
    pub wall_multi_fx: usize,
    pub wall_single_fx: usize,
    pub floor_fx: usize,
    pub chain_fx: usize,
}

#[derive(Default)]
pub(super) struct Shots {
    flying: Vec<Shot>,
    chains: Vec<Chain>,
}

impl Shots {
    pub const EMPTY: Self = Self {
        flying: Vec::new(),
        chains: Vec::new(),
    };
}

// C4F13C -> 661EA0 -> C5EE0C. The two sequences at 10269BC and 1026A20
// share their timing and offsets after D36828 has initialized the tables.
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
        let [x, _, z] = self.origin;
        let fx = &crate::pair(ctx).assets.breath;
        let (sin, cos) = Angle::from_units(self.yaw).sin_cos();
        while let Some(&(time, dx, dz)) = PATTERN.get(self.next) {
            if self.elapsed <= time {
                return true;
            }
            self.next += 1;
            let x = x + cos * dx + sin * dz;
            let z = z + cos * dz - sin * dx;
            // Trace from the last actual contact height. A missing floor ends the sequence.
            let y = self.origin[1];
            let Some(hit) = trace_segment(
                ctx.character().area(),
                [x, y + 600., z],
                [x, y - 600., z],
                16,
                64,
            ) else {
                return false;
            };
            self.origin[1] = hit.position[1];
            burst(ctx, fx.chain_fx, hit.position);
            ctx.world_attack_at(fx.chain, hit.position, 1., 0., self.elapsed - time);
        }
        false
    }
}

struct Shot {
    position: [f32; 3],
    velocity: [f32; 3],
    angles: [u16; 3],
    remaining: f32,
    sound_timer: f32,
    contact: Option<u32>,
    flight: Option<Effect>,
    large: bool,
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
    let pair = crate::pair(ctx);
    let fx = &pair.assets.breath;
    let (enraged, last) = pair
        .encounter
        .with(|e| (e.synced.enraged, e.has_target.then_some(e.target_pos)));
    let Some([x, y, z]) = ctx.primary_target_position().or(last) else {
        return;
    };
    let large = matches!(slot, 2 | 4 | 23 | 26 | 43 | 46) || (slot >= 86 && enraged);
    let row = if large { fx.multi } else { fx.single };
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
    let flight = Effect::spawn(ctx, fx.flight_fx, Anchor::RotatedWorld(position, angles));
    pair.assets
        .body_sound
        .play_monster_cue_at(ctx, 202, position);
    pair.shots.with(|s| {
        s.flying.push(Shot {
            position,
            velocity: [120. * sy * cp, -120. * sp, 120. * cy * cp],
            angles,
            remaining: 300.,
            sound_timer: 0.,
            contact,
            flight,
            large,
        })
    });
}

pub fn update(ctx: &mut MonsterContext<'_>, dt: f32) {
    let pair = crate::pair(ctx);
    let fx = &pair.assets.breath;
    let dead = pair.encounter.with(|e| e.is_dead());
    let mut shots = pair.shots.with(core::mem::take);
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
        // C4D940 -> C4E338: these four subtypes continue past actor hits.
        // Only the swept terrain test decides wall vs. floor follow-up.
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
                pair.assets.body_sound.play_monster_cue_at(ctx, 203, end);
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
                        (true, _) => fx.floor_fx,
                        (_, true) => fx.wall_multi_fx,
                        _ => fx.wall_single_fx,
                    };
                    burst(ctx, route, end);
                    ctx.world_attack_at(fx.impact, end, 1., 0., 0.);
                }
                return true;
            }
            // C4F9BC is reached after a successful movement step, even
            // when a later step in this GU update meets the wall.
            shot.sound_timer -= step;
            if shot.sound_timer <= 0. {
                shot.sound_timer = 35.;
                pair.assets
                    .body_sound
                    .play_monster_cue_at(ctx, 211, shot.position);
            }
        }
        if !ctx.in_active_area() {
            shot.flight = None;
        } else if let Some(effect) = shot.flight.as_ref().filter(|e| e.live()) {
            effect.follow(shot.position);
        } else {
            shot.flight = Effect::spawn(
                ctx,
                fx.flight_fx,
                Anchor::RotatedWorld(shot.position, shot.angles),
            );
        }
        true
    });
    pair.shots.with(|s| *s = shots);
}
