//! Detached scene contacts outlive the swing (Starcaller Cry shockwaves and
//! Ruins Greatsword terrain-following gravity waves). GU keeps intrusive links
//! into the pool until the collision pass drains, so reuse its storage across hunts.
use crate::{equipment::Set, media, moveset::WorldArea};
use mhgu_sdk::{
    combat::{
        collision::{ContactPool, FixedDamage, HitShape, hurt::HurtScene, scene_frames},
        hit::HitPolicy,
    },
    geometry::Angle,
    hunter::{
        Hunter,
        party::{Member, PLAYER_COUNT},
    },
    sync::Shared,
};

enum WaveKind {
    Static {
        center: [f32; 3],
    },
    GroundLine {
        set: &'static Set,
        origin: [f32; 3],
        dir_x: f32,
        dir_z: f32,
        yaw: u16,
        start_distance: f32,
        step_distance: f32,
        steps: u8,
        step_frames: f32,
        effect_route: usize,
        sound_first: u8,
        sound_takes: u8,
        current_step: u8,
        timer: f32,
        current_pos: [f32; 3],
        take: u8,
    },
}

struct Wave {
    owner: Member,
    equipment: u16,
    area: u8,
    radius: f32,
    kind: WaveKind,
}

impl Wave {
    fn center(&self) -> [f32; 3] {
        match self.kind {
            WaveKind::Static { center } => center,
            WaveKind::GroundLine { current_pos, .. } => current_pos,
        }
    }
}

struct Waves {
    pool: ContactPool,
    active: [Option<Wave>; PLAYER_COUNT],
}

static WAVES: Shared<Option<Waves>> = Shared::new(None);

pub unsafe fn spawn(
    set: &'static Set,
    hunter: Hunter<'_>,
    area: WorldArea,
    group: u8,
    mut damage: FixedDamage,
    art_gain: u16,
    shape: &HitShape,
) {
    let Some(owner) = hunter.member() else { return };
    let Some(loadout) = owner.loadout() else {
        return;
    };
    let (radius, priority, kind) = match area {
        WorldArea::Sphere { radius, priority } => {
            let center = hunter
                .character()
                .joint_position(0)
                .unwrap_or_else(|| hunter.character().position());
            (radius, priority, WaveKind::Static { center })
        }
        WorldArea::GroundWave {
            radius,
            priority,
            start_distance,
            step_distance,
            steps,
            step_frames,
            effect_route,
            sound_first,
            sound_takes,
        } => {
            let (start_pos, yaw) = hunter.world_offset([0., 0., start_distance]);
            let (dir_x, dir_z) = Angle::from_units(yaw).sin_cos();
            let origin = hunter.character().position();
            // Keep one shared Contact (and hit_serial) alive across all burst steps
            // so each monster along the wave line can be hit at most once.
            damage.duration = f32::from(steps) * step_frames + 3.;
            (
                radius,
                priority,
                WaveKind::GroundLine {
                    set,
                    origin,
                    dir_x,
                    dir_z,
                    yaw,
                    start_distance,
                    step_distance,
                    steps,
                    step_frames,
                    effect_route,
                    sound_first,
                    sound_takes,
                    current_step: 0,
                    timer: 0.,
                    current_pos: start_pos,
                    take: 0,
                },
            )
        }
    };
    WAVES.with(|waves| {
        let waves = waves.get_or_insert_with(|| Waves {
            pool: unsafe { ContactPool::new(PLAYER_COUNT) },
            active: [const { None }; PLAYER_COUNT],
        });
        let hit = waves.pool.iter().nth(owner.index()).unwrap();
        let policy = HitPolicy::DEFAULT.group(group, 0).prioritize(priority);
        if unsafe { policy.fixed(owner.actor, hit, damage, shape) } {
            hit.set_art_gain(art_gain);
            waves.active[owner.index()] = Some(Wave {
                owner,
                equipment: loadout.equipment,
                area: hunter.area(),
                radius,
                kind,
            });
        }
    });
}

