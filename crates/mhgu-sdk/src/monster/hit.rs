//! Monster damage submission, attack rate and confirmed hunter hit callbacks.

use super::MonsterKind;

/// Optional caller-defined source identifier for [`HunterDamage`].
///
/// [`DamageSource::NONE`] (`namespace == 0, kind == 0`) leaves the source unspecified,
/// which is used by GU native `170968` contacts and by reporters that do not need tracking.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct DamageSource {
    pub namespace: u32,
    pub kind: u32,
}

impl DamageSource {
    pub const NONE: Self = Self {
        namespace: 0,
        kind: 0,
    };

    pub const fn new(namespace: u32, kind: u32) -> Self {
        Self { namespace, kind }
    }

    pub const fn is_none(self) -> bool {
        self.namespace == 0 && self.kind == 0
    }

    pub const fn get(self) -> Option<(u32, u32)> {
        if self.is_none() {
            None
        } else {
            Some((self.namespace, self.kind))
        }
    }
}

/// One hunter contact for which GU accepted positive damage. Owned values only.
/// `amount` includes GU's defense and wake-up modifiers, before remaining HP clipping.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct HunterDamage {
    pub position: [f32; 3],
    pub affinity: f32,
    pub amount: u32,
    pub kind: MonsterKind,
    pub part: u8,
    pub hunter_slot: u8,
    pub local: bool,
    /// Physical hitzone chosen by GU's Weakness Exploit rules, or zero if unavailable.
    pub hitzone: u8,
    pub elemental_crit: bool,
    /// True when Critical Status increased the integer buildup.
    pub status_crit: bool,
    /// Optional plugin-defined source tag (`DamageSource::NONE` when unspecified).
    pub source: DamageSource,
}

#[cfg(all(target_arch = "arm", target_endian = "little"))]
mod runtime {
    use super::{HunterDamage, MonsterKind};
    use crate::{hunter::Hunter, monster::context::MonsterContext, service};
    use core::marker::PhantomData;

/// Confirmed monster-to-hunter contact record populated by GU `0x178b00`.
pub struct HunterHit<'a> {
    hunter: u32,
    hit: u32,
    _marker: PhantomData<&'a mut ()>,
}

impl<'a> HunterHit<'a> {
    /// # Safety
    /// `hunter` and `hit` must be live GU hunter/contact pointers during `0x178b00`.
    #[doc(hidden)]
    pub unsafe fn new(hunter: u32, hit: u32) -> Self {
        Self {
            hunter,
            hit,
            _marker: PhantomData,
        }
    }

    /// Borrow the live quest hunter struck by this hit.
    pub fn hunter(&self) -> Hunter<'_> {
        unsafe { Hunter::from_raw(self.hunter) }
            .expect("HunterHit requires a non-null live hunter")
    }

    pub fn hunter_action(&self) -> (u16, u16) {
        self.hunter().current_action()
    }

    pub fn is_hunter_airborne(&self) -> bool {
        unsafe { *((self.hunter + 9477) as *const u8) == 2 }
    }

    pub fn evade_invulnerability_remaining(&self) -> f32 {
        unsafe { self.hunter().evade_invulnerability_remaining() }
    }

    /// Active thunderblight tier on the hunter (`0` = none).
    pub fn thunderblight_tier(&self) -> u8 {
        unsafe { ((*((self.hunter + 10320) as *const u32) >> 4) & 3) as u8 }
    }

    /// Hunter's current thunder resistance from equipped armor/skills.
    pub fn thunder_resist(&self) -> i16 {
        unsafe {
            let equipment = *((self.hunter + 5060) as *const u32);
            *((equipment + 848) as *const i16)
        }
    }

    pub fn reaction(&self) -> u8 {
        unsafe { *((self.hunter + 12822) as *const u8) }
    }

    pub fn set_reaction(&mut self, value: u8) {
        unsafe {
            *((self.hunter + 12822) as *mut u8) = value;
        }
    }

    pub fn stun(&self) -> i16 {
        unsafe { *((self.hunter + 12838) as *const i16) }
    }

    pub fn set_stun(&mut self, value: i16) {
        unsafe {
            *((self.hunter + 12838) as *mut i16) = value;
        }
    }

    pub fn thunder(&self) -> i16 {
        unsafe { *((self.hunter + 12860) as *const i16) }
    }

    pub fn set_thunder(&mut self, value: i16) {
        unsafe {
            *((self.hunter + 12860) as *mut i16) = value;
        }
    }

    pub fn hit_serial(&self) -> u16 {
        unsafe { *((self.hit + 52) as *const u16) }
    }

    pub fn hit_power(&self) -> u16 {
        unsafe { *((self.hit + 56) as *const u16) }
    }

    pub fn hit_reaction(&self) -> u8 {
        unsafe { *((self.hit + 58) as *const u8) }
    }

    pub fn incoming_yaw(&self) -> u16 {
        unsafe { *((self.hunter + 12824) as *const u16) }
    }

    pub fn hunter_yaw(&self) -> u16 {
        self.hunter().target_yaw()
    }

    pub fn hunter_position(&self) -> [f32; 3] {
        self.hunter().character().position()
    }
}

