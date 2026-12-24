//! Scene contacts outlive the swing. GU keeps intrusive links into the pool
//! until the collision pass drains, so reuse its storage across hunts.
use crate::moveset::WorldSphere;
use mhgu_sdk::{
    combat::{
        collision::{ContactPool, FixedDamage, HitShape, scene_frames},
        hit::HitPolicy,
    },
    hunter::{
        Hunter,
        party::{Member, PLAYER_COUNT},
    },
    sync::Shared,
};

struct Wave {
    owner: Member,
    equipment: u16,
    area: u8,
    center: [f32; 3],
    radius: f32,
}

struct Waves {
    pool: ContactPool,
    active: [Option<Wave>; PLAYER_COUNT],
}

static WAVES: Shared<Option<Waves>> = Shared::new(None);

pub unsafe fn spawn(
    hunter: Hunter<'_>,
    sphere: WorldSphere,
    group: u8,
    damage: FixedDamage,
    art_gain: u16,
    shape: &HitShape,
) {
    let Some(owner) = hunter.member() else { return };
    let Some(loadout) = owner.loadout() else {
        return;
    };
    let center = hunter
        .character()
        .joint_position(0)
        .unwrap_or_else(|| hunter.character().position());
    WAVES.with(|waves| {
        let waves = waves.get_or_insert_with(|| Waves {
            pool: unsafe { ContactPool::new(PLAYER_COUNT) },
            active: [const { None }; PLAYER_COUNT],
        });
        let hit = waves.pool.iter().nth(owner.index()).unwrap();
        let policy = HitPolicy::DEFAULT
            .group(group, 0)
            .prioritize(sphere.priority);
        if unsafe { policy.fixed(owner.actor, hit, damage, shape) } {
            hit.set_art_gain(art_gain);
            waves.active[owner.index()] = Some(Wave {
                owner,
                equipment: loadout.equipment,
                area: hunter.area(),
                center,
                radius: sphere.radius,
            });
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
        for (slot, hit) in waves.active.iter().zip(waves.pool.iter()) {
            if let Some(wave) = slot
                && hit.as_raw() == address
                && wave.owner.actor == owner
            {
                return u32::from(unsafe { hit.submit_world_sphere(wave.center, wave.radius) });
            }
        }
        0
    })
}