/// Advance terrain-following ground waves owned by `actor` once per scene hurt pass.
pub fn step_terrain_for(scene: &HurtScene<'_>, actor: u32) {
    let dt = scene_frames();
    let scene_area = scene.area();
    WAVES.with(|waves| {
        let Some(waves) = waves else { return };
        for (slot, hit) in waves.active.iter_mut().zip(waves.pool.iter()) {
            let Some(wave) = slot else { continue };
            if wave.owner.actor != actor
                || wave.area != scene_area
                || !hit.enabled()
                || hit.duration() <= 0.
            {
                continue;
            }
            let WaveKind::GroundLine {
                set,
                origin,
                dir_x,
                dir_z,
                yaw,
                start_distance,
                step_distance,
                steps,
                step_frames,
                effect_route,
                sound_first,
                sound_takes,
                current_step,
                timer,
                current_pos,
                take,
            } = &mut wave.kind
            else {
                continue;
            };
            let Some(hunter) = (unsafe { wave.owner.hunter() }) else {
                hit.disable();
                *slot = None;
                continue;
            };
            let mut blocked = false;
            while *timer <= 0. && *current_step < *steps {
                let dist = *start_distance + f32::from(*current_step) * *step_distance;
                let nx = origin[0] + *dir_x * dist;
                let nz = origin[2] + *dir_z * dist;
                let prev = if *current_step == 0 {
                    *origin
                } else {
                    *current_pos
                };
                // Stop if a wall blocks the line or the floor disappears / drops sharply.
                if scene
                    .terrain([prev[0], prev[1] + 32., prev[2]], [nx, prev[1] + 32., nz])
                    .is_some()
                {
                    blocked = true;
                    break;
                }
                let Some(floor) = scene.surface_height([nx, prev[1], nz]) else {
                    blocked = true;
                    break;
                };
                if (floor - prev[1]).abs() > 80. {
                    blocked = true;
                    break;
                }
                *current_pos = [nx, floor, nz];
                unsafe {
                    media::emit_detached_route(
                        &set.media.effects,
                        set.media.routes,
                        wave.owner.index(),
                        *effect_route,
                        [nx, floor + 8., nz],
                        *yaw,
                    );
                }
                if *sound_takes > 0 {
                    set.media
                        .sounds
                        .play_hunter(hunter, *sound_first + *take % *sound_takes);
                    if *sound_takes > 1 {
                        *take = take.wrapping_add(1);
                    }
                }
                *current_step += 1;
                *timer += *step_frames;
            }
            if blocked {
                hit.disable();
                *slot = None;
            } else {
                *timer -= dt;
                if *current_step >= *steps && *timer <= 0. {
                    hit.disable();
                    *slot = None;
                }
            }
        }
    });
}

pub extern "C" fn begin_hunt() {
    WAVES.with(|waves| {
        if let Some(waves) = waves {
            for hit in waves.pool.iter() {
                hit.disable();
            }
            waves.active = [const { None }; PLAYER_COUNT];
        }
    });
}

pub unsafe extern "C" fn enqueue(manager: u32) {
    WAVES.with(|waves| {
        let Some(waves) = waves else { return };
        for (slot, hit) in waves.active.iter_mut().zip(waves.pool.iter()) {
            let Some(wave) = slot else { continue };
            let live = unsafe { wave.owner.hunter() }.is_some_and(|hunter| {
                hunter.area() == wave.area
                    && hunter.in_displayed_area()
                    && wave
                        .owner
                        .loadout()
                        .is_some_and(|gear| gear.equipment == wave.equipment)
            });
            if !live || !hit.enabled() || hit.duration() <= 0. {
                hit.disable();
                *slot = None;
            } else if scene_frames() > 0. {
                // GU decrements duration once per pass, before expanding the sphere.
                unsafe { hit.enqueue(manager) };
            }
        }
    });
}

pub unsafe extern "C" fn expand(owner: u32, address: u32) -> u32 {
    WAVES.with(|waves| {
        let Some(waves) = waves else { return 0 };
        for (slot, hit) in waves.active.iter_mut().zip(waves.pool.iter()) {
            let Some(wave) = slot else { continue };
            if hit.as_raw() == address && wave.owner.actor == owner {
                return u32::from(unsafe { hit.submit_world_sphere(wave.center(), wave.radius) });
            }
        }
        0
    })
}
