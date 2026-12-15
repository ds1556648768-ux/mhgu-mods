//! Hunter-attributed damage events, independent of custom monster registrations.
use crate::monster::MonsterKind;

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
    use super::HunterDamage;
    use crate::service;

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
}

#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub use runtime::*;
