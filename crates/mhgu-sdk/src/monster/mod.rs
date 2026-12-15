//! Monster identity, action identifiers, and extensible behavior interfaces for MHGU 1.4.
//!
//! Value types and declarative rule profiles compile on all targets (including host tools).
//! Runtime context and registration bindings are available on Switch ARM32 targets.

pub mod emc;
pub mod hit;
pub mod policy;
pub mod program;

#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub mod ailments;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub mod behavior;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub mod context;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub mod direction;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub mod network;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
mod registration;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
#[doc(hidden)]
pub mod services;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub mod species;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub use registration::*;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub mod world;

/// GU packed monster species identifier (`[actor + 46576]`).
///
/// Layout (matches GU `0x4ECF8` / `0x6FB14`):
/// - bits `0..=7`: base species ID (`1..=255`, `emXXX`)
/// - bits `8..=11`: variant / sub-kind (`0..=15`, `_YY`)
/// - bit `12`: small-monster flag (`0x1000`, `emsXXX_YY`)
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(transparent)]
pub struct MonsterKind(pub u16);

impl MonsterKind {
    pub const fn new(id: u16) -> Self {
        Self(id)
    }

    /// Construct a packed large-monster species or variant ID (`base_id` in `1..=255`, `sub_id` in `0..=15`).
    pub const fn large(base_id: u8, sub_id: u8) -> Option<Self> {
        if base_id == 0 || sub_id > 15 {
            None
        } else {
            Some(Self(((sub_id as u16) << 8) | (base_id as u16)))
        }
    }

    /// Construct a base large-monster ID (`sub_id == 0`).
    pub const fn base(base_id: u8) -> Option<Self> {
        Self::large(base_id, 0)
    }

    pub const fn get(self) -> u16 {
        self.0
    }

    /// Low byte: base species ID (`[actor + 46580]`).
    pub const fn base_id(self) -> u8 {
        self.0 as u8
    }

    /// Bits `8..=11`: variant / sub-kind (`[actor + 46581]`, `0..=15`).
    pub const fn sub_id(self) -> u8 {
        ((self.0 >> 8) & 0xF) as u8
    }

    /// Bit `12`: whether this packed ID denotes a small monster (`ems`).
    pub const fn is_small(self) -> bool {
        (self.0 & 0x1000) != 0
    }

    /// Whether this ID is a valid large-monster species/variant (`base_id` in `1..=255`, `sub_id` in `0..=15`, no upper flags).
    pub const fn is_valid_large(self) -> bool {
        self.base_id() != 0 && (self.0 & 0xF000) == 0
    }
}

/// Quest difficulty tier for monster behavior scoping.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum QuestRank {
    Low = 0,
    High = 1,
    Arena = 2,
    G = 3,
}

/// Optional FFI-safe filter field (`present == false` means wildcard).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct OptionalU8 {
    pub present: bool,
    pub value: u8,
}

impl OptionalU8 {
    pub const NONE: Self = Self {
        present: false,
        value: 0,
    };

    pub const fn some(value: u8) -> Self {
        Self {
            present: true,
            value,
        }
    }

    pub const fn get(self) -> Option<u8> {
        if self.present { Some(self.value) } else { None }
    }
}

/// Optional FFI-safe `u16` filter field (`present == false` means wildcard).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct OptionalU16 {
    pub present: bool,
    pub value: u16,
}

impl OptionalU16 {
    pub const NONE: Self = Self {
        present: false,
        value: 0,
    };

    pub const fn some(value: u16) -> Self {
        Self {
            present: true,
            value,
        }
    }

    pub const fn get(self) -> Option<u16> {
        if self.present { Some(self.value) } else { None }
    }
}