/// Callback invoked after GU confirms a monster-to-hunter hit (`0x178b00`).
pub type HunterHitFn = extern "C" fn(ctx: &MonsterContext<'_>, hit: &mut HunterHit<'_>);

const SERVICE: service::Endpoint<Service> =
    service::Endpoint::new(c"mhgu::MonsterHunterHit", *b"MHH1");

#[repr(C)]
#[doc(hidden)]
pub struct Service {
    pub register: unsafe extern "C" fn(MonsterKind, HunterHitFn) -> bool,
}

/// Register a confirmed-hit callback for one monster species on GU's game thread.
///
/// Re-registering the same `(kind, callback)` pair is idempotent.
pub fn register(kind: MonsterKind, callback: HunterHitFn) -> bool {
    unsafe { SERVICE.find_on_game_thread() }
        .is_some_and(|s| unsafe { (s.register)(kind, callback) })
}

/// # Safety
/// Call once during provider initialization with a process-lifetime service.
#[doc(hidden)]
pub unsafe fn publish(api: &'static Service) -> bool {
    unsafe { SERVICE.publish(api) }
}

/// Called for each positive damage submission accepted by GU for an owned monster.
/// Several submissions in one scene frame produce separate callbacks.
pub type DamageQueuedFn = extern "C" fn(ctx: &MonsterContext<'_>, part: u8, amount: i32);

pub type HunterDamageFn = extern "C" fn(&HunterDamage);

const HUNTER_DAMAGE: service::Endpoint<HunterDamageService> =
    service::Endpoint::new(c"mhgu::HunterDamageV2", *b"HDM2");

#[repr(C)]
#[doc(hidden)]
pub struct HunterDamageService {
    pub observe: extern "C" fn(HunterDamageFn) -> bool,
    pub report: extern "C" fn(&HunterDamage) -> bool,
}

/// Subscribe once on the game thread, e.g. from `scene::when_ready`.
/// Independent of species registrations and monster network ownership.
pub fn observe_hunter_damage(callback: HunterDamageFn) -> bool {
    unsafe { HUNTER_DAMAGE.find_on_game_thread() }.is_some_and(|s| (s.observe)(callback))
}

/// Emit a hunter-attributed damage event to active `mhgu::HunterDamageV2`
/// observers on GU's game thread.
///
/// Returns `false` when the service is missing, no observers are subscribed,
/// the call is off GU's game thread, or `hit` is invalid.
pub fn report_hunter_damage(hit: &HunterDamage) -> bool {
    unsafe { HUNTER_DAMAGE.find_on_game_thread() }.is_some_and(|s| (s.report)(hit))
}

/// # Safety
/// Only the runtime may publish the process-lifetime observer/report service.
#[doc(hidden)]
pub unsafe fn publish_hunter_damage(api: &'static HunterDamageService) -> bool {
    unsafe { HUNTER_DAMAGE.publish(api) }
}

/// Optional species bonus added to the attack rate after GU recalculates it.
pub type AttackRateBonusFn = extern "C" fn(ctx: &MonsterContext<'_>) -> f32;

/// A positive GU hit credited to a hunter roster slot, or `u8::MAX` for other sources.
pub type DamageCreditFn = extern "C" fn(ctx: &MonsterContext<'_>, source: u8);

const DAMAGE_SERVICE: service::Endpoint<DamageService> =
    service::Endpoint::new(c"mhgu::MonsterDamageV1", *b"MDM1");

#[repr(C)]
#[doc(hidden)]
pub struct DamageService {
    pub register_queued: unsafe extern "C" fn(MonsterKind, DamageQueuedFn) -> bool,
    pub register_credit: unsafe extern "C" fn(MonsterKind, DamageCreditFn) -> bool,
    pub register_attack_bonus: unsafe extern "C" fn(MonsterKind, AttackRateBonusFn) -> bool,
}

pub fn register_damage_queued(kind: MonsterKind, callback: DamageQueuedFn) -> bool {
    unsafe { DAMAGE_SERVICE.find_on_game_thread() }
        .is_some_and(|service| unsafe { (service.register_queued)(kind, callback) })
}

pub fn register_damage_credit(kind: MonsterKind, callback: DamageCreditFn) -> bool {
    unsafe { DAMAGE_SERVICE.find_on_game_thread() }
        .is_some_and(|service| unsafe { (service.register_credit)(kind, callback) })
}

pub fn register_attack_rate_bonus(kind: MonsterKind, callback: AttackRateBonusFn) -> bool {
    unsafe { DAMAGE_SERVICE.find_on_game_thread() }
        .is_some_and(|service| unsafe { (service.register_attack_bonus)(kind, callback) })
}

/// # Safety
/// Provider only, during initialization with a process-lifetime service.
#[doc(hidden)]
pub unsafe fn publish_damage(api: &'static DamageService) -> bool {
    unsafe { DAMAGE_SERVICE.publish(api) }
}
}

#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub use runtime::*;
