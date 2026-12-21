//! Monster damage submission, attack rate and confirmed hunter hit callbacks.

#[deprecated(note = "use mhgu_sdk::combat::damage::DamageSource")]
pub type DamageSource = crate::combat::damage::DamageSource;
#[deprecated(note = "use mhgu_sdk::combat::damage::HunterDamage")]
pub type HunterDamage = crate::combat::damage::HunterDamage;

#[cfg(all(target_arch = "arm", target_endian = "little"))]
mod runtime {
    use crate::{combat::damage, monster::MonsterKind};

    #[deprecated(note = "use mhgu_sdk::combat::damage::HunterDamageFn")]
    pub type HunterDamageFn = damage::HunterDamageFn;
    #[doc(hidden)]
    #[deprecated(note = "use mhgu_sdk::combat::damage::HunterDamageService")]
    pub type HunterDamageService = damage::HunterDamageService;

    #[deprecated(note = "use mhgu_sdk::combat::damage::observe_hunter_damage")]
    pub fn observe_hunter_damage(callback: damage::HunterDamageFn) -> bool {
        damage::observe_hunter_damage(callback)
    }

    #[deprecated(note = "use mhgu_sdk::combat::damage::report_hunter_damage")]
    pub fn report_hunter_damage(hit: &damage::HunterDamage) -> bool {
        damage::report_hunter_damage(hit)
    }

    /// # Safety
    /// Only the resident runtime may publish the observer service.
    #[doc(hidden)]
    #[deprecated(note = "use mhgu_sdk::combat::damage::publish_hunter_damage")]
    pub unsafe fn publish_hunter_damage(api: &'static damage::HunterDamageService) -> bool {
        unsafe { damage::publish_hunter_damage(api) }
    }

    use crate::{hunter::Hunter, monster::context::MonsterContext, service};
    use core::marker::PhantomData;

    /// GU 97DDC computes these fields immediately before 9A828 chooses an action.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    #[repr(C)]
    pub struct Reaction {
        pub kind: u16,
        pub part: u8,
        pub secondary: u8,
    }

    pub type PartTest = extern "C" fn(&MonsterContext<'_>, u8) -> bool;
    pub type ActorTest = extern "C" fn(&MonsterContext<'_>) -> bool;
    pub type ActorCallback = extern "C" fn(&mut MonsterContext<'_>);

    /// Optional CommonLarge combat callbacks. Missing fields retain native behavior.
    #[repr(C)]
    #[derive(Default)]
    pub struct CombatHooks {
        /// Use GU's shared-target record bit (16C990 / 106F964).
        pub shared_hit: bool,
        pub allow_secondary: Option<PartTest>,
        pub break_flinch: Option<PartTest>,
        pub allow_death: Option<ActorTest>,
        pub painted: Option<ActorCallback>,
        /// Immediately before the native status accumulation pass (9A34C).
        pub before_ailments: Option<ActorCallback>,
        pub reaction: Option<extern "C" fn(&mut MonsterContext<'_>, Reaction) -> Reaction>,
    }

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

    pub(in crate::monster) const SERVICE: service::Endpoint<Service> =
        service::Endpoint::new(c"mhgu::MonsterHunterHit", *b"MHH1");

    #[repr(C)]
    #[doc(hidden)]
    pub struct Service {
        pub register: unsafe extern "C" fn(MonsterKind, HunterHitFn) -> bool,
    }

    /// Register a confirmed-hit callback for one monster species on GU's game thread.
    ///
    /// Re-registering the same `(kind, callback)` pair is idempotent.
    #[deprecated(note = "use monster::MonsterEntity::on_hunter_hit with monster::register")]
    pub fn register(kind: MonsterKind, callback: HunterHitFn) -> bool {
        bind(kind, callback)
    }

    pub(in crate::monster) fn bind(kind: MonsterKind, callback: HunterHitFn) -> bool {
        crate::monster::services::MonsterCombatV1::hit()
            .is_some_and(|s| unsafe { (s.register)(kind, callback) })
    }

    /// # Safety
    /// Call once during provider initialization with a process-lifetime service.
    #[doc(hidden)]
    #[deprecated(note = "publish monster::services::MonsterCombatV2 instead")]
    pub unsafe fn publish(api: &'static Service) -> bool {
        unsafe { SERVICE.publish(api) }
    }

    /// Called for each positive damage submission accepted by GU for an owned monster.
    /// Several submissions in one scene frame produce separate callbacks.
    pub type DamageQueuedFn = extern "C" fn(ctx: &MonsterContext<'_>, part: u8, amount: i32);

    /// Optional species bonus added to the attack rate after GU recalculates it.
    pub type AttackRateBonusFn = extern "C" fn(ctx: &MonsterContext<'_>) -> f32;

    /// A positive GU hit credited to a hunter roster slot, or `u8::MAX` for other sources.
    pub type DamageCreditFn = extern "C" fn(ctx: &MonsterContext<'_>, source: u8);

    pub(in crate::monster) const DAMAGE_SERVICE: service::Endpoint<DamageService> =
        service::Endpoint::new(c"mhgu::MonsterDamageV1", *b"MDM1");

    #[repr(C)]
    #[doc(hidden)]
    pub struct DamageService {
        pub register_queued: unsafe extern "C" fn(MonsterKind, DamageQueuedFn) -> bool,
        pub register_credit: unsafe extern "C" fn(MonsterKind, DamageCreditFn) -> bool,
        pub register_attack_bonus: unsafe extern "C" fn(MonsterKind, AttackRateBonusFn) -> bool,
    }

    #[deprecated(note = "use monster::MonsterEntity::on_damage_queued with monster::register")]
    pub fn register_damage_queued(kind: MonsterKind, callback: DamageQueuedFn) -> bool {
        bind_damage_queued(kind, callback)
    }

    pub(in crate::monster) fn bind_damage_queued(
        kind: MonsterKind,
        callback: DamageQueuedFn,
    ) -> bool {
        crate::monster::services::MonsterCombatV1::damage()
            .is_some_and(|service| unsafe { (service.register_queued)(kind, callback) })
    }

    #[deprecated(note = "use monster::MonsterEntity::on_damage_credit with monster::register")]
    pub fn register_damage_credit(kind: MonsterKind, callback: DamageCreditFn) -> bool {
        bind_damage_credit(kind, callback)
    }

    pub(in crate::monster) fn bind_damage_credit(
        kind: MonsterKind,
        callback: DamageCreditFn,
    ) -> bool {
        crate::monster::services::MonsterCombatV1::damage()
            .is_some_and(|service| unsafe { (service.register_credit)(kind, callback) })
    }

    #[deprecated(note = "use monster::MonsterEntity::attack_rate_bonus with monster::register")]
    pub fn register_attack_rate_bonus(kind: MonsterKind, callback: AttackRateBonusFn) -> bool {
        bind_attack_rate_bonus(kind, callback)
    }

    pub(in crate::monster) fn bind_attack_rate_bonus(
        kind: MonsterKind,
        callback: AttackRateBonusFn,
    ) -> bool {
        crate::monster::services::MonsterCombatV1::damage()
            .is_some_and(|service| unsafe { (service.register_attack_bonus)(kind, callback) })
    }

    /// # Safety
    /// Provider only, during initialization with a process-lifetime service.
    #[doc(hidden)]
    #[deprecated(note = "publish monster::services::MonsterCombatV2 instead")]
    pub unsafe fn publish_damage(api: &'static DamageService) -> bool {
        unsafe { DAMAGE_SERVICE.publish(api) }
    }
}

#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub use runtime::*;