/// Scope selector matching a monster species (or all variants of a base species)
/// and optional variant/quest/map filters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct MonsterSelector {
    pub kind: MonsterKind,
    /// Subspecies / variant byte (`[actor + 46581]`, `0..=15`), if constrained.
    pub sub_kind: OptionalU8,
    /// Quest rank (`QuestRank as u8`), if constrained.
    pub rank: OptionalU8,
    /// Quest map ID, if constrained.
    pub map_id: OptionalU16,
}

impl MonsterSelector {
    /// Match a specific packed species/variant ID (constrains both `base_id` and `sub_id`).
    pub const fn for_species(kind: MonsterKind) -> Self {
        Self {
            kind: MonsterKind(kind.0 & 0x10FF),
            sub_kind: OptionalU8::some(kind.sub_id()),
            rank: OptionalU8::NONE,
            map_id: OptionalU16::NONE,
        }
    }

    /// Match all variants of a large-monster base species (`base_id` in `1..=255`).
    pub const fn for_base(base_id: u8) -> Self {
        Self {
            kind: MonsterKind(base_id as u16),
            sub_kind: OptionalU8::NONE,
            rank: OptionalU8::NONE,
            map_id: OptionalU16::NONE,
        }
    }

    /// Match by `MonsterKind`: if `kind.sub_id() != 0`, constrains to that variant;
    /// otherwise matches all variants of `kind.base_id()` unless `with_sub_kind` is chained.
    pub const fn for_kind(kind: MonsterKind) -> Self {
        if kind.sub_id() != 0 {
            Self::for_species(kind)
        } else {
            Self {
                kind,
                sub_kind: OptionalU8::NONE,
                rank: OptionalU8::NONE,
                map_id: OptionalU16::NONE,
            }
        }
    }

    pub const fn with_sub_kind(mut self, sub_kind: u8) -> Self {
        self.sub_kind = OptionalU8::some(sub_kind);
        self
    }

    pub const fn with_rank(mut self, rank: QuestRank) -> Self {
        self.rank = OptionalU8::some(rank as u8);
        self
    }

    pub const fn with_map(mut self, map_id: u16) -> Self {
        self.map_id = OptionalU16::some(map_id);
        self
    }

    /// Check whether this selector matches the given monster instance attributes.
    pub const fn matches(
        &self,
        kind: MonsterKind,
        sub_kind: u8,
        rank: Option<QuestRank>,
        map_id: Option<u16>,
    ) -> bool {
        if self.kind.base_id() != kind.base_id() || self.kind.is_small() != kind.is_small() {
            return false;
        }
        if let Some(expected) = self.sub_kind.get() {
            if expected != sub_kind {
                return false;
            }
        } else if self.kind.sub_id() != 0 && self.kind.sub_id() != sub_kind {
            return false;
        }
        if let Some(expected_rank) = self.rank.get() {
            match rank {
                Some(actual) if (actual as u8) == expected_rank => {}
                _ => return false,
            }
        }
        if let Some(expected_map) = self.map_id.get() {
            match map_id {
                Some(actual) if actual == expected_map => {}
                _ => return false,
            }
        }
        true
    }

    /// Specificity score for resolving overlapping registrations (higher wins).
    pub const fn specificity(&self) -> u8 {
        let mut score = 1u8;
        if self.sub_kind.present {
            score += 1;
        }
        if self.rank.present {
            score += 2;
        }
        if self.map_id.present {
            score += 4;
        }
        score
    }
}

/// GU monster action `(group, slot)` passed to `sub_76154` and stored at `[actor + 29664..29665]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(C)]
pub struct ActionId {
    pub group: u8,
    pub slot: u8,
}

impl ActionId {
    pub const ANY_GROUP: u8 = u8::MAX;
    pub const ANY_SLOT: u8 = u8::MAX;
    pub const ANY: Self = Self::new(Self::ANY_GROUP, Self::ANY_SLOT);

    pub const fn new(group: u8, slot: u8) -> Self {
        Self { group, slot }
    }
}

