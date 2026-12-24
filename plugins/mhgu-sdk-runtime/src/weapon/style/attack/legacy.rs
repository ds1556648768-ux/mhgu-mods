//! Original ABI tables stay published. Their setters edit the same per-style
//! descriptor; no compatibility endpoint installs a second hook or dispatch.
use super::{Bindings, configure, submit_strike, submit_template};
use core::sync::atomic::Ordering;
use mhgu_sdk::{
    combat::{
        collision::hurt::PartSelection as Selection,
        hit::HitPolicy,
        hitstop,
        melee::{self, Strike},
    },
    weapon::style::{
        action::{Attack, stun},
        physical, world_contact as world,
    },
};

fn independent(id: u32, edit: impl FnOnce(&mut Bindings)) -> bool {
    super::super::registered_entry(id).is_some_and(|e| e.style.independent) && configure(id, edit)
}

unsafe extern "C" fn physical(id: u32, rule: *const physical::Rule) -> bool {
    configure(id, |b| b.hooks.physical = unsafe { rule.as_ref() })
}
#[allow(deprecated)]
pub(super) fn deflection(
    entry: &super::super::Entry,
) -> Option<mhgu_sdk::weapon::style::rules::DeflectionPolicy> {
    entry.rules()?.deflection
}

extern "C" fn weights(id: u32, f: melee::StrikeWeights) -> bool {
    independent(id, |b| b.hooks.weights = Some(f))
}
extern "C" fn strike(id: u32, f: melee::StrikeContact) -> bool {
    independent(id, |b| b.hooks.on_strike = Some(f))
}
extern "C" fn monster(id: u32, f: &'static melee::MonsterStrikes) -> bool {
    independent(id, |b| {
        b.hooks.begin_hunt = Some(f.begin_hunt);
        b.hooks.on_monster = Some(f.contact);
    })
}
extern "C" fn target(id: u32, f: melee::StrikeTarget) -> bool {
    independent(id, |b| b.hooks.target = Some(f))
}
extern "C" fn part(id: u32, f: melee::PartImpact) -> bool {
    independent(id, |b| b.hooks.on_part = Some(f))
}
extern "C" fn power(id: u32, f: melee::WorldStrikePower) -> bool {
    independent(id, |b| b.world_power = Some(f))
}
unsafe extern "C" fn blade(id: u32, f: melee::ContactCallback) {
    configure(id, |b| b.blade = Some(f));
}
extern "C" fn hitstop(id: u32, f: hitstop::Rule) -> bool {
    configure(id, |b| b.hooks.hitstop = Some(f))
}
unsafe extern "C" fn expand(id: u32, f: world::Expand) {
    configure(id, |b| b.hooks.expand = Some(f));
}
extern "C" fn impact(id: u32, f: world::Impact) -> bool {
    configure(id, |b| b.impact = Some(f))
}
extern "C" fn cut(id: u32, f: world::CutPriority) -> bool {
    configure(id, |b| b.cut = Some(f))
}
extern "C" fn sphere(id: u32, f: world::SpherePriority) -> bool {
    configure(id, |b| b.sphere = Some(f))
}
unsafe extern "C" fn enqueue(id: u32, f: world::CollisionPass) {
    configure(id, |b| b.hooks.enqueue = Some(f));
}
extern "C" fn hurt(id: u32, f: world::HurtPass) -> bool {
    configure(id, |b| b.hooks.hurt_pass = Some(f))
}
extern "C" fn attack(id: u32, f: world::AttackPass) -> bool {
    configure(id, |b| b.hooks.attack_pass = Some(f))
}
extern "C" fn observe(id: u32, f: world::HurtObserver) -> bool {
    configure(id, |b| b.hooks.observe_hurt = Some(f))
}
extern "C" fn finish(id: u32, f: world::HurtObserver) -> bool {
    configure(id, |b| b.hooks.finish_pass = Some(f))
}

pub(super) unsafe fn selection(actor: u32, hit: u32) -> Option<Selection> {
    if !super::HAS_LEGACY_PRIORITY.load(Ordering::Acquire) {
        return None;
    }
    let entry = unsafe { super::owner_entry(actor) }?;
    let (cut, sphere) = entry.hit.with(|b: &mut Bindings| (b.cut, b.sphere));
    if cut.is_some_and(|select| unsafe { select(actor, hit) }) {
        return Some(Selection::BestCut);
    }
    u8::try_from(unsafe { sphere?(actor, hit) })
        .ok()
        .map(Selection::SphereZone)
}

pub(in crate::weapon::style) unsafe extern "C" fn submit(actor: u32, attack: *const Attack) -> u32 {
    unsafe {
        attack
            .as_ref()
            .is_some_and(|a| submit_template(actor, a, &HitPolicy::DEFAULT)) as u32
    }
}

unsafe extern "C" fn submit_stun(actor: u32, attack: *const Attack, stun: u8) -> u32 {
    unsafe {
        attack
            .as_ref()
            .is_some_and(|a| submit_template(actor, a, &HitPolicy::DEFAULT.stun(stun)))
            as u32
    }
}

unsafe extern "C" fn submit_melee(
    actor: u32,
    strike: *const Strike,
    shape: u32,
    targeted: bool,
) -> u32 {
    let policy = HitPolicy {
        targeted,
        ..HitPolicy::DEFAULT
    };
    unsafe {
        strike
            .as_ref()
            .is_some_and(|s| submit_strike(actor, s, shape, &policy)) as u32
    }
}

unsafe extern "C" fn submit_tagged(
    actor: u32,
    strike: *const Strike,
    shape: u32,
    group: u8,
    tag: u16,
) -> u32 {
    let policy = HitPolicy::DEFAULT.group(group, tag);
    unsafe {
        strike
            .as_ref()
            .is_some_and(|s| submit_strike(actor, s, shape, &policy)) as u32
    }
}

pub(super) fn publish() {
    unsafe {
        physical::publish(&physical::Service(physical));
        melee::publish_deflection(&melee::DeflectionService(super::deflection::take));
        stun::publish(&stun::Service(submit_stun));
        melee::publish_strike(&melee::StrikeService {
            submit: submit_melee,
            bind: strike,
            bind_world: power,
            bind_monster: monster,
            bind_target: target,
        });
        melee::publish_part(&melee::PartService {
            bind: part,
            submit: submit_tagged,
        });
        melee::publish_strike_weights(&melee::StrikeWeightsService(weights));
        melee::publish_impact(&melee::ImpactService(
            super::super::deflection::watch_impact,
        ));
        melee::publish_contact(&melee::ContactService(blade));
        hitstop::publish(&hitstop::Service(hitstop));
        world::publish(&world::Service(expand));
        world::publish_impact(&world::ImpactService(impact));
        world::publish_cut_priority(&world::CutPriorityService(cut));
        world::publish_sphere_priority(&world::SpherePriorityService(sphere));
        world::publish_pass(&world::PassService(enqueue));
        world::publish_hurt(&world::HurtService(hurt));
        world::publish_hurt_observers(&world::HurtObservers(observe));
        world::publish_resolved_hurt(&world::HurtObservers(finish));
        world::publish_attack(&world::AttackService(attack));
    }
}
