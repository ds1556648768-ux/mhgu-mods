//! Bind style handlers for contacts with non-bone-relative shapes.
use super::Subscribers;
use crate::weapon::party;
use core::sync::atomic::{AtomicBool, Ordering};
use mhgu_sdk::{
    combat::{
        collision::{attack::AttackScene, hurt::HurtScene},
        hit::HitHooks,
    },
    hunter::{
        self,
        party::{Member, Role, Roster},
    },
    weapon::style::world_contact::HurtObserver,
};

static PASSES: Subscribers = Subscribers::new();
static HURT_OBSERVERS: Subscribers = Subscribers::new();
static RESOLVED_HURT: Subscribers = Subscribers::new();
static LOCAL_QUERIES: AtomicBool = AtomicBool::new(false);
pub(super) fn subscribe(entry: &'static super::Entry, hooks: &HitHooks) {
    if hooks.enqueue.is_some() {
        PASSES.include(entry);
    }
    if hooks.observe_hurt.is_some() {
        HURT_OBSERVERS.include(entry);
    }
    if hooks.finish_pass.is_some() {
        RESOLVED_HURT.include(entry);
    }
    if hooks.attack_pass.is_some() || hooks.hurt_pass.is_some() {
        LOCAL_QUERIES.store(true, Ordering::Release);
    }
}

pub(crate) unsafe fn expand(owner: u32, hit: u32) -> u32 {
    let Some(entry) = (unsafe { super::attack::owner_entry(owner) }) else {
        return 0;
    };
    let callback = entry.hit.with(|b| b.hooks.expand);
    callback.map_or(0, |expand| unsafe { expand(owner, hit) })
}

fn notify(
    scene: &HurtScene<'_>,
    active: Option<&super::Entry>,
    key: Member,
    subscribers: &Subscribers,
    callback: impl Fn(&HitHooks) -> Option<HurtObserver>,
) {
    for entry in subscribers.entries() {
        let selected = active.is_some_and(|active| core::ptr::eq(active, entry));
        if key.role == Role::Simulated && !selected {
            continue;
        }
        if let Some(observe) = entry.hit.with(|b| callback(&b.hooks)) {
            observe(scene, selected);
            if party::find(key.actor) != Some(key) {
                return;
            }
        }
    }
}

// Scene-wide observers run once for the player. A simulated member only
// receives its own explicitly enabled style's per-hunter callbacks.
unsafe fn visit_controlled(
    mut visit: impl FnMut(&HurtScene<'_>, Option<&'static super::Entry>, Member),
) {
    let Some(roster) = (unsafe { Roster::current() }) else {
        return;
    };
    for key in roster.iter().filter(|m| m.role.controlled()) {
        if party::find(key.actor) != Some(key) || !unsafe { hunter::is_quest(key.actor) } {
            continue;
        }
        let active = unsafe { crate::weapon::style::controlled_entry(key.actor) };
        if key.role == Role::Simulated && active.is_none() {
            continue;
        }
        if let Some(scene) = unsafe { HurtScene::from_raw(key.actor) } {
            visit(&scene, active, key);
        }
    }
}

#[forge::hook(offset = 0x16abac)]
unsafe fn collision_pass(manager: u32) -> u32 {
    unsafe { mhgu_sdk::monster::world::enqueue(manager) };
    for entry in PASSES.entries() {
        if let Some(pass) = entry.hit.with(|b| b.hooks.enqueue) {
            unsafe { pass(manager) };
        }
    }
    let result = original!(manager);
    crate::weapon::style::attack::stun::tick();
    if !LOCAL_QUERIES.load(Ordering::Acquire) && HURT_OBSERVERS.is_empty() {
        return result;
    }
    unsafe {
        visit_controlled(|hurt_scene, active, key| {
            let owner = hurt_scene.owner();
            if let Some(entry) = active {
                let (attack, hurt) = entry.hit.with(|b| (b.hooks.attack_pass, b.hooks.hurt_pass));
                if let Some(pass) = attack
                    && let Some(scene) = AttackScene::from_raw(manager, owner)
                {
                    pass(&scene);
                    if party::find(owner) != Some(key) {
                        return;
                    }
                }
                if let Some(pass) = hurt {
                    pass(hurt_scene);
                    if party::find(owner) != Some(key) {
                        return;
                    }
                }
            }
            notify(hurt_scene, active, key, &HURT_OBSERVERS, |h| h.observe_hurt);
        })
    };
    result
}

#[forge::hook(offset = 0x16b15c)]
unsafe fn resolved_collision_pass(manager: u32) -> u32 {
    unsafe { crate::world_contact::prepare_sweeps(manager) };
    let result = original!(manager);
    unsafe { mhgu_sdk::monster::world::finish_sweeps(manager) };
    unsafe { mhgu_sdk::monster::world::finish_hde_sweeps() };
    // 16B15C starts with 17260C, which clears the previous damage and
    // status buffers through 9D67C. Observer damage belongs to this pass.
    if RESOLVED_HURT.is_empty() {
        return result;
    }
    unsafe {
        visit_controlled(|hurt_scene, active, key| {
            notify(hurt_scene, active, key, &RESOLVED_HURT, |h| h.finish_pass);
        })
    };
    result
}

pub(super) fn install(base: u32) {
    forge::install_hook!(base, collision_pass);
    forge::install_hook!(base, resolved_collision_pass);
}
