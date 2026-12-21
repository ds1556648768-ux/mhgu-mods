//! Bind style handlers for contacts with non-bone-relative shapes.
use super::Subscribers;
use crate::weapon::party;
use core::sync::atomic::{AtomicBool, Ordering};
use mhgu_sdk::{
    combat::collision::{attack::AttackScene, hurt::HurtScene},
    hunter::{
        self,
        party::{Member, Role, Roster},
    },
    weapon::style::world_contact::{self, AttackPass, CutPriority, Expand, HurtObserver, HurtPass},
};

static SERVICE: world_contact::Service = world_contact::Service(bind);
static PASSES: Subscribers = Subscribers::new();
static HURT_OBSERVERS: Subscribers = Subscribers::new();
static RESOLVED_HURT: Subscribers = Subscribers::new();
static LOCAL_QUERIES: AtomicBool = AtomicBool::new(false);
static CUT_PRIORITY: AtomicBool = AtomicBool::new(false);

unsafe extern "C" fn bind(id: u32, callback: Expand) {
    if let Some(entry) = super::registered_entry(id) {
        entry
            .world_contact
            .store(callback as *mut (), Ordering::Release);
    }
}

unsafe fn contact_style(owner: u32) -> Option<&'static super::Entry> {
    if owner == 0 {
        return None;
    }
    unsafe {
        if party::controlled(owner).is_some() {
            super::actor_entry(owner)
        } else {
            super::multiplayer::peer_entry(owner)
        }
    }
}

pub(crate) unsafe fn expand(owner: u32, hit: u32) -> u32 {
    let Some(entry) = (unsafe { contact_style(owner) }) else {
        return 0;
    };
    let callback = entry.world_contact.load(Ordering::Acquire);
    if callback.is_null() {
        return 0;
    }
    let expand: Expand = unsafe { core::mem::transmute(callback) };
    unsafe { expand(owner, hit) }
}

extern "C" fn bind_cut_priority(id: u32, select: CutPriority) -> bool {
    let Some(entry) = super::registered_entry(id) else {
        return false;
    };
    entry.cut_priority.store(select as *mut (), Ordering::Release);
    CUT_PRIORITY.store(true, Ordering::Release);
    true
}

pub(super) unsafe fn prioritizes_cut(hit: u32) -> bool {
    if !CUT_PRIORITY.load(Ordering::Acquire) {
        return false;
    }
    let owner = unsafe { crate::weapon::read(hit, 12) };
    let Some(entry) = (unsafe { contact_style(owner) }) else {
        return false;
    };
    let select = entry.cut_priority.load(Ordering::Acquire);
    !select.is_null() && unsafe { core::mem::transmute::<_, CutPriority>(select)(owner, hit) }
}

unsafe extern "C" fn bind_pass(id: u32, pass: world_contact::CollisionPass) {
    if let Some(entry) = super::registered_entry(id) {
        entry
            .collision_pass
            .store(pass as *mut (), Ordering::Release);
        PASSES.include(entry);
    }
}

extern "C" fn bind_hurt(id: u32, pass: HurtPass) -> bool {
    let Some(entry) = super::registered_entry(id) else {
        return false;
    };
    entry.hurt_pass.store(pass as *mut (), Ordering::Release);
    LOCAL_QUERIES.store(true, Ordering::Release);
    true
}

extern "C" fn observe_hurt(id: u32, observe: HurtObserver) -> bool {
    let Some(entry) = super::registered_entry(id) else {
        return false;
    };
    entry
        .hurt_observer
        .store(observe as *mut (), Ordering::Release);
    HURT_OBSERVERS.include(entry);
    true
}

extern "C" fn bind_attack(id: u32, pass: AttackPass) -> bool {
    let Some(entry) = super::registered_entry(id) else {
        return false;
    };
    entry.attack_pass.store(pass as *mut (), Ordering::Release);
    LOCAL_QUERIES.store(true, Ordering::Release);
    true
}

extern "C" fn observe_resolved_hurt(id: u32, observe: HurtObserver) -> bool {
    let Some(entry) = super::registered_entry(id) else {
        return false;
    };
    entry
        .resolved_hurt_observer
        .store(observe as *mut (), Ordering::Release);
    RESOLVED_HURT.include(entry);
    true
}

fn notify(
    scene: &HurtScene<'_>,
    active: Option<&super::Entry>,
    key: Member,
    subscribers: &Subscribers,
    callback: impl Fn(&super::Entry) -> *mut (),
) {
    for entry in subscribers.entries() {
        let selected = active.is_some_and(|active| core::ptr::eq(active, entry));
        if key.role == Role::Simulated && !selected {
            continue;
        }
        let callback = callback(entry);
        if !callback.is_null() {
            let observe: HurtObserver = unsafe { core::mem::transmute(callback) };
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
        let callback = entry.collision_pass.load(Ordering::Acquire);
        if !callback.is_null() {
            let pass: world_contact::CollisionPass = unsafe { core::mem::transmute(callback) };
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
                let callback = entry.attack_pass.load(Ordering::Acquire);
                if !callback.is_null()
                    && let Some(scene) = AttackScene::from_raw(manager, owner)
                {
                    let pass: AttackPass = core::mem::transmute(callback);
                    pass(&scene);
                    if party::find(owner) != Some(key) {
                        return;
                    }
                }
                let callback = entry.hurt_pass.load(Ordering::Acquire);
                if !callback.is_null() {
                    let pass: HurtPass = core::mem::transmute(callback);
                    pass(hurt_scene);
                    if party::find(owner) != Some(key) {
                        return;
                    }
                }
            }
            notify(hurt_scene, active, key, &HURT_OBSERVERS, |entry| {
                entry.hurt_observer.load(Ordering::Acquire)
            });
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
            notify(hurt_scene, active, key, &RESOLVED_HURT, |entry| {
                entry.resolved_hurt_observer.load(Ordering::Acquire)
            });
        })
    };
    result
}

pub(super) fn install(base: u32) {
    extern "C" fn bind_impact(id: u32, callback: world_contact::Impact) -> bool {
        let Some(entry) = super::registered_entry(id) else { return false };
        entry.world_impact.store(callback as *mut (), Ordering::Release);
        true
    }
    static IMPACT: world_contact::ImpactService = world_contact::ImpactService(bind_impact);
    unsafe { world_contact::publish_impact(&IMPACT) };
    static CUT: world_contact::CutPriorityService =
        world_contact::CutPriorityService(bind_cut_priority);
    static PASS: world_contact::PassService = world_contact::PassService(bind_pass);
    static HURT: world_contact::HurtService = world_contact::HurtService(bind_hurt);
    static OBSERVERS: world_contact::HurtObservers = world_contact::HurtObservers(observe_hurt);
    static RESOLVED: world_contact::HurtObservers =
        world_contact::HurtObservers(observe_resolved_hurt);
    static ATTACK: world_contact::AttackService = world_contact::AttackService(bind_attack);
    if unsafe { world_contact::publish_pass(&PASS) } {
        forge::install_hook!(base, collision_pass);
        forge::install_hook!(base, resolved_collision_pass);
        unsafe { world_contact::publish_hurt(&HURT) };
        unsafe { world_contact::publish_hurt_observers(&OBSERVERS) };
        unsafe { world_contact::publish_resolved_hurt(&RESOLVED) };
        unsafe { world_contact::publish_attack(&ATTACK) };
    }
    unsafe { world_contact::publish(&SERVICE) };
    unsafe { world_contact::publish_cut_priority(&CUT) };
}
