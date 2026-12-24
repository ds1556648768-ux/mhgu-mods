//! Optional world-space shape expansion for contacts owned by a registered style.
use crate::{
    combat::collision::{attack::AttackScene, hurt::HurtScene},
    service,
};

const SERVICE: service::Endpoint<Service> =
    service::Endpoint::new(c"mhgu::StyleWorldContactV1", *b"SWC1");

/// Submit this contact's world shapes and return their count. Return zero to
/// leave the contact's original HTS expansion in place.
pub type Expand = unsafe extern "C" fn(owner: u32, hit: u32) -> u32;

/// Observe a hunter-owned world contact at the position accepted by GU's monster resolver.
pub type Impact = unsafe extern "C" fn(owner: u32, hit: u32, position: &[f32; 3]);
const IMPACT_SERVICE: service::Endpoint<ImpactService> =
    service::Endpoint::new(c"mhgu::WorldContactImpactV1", *b"WCIM");

#[doc(hidden)]
#[repr(transparent)]
pub struct ImpactService(pub extern "C" fn(u32, Impact) -> bool);

/// # Safety
/// Publish once from the runtime during initialization.
#[doc(hidden)]
pub unsafe fn publish_impact(api: &'static ImpactService) -> bool {
    unsafe { IMPACT_SERVICE.publish(api) }
}

#[deprecated(note = "use combat::hit::HitHooks::on_resolved")]
pub fn bind_impact(style: u32, callback: Impact) -> bool {
    unsafe { IMPACT_SERVICE.find_on_game_thread() }.is_some_and(|api| (api.0)(style, callback))
}

#[doc(hidden)]
#[repr(C)]
pub struct Service(pub unsafe extern "C" fn(u32, Expand));

/// # Safety
/// Called once by the registry during Forge initialization.
#[doc(hidden)]
pub unsafe fn publish(api: &'static Service) -> bool {
    unsafe { SERVICE.publish(api) }
}

/// # Safety
/// The style and callback must belong to the calling plugin and stay loaded.
#[deprecated(note = "use combat::hit::HitHooks::expand")]
pub unsafe fn bind(id: u32, expand: Expand) -> bool {
    if let Some(api) = unsafe { SERVICE.find_on_game_thread() } {
        unsafe { (api.0)(id, expand) };
        return true;
    }
    false
}

/// Report whether this expanded capsule prefers GU's highest cutting hitzone
/// among the hurt volumes it actually intersects on each monster.
pub type CutPriority = unsafe extern "C" fn(owner: u32, hit: u32) -> bool;
const CUT_SERVICE: service::Endpoint<CutPriorityService> =
    service::Endpoint::new(c"mhgu::StyleCutPriorityV1", *b"SCPR");

#[doc(hidden)]
#[repr(transparent)]
pub struct CutPriorityService(pub extern "C" fn(u32, CutPriority) -> bool);

/// # Safety
/// Called once by the registry during Forge initialization.
#[doc(hidden)]
pub unsafe fn publish_cut_priority(api: &'static CutPriorityService) -> bool {
    unsafe { CUT_SERVICE.publish(api) }
}

#[deprecated(note = "use combat::hit::PartPriority::BestCut on the submitted HitPolicy")]
pub fn bind_cut_priority(id: u32, select: CutPriority) -> bool {
    unsafe { CUT_SERVICE.find_on_game_thread() }.is_some_and(|api| (api.0)(id, select))
}

/// Return a preferred GU body hitzone (BDD +6) for a single sphere, or
/// `style::PASS` for native order. Only intersecting, enabled rows qualify.
pub type SpherePriority = unsafe extern "C" fn(owner: u32, hit: u32) -> u32;
const SPHERE_SERVICE: service::Endpoint<SpherePriorityService> =
    service::Endpoint::new(c"mhgu::StyleSpherePriorityV1", *b"SSP1");

#[doc(hidden)]
#[repr(transparent)]
pub struct SpherePriorityService(pub extern "C" fn(u32, SpherePriority) -> bool);

/// # Safety
/// Called once by the registry during Forge initialization.
#[doc(hidden)]
pub unsafe fn publish_sphere_priority(api: &'static SpherePriorityService) -> bool {
    unsafe { SPHERE_SERVICE.publish(api) }
}

#[deprecated(note = "use combat::hit::HitHooks::select_part")]
pub fn bind_sphere_priority(id: u32, select: SpherePriority) -> bool {
    unsafe { SPHERE_SERVICE.find_on_game_thread() }.is_some_and(|api| (api.0)(id, select))
}

/// Enqueue independently timed style contacts before GU expands the attack list.
pub type CollisionPass = unsafe extern "C" fn(manager: u32);
const PASS_SERVICE: service::Endpoint<PassService> =
    service::Endpoint::new(c"mhgu::StyleCollisionPassV1", *b"SCP1");

