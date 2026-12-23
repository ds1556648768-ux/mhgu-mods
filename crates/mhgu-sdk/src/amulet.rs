//! Native GU 1.4 amulet table registration (`amuletData`, `amuletSkillData00..07`, `amuletSlotData00..03`).

use crate::stage::LANGUAGE_SLOTS;
use core::ffi::c_char;

pub const NATIVE_AMULET_TIER_COUNT: u32 = 11;
pub const AMULET_SKILL_POOLS: u8 = 8;
pub const AMULET_SLOT_POOLS: u8 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct AmuletTierRegistration {
    /// Explicit stable `mIndex` in `NATIVE_AMULET_TIER_COUNT..=255` (`0` and `< 11` are rejected).
    pub index: u32,
    pub price: u32,
    pub rarity: u8,
    pub names: [*const c_char; LANGUAGE_SLOTS],
    pub descriptions: [*const c_char; LANGUAGE_SLOTS],
}

impl Default for AmuletTierRegistration {
    fn default() -> Self {
        Self {
            index: 0,
            price: 0,
            rarity: 1,
            names: [core::ptr::null(); LANGUAGE_SLOTS],
            descriptions: [core::ptr::null(); LANGUAGE_SLOTS],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[repr(C)]
pub struct AmuletSkillEntry {
    /// Pool index (`0..=7` for `amuletSkillData00..07`).
    pub pool: u8,
    pub skill_type: u16,
    pub min_value: i8,
    pub max_value: i8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[repr(C)]
pub struct AmuletSlotEntry {
    /// Pool index (`0..=3` for `amuletSlotData00..03`).
    pub pool: u8,
    /// Weights/probabilities for `0, 1, 2, 3` slots (`sum <= 100`).
    pub probs: [u8; 4],
}

#[cfg(all(target_arch = "arm", target_endian = "little"))]
mod runtime {
    use super::{AmuletSkillEntry, AmuletSlotEntry, AmuletTierRegistration};
    use crate::service;
    #[deprecated(note = "Use mhgu_sdk::equipment::when_ready")]
    pub fn when_ready(init: extern "C" fn()) {
        crate::equipment::when_ready(init);
    }
    use core::marker::PhantomData;

    #[repr(C)]
    #[doc(hidden)]
    pub struct Service {
        pub register_tier: unsafe extern "C" fn(*const AmuletTierRegistration, *mut u32) -> i32,
        pub register_skill: unsafe extern "C" fn(*const AmuletSkillEntry) -> i32,
        pub register_slot: unsafe extern "C" fn(*const AmuletSlotEntry) -> i32,
    }

    const SERVICE: service::Endpoint<Service> =
        service::Endpoint::new(c"mhgu::AmuletRegistry", *b"AML1");

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Error {
        ServiceUnavailable,
        Conflict,
        InvalidRegistration,
    }

    #[derive(Clone, Copy)]
    pub struct AmuletRegistry(&'static Service, PhantomData<*const ()>);

    impl AmuletRegistry {
        pub(crate) fn new(api: &'static Service) -> Self {
            Self(api, PhantomData)
        }

        #[deprecated(note = "Use EquipmentManager::current()?.amulets()")]
        pub fn current() -> Option<Self> {
            unsafe { SERVICE.find_on_game_thread() }.map(|api| Self(api, PhantomData))
        }

        pub fn register_tier(&self, tier: &AmuletTierRegistration) -> Result<u32, Error> {
            let mut out_index = 0u32;
            match unsafe { (self.0.register_tier)(tier, &mut out_index) } {
                0 => Ok(out_index),
                1 => Err(Error::Conflict),
                2 => Err(Error::InvalidRegistration),
                _ => Err(Error::ServiceUnavailable),
            }
        }

        pub fn register_skill(&self, entry: &AmuletSkillEntry) -> Result<(), Error> {
            match unsafe { (self.0.register_skill)(entry) } {
                0 => Ok(()),
                1 => Err(Error::Conflict),
                2 => Err(Error::InvalidRegistration),
                _ => Err(Error::ServiceUnavailable),
            }
        }

        pub fn register_slot(&self, entry: &AmuletSlotEntry) -> Result<(), Error> {
            match unsafe { (self.0.register_slot)(entry) } {
                0 => Ok(()),
                1 => Err(Error::Conflict),
                2 => Err(Error::InvalidRegistration),
                _ => Err(Error::ServiceUnavailable),
            }
        }
    }

    #[doc(hidden)]
    pub unsafe fn publish(api: &'static Service) -> bool {
        unsafe { SERVICE.publish(api) }
    }
}

#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub use runtime::*;
