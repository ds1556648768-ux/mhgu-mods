//! Optional per-species rules for GU's incoming status hits and restraints.
use super::{ActionId, MonsterKind, context::MonsterContext};
use crate::service;

/// Status channels queued by GU 9D8B4, in native order.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum HitAilment {
    Sleep = 11,
    Poison = 12,
    Paralysis = 13,
    Tranq = 14,
    Blast = 15,
}

#[repr(C)]
pub struct AilmentRules {
    pub buildup: Option<extern "C" fn(HitAilment, i16) -> i16>,
    /// Use the DT tune thresholds without the quest's KO and abnormal-status rates.
    pub base_thresholds: bool,
    pub allow_ground_hold: bool,
    pub allow_capture: bool,
    /// Offset of the first poison tick in GU frames. Zero selects the native schedule.
    pub first_poison_tick: u16,
    /// Retain the current poison threshold and pause its buildup decay until recovery.
    pub hold_poison_threshold: bool,
    /// Called once after GU has initialized a group-10 reaction and its timers.
    pub on_reaction_enter: Option<extern "C" fn(&mut MonsterContext<'_>, ActionId)>,
}

pub(in crate::monster) const SERVICE: service::Endpoint<Service> =
    service::Endpoint::new(c"mhgu::MonsterAilments", *b"MAI1");

#[doc(hidden)]
#[repr(C)]
pub struct Service {
    pub register: extern "C" fn(MonsterKind, &'static AilmentRules) -> bool,
    pub allows_ground_hold: extern "C" fn(MonsterKind) -> bool,
}

#[deprecated(note = "use monster::MonsterEntity::ailments with monster::register")]
pub fn register(kind: MonsterKind, rules: &'static AilmentRules) -> bool {
    bind(kind, rules)
}

pub(in crate::monster) fn bind(kind: MonsterKind, rules: &'static AilmentRules) -> bool {
    crate::monster::services::MonsterCombatV1::ailments().is_some_and(|s| (s.register)(kind, rules))
}

pub(crate) fn allows_ground_hold(kind: MonsterKind) -> bool {
    crate::monster::services::MonsterCombatV1::ailments()
        .is_none_or(|s| (s.allows_ground_hold)(kind))
}

/// # Safety
/// The provider must remain resident for the process lifetime.
#[doc(hidden)]
#[deprecated(note = "publish monster::services::MonsterCombatV1 instead")]
pub unsafe fn publish(api: &'static Service) -> bool {
    unsafe { SERVICE.publish(api) }
}