#[doc(hidden)]
#[repr(C)]
pub struct PassService(pub unsafe extern "C" fn(u32, CollisionPass));

/// # Safety
/// Called once by the registry during Forge initialization.
#[doc(hidden)]
pub unsafe fn publish_pass(api: &'static PassService) -> bool {
    unsafe { PASS_SERVICE.publish(api) }
}

/// # Safety
/// The callback is resident and uses only current hunt actors and stable contact storage.
#[deprecated(note = "use combat::hit::HitHooks::enqueue")]
pub unsafe fn bind_pass(id: u32, pass: CollisionPass) -> bool {
    if let Some(api) = unsafe { PASS_SERVICE.find_on_game_thread() } {
        unsafe { (api.0)(id, pass) };
        return true;
    }
    false
}

/// Observe monster hurt volumes for each controlled hunter using this style.
pub type HurtPass = extern "C" fn(&HurtScene<'_>);
const HURT_SERVICE: service::Endpoint<HurtService> =
    service::Endpoint::new(c"mhgu::StyleHurtPassV1", *b"SHP1");

#[doc(hidden)]
#[repr(C)]
pub struct HurtService(pub extern "C" fn(u32, HurtPass) -> bool);

/// # Safety
/// Called once by the registry during Forge initialization.
#[doc(hidden)]
pub unsafe fn publish_hurt(api: &'static HurtService) -> bool {
    unsafe { HURT_SERVICE.publish(api) }
}

#[deprecated(note = "use combat::hit::HitHooks::hurt_pass")]
pub fn bind_hurt(id: u32, pass: HurtPass) -> bool {
    unsafe { HURT_SERVICE.find_on_game_thread() }.is_some_and(|api| (api.0)(id, pass))
}

/// Observe the player each pass, and simulated hunters using this
/// style. `active` says whether the style owns the observed hunter.
pub type HurtObserver = extern "C" fn(&HurtScene<'_>, active: bool);
const OBSERVER_SERVICE: service::Endpoint<HurtObservers> =
    service::Endpoint::new(c"mhgu::StyleHurtObserverV1", *b"SHO1");
const RESOLVED_SERVICE: service::Endpoint<HurtObservers> =
    service::Endpoint::new(c"mhgu::StyleResolvedHurtV1", *b"SRH1");

#[doc(hidden)]
#[repr(transparent)]
pub struct HurtObservers(pub extern "C" fn(u32, HurtObserver) -> bool);

/// # Safety
/// Called once by the registry during Forge initialization.
#[doc(hidden)]
pub unsafe fn publish_hurt_observers(api: &'static HurtObservers) -> bool {
    unsafe { OBSERVER_SERVICE.publish(api) }
}

#[deprecated(note = "use combat::hit::HitHooks::observe_hurt")]
pub fn observe_hurt(id: u32, observe: HurtObserver) -> bool {
    unsafe { OBSERVER_SERVICE.find_on_game_thread() }.is_some_and(|api| (api.0)(id, observe))
}

/// # Safety
/// Called once by the registry during Forge initialization.
#[doc(hidden)]
pub unsafe fn publish_resolved_hurt(api: &'static HurtObservers) -> bool {
    unsafe { RESOLVED_SERVICE.publish(api) }
}

/// Observe after GU clears the previous pass's damage buffers and resolves
/// contacts. Damage submitted here is available to GU's monster update.
#[deprecated(note = "use combat::hit::HitHooks::finish_pass")]
pub fn observe_resolved_hurt(id: u32, observe: HurtObserver) -> bool {
    unsafe { RESOLVED_SERVICE.find_on_game_thread() }.is_some_and(|api| (api.0)(id, observe))
}

/// Observe expanded attacks before GU runs its damage and invulnerability checks.
pub type AttackPass = extern "C" fn(&AttackScene<'_>);
const ATTACK_SERVICE: service::Endpoint<AttackService> =
    service::Endpoint::new(c"mhgu::StyleAttackPassV1", *b"SAP1");

#[doc(hidden)]
#[repr(C)]
pub struct AttackService(pub extern "C" fn(u32, AttackPass) -> bool);

/// # Safety
/// Called once by the registry during Forge initialization.
#[doc(hidden)]
pub unsafe fn publish_attack(api: &'static AttackService) -> bool {
    unsafe { ATTACK_SERVICE.publish(api) }
}

#[deprecated(note = "use combat::hit::HitHooks::attack_pass")]
pub fn bind_attack(id: u32, pass: AttackPass) -> bool {
    unsafe { ATTACK_SERVICE.find_on_game_thread() }.is_some_and(|api| (api.0)(id, pass))
}