/// Transition mode passed as `a4` to GU's monster action dispatcher (`sub_76154`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum TransitionMode {
    Normal = 0,
    Force = 1,
    Event = 2,
    Sync = 4,
    Interrupt = 5,
}

impl TransitionMode {
    pub const fn from_raw(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Normal),
            1 => Some(Self::Force),
            2 => Some(Self::Event),
            4 => Some(Self::Sync),
            5 => Some(Self::Interrupt),
            _ => None,
        }
    }
}

/// Decision returned by behavior hooks and declarative rule evaluation.
///
/// `Native` preserves GU's stock C++ behavior when no override applies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub enum ActionDecision {
    Native,
    Replace {
        action: ActionId,
        mode: TransitionMode,
    },
    Block,
}

/// High-level monster lifecycle and combat state events.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub enum BehaviorEvent {
    Spawned,
    AreaChanged { from: u8, to: u8 },
    PartThresholdCrossed { part: u8 },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selector_matches_and_ranks_specificity() {
        let general = MonsterSelector::for_kind(MonsterKind(1));
        let mapped = general.with_map(31);
        let ranked = mapped.with_rank(QuestRank::G);

        assert!(general.matches(MonsterKind(1), 0, Some(QuestRank::Low), Some(5)));
        assert!(general.matches(MonsterKind::large(1, 4).unwrap(), 4, Some(QuestRank::G), Some(5)));
        assert!(!general.matches(MonsterKind(2), 0, Some(QuestRank::Low), Some(5)));
        assert!(!mapped.matches(MonsterKind(1), 0, Some(QuestRank::G), Some(5)));
        assert!(mapped.matches(MonsterKind(1), 0, Some(QuestRank::G), Some(31)));
        assert!(ranked.matches(MonsterKind(1), 0, Some(QuestRank::G), Some(31)));
        assert!(!ranked.matches(MonsterKind(1), 0, Some(QuestRank::High), Some(31)));

        assert!(ranked.specificity() > mapped.specificity());
        assert!(mapped.specificity() > general.specificity());

        let base_only = MonsterSelector::for_species(MonsterKind::large(57, 0).unwrap());
        let deviant = MonsterSelector::for_species(MonsterKind::large(57, 4).unwrap());
        let custom_var = MonsterSelector::for_base(57).with_sub_kind(6);
        assert!(base_only.matches(MonsterKind(57), 0, None, None));
        assert!(!base_only.matches(MonsterKind(0x0439), 4, None, None));
        assert!(deviant.matches(MonsterKind(0x0439), 4, None, None));
        assert!(!deviant.matches(MonsterKind(57), 0, None, None));
        assert!(custom_var.matches(MonsterKind::large(57, 6).unwrap(), 6, None, None));
        assert!(!custom_var.matches(MonsterKind(0x0439), 4, None, None));
        assert!(deviant.specificity() > MonsterSelector::for_base(57).specificity());
    }

    #[test]
    fn monster_kind_packing_and_validation() {
        let z = MonsterKind::base(57).unwrap();
        assert_eq!(z.get(), 57);
        assert_eq!(z.base_id(), 57);
        assert_eq!(z.sub_id(), 0);
        assert!(!z.is_small());
        assert!(z.is_valid_large());

        let thunderlord = MonsterKind::large(57, 4).unwrap();
        assert_eq!(thunderlord.get(), 0x0439);
        assert_eq!(thunderlord.base_id(), 57);
        assert_eq!(thunderlord.sub_id(), 4);
        assert!(!thunderlord.is_small());
        assert!(thunderlord.is_valid_large());

        assert!(MonsterKind::large(0, 0).is_none());
        assert!(MonsterKind::large(57, 16).is_none());
        assert!(!MonsterKind(0).is_valid_large());
        assert!(!MonsterKind(0x0100).is_valid_large());
        assert!(!MonsterKind(0x1001).is_valid_large());
        assert!(MonsterKind(0x1001).is_small());
    }
}

pub mod rewards;
