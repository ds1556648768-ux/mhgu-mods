//! Shared equipment identity, template parameters and the game-thread equipment manager.

pub mod effects;
pub(crate) mod legacy;
mod params;
pub mod traits;

pub use params::{ParamField, ParamType, ParamValue, ParamView};

use crate::armor::ArmorPart;

/// Category encoded in the EEF1 and ETR1 callback ABI.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum EquipmentTargetKind {
    /// A GU weapon class, including a registered full-width ID.
    NativeWeapon = 0,
    /// Global lookup request, or an independent class in a resolved callback.
    ExtendedWeapon = 1,
    ArmorPart = 2,
}

/// An equipment binding. Template callbacks always receive the resolved target.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(C)]
pub struct EquipmentTarget {
    pub kind: EquipmentTargetKind,
    /// `WeaponKind::gu_id()` for `NativeWeapon`, `ArmorPart::table_index()` (`0..=4`)
    /// or `0xFF` (all parts) for `ArmorPart`, and `0` for `ExtendedWeapon`.
    pub sub_kind: u8,
    /// Full weapon ID (class-local below 256), or the armor series number.
    pub id: u16,
    /// Configured `model_id` for `NativeWeapon` / `ArmorPart`, or `0` for `ExtendedWeapon`.
    pub model_id: u16,
    pub _pad: u16,
}

impl EquipmentTarget {
    // Translate a resolved class into the original eight-byte callback layout.
    #[doc(hidden)]
    pub const fn for_weapon(class: u16, id: u16, model_id: u16) -> Self {
        let custom = crate::weapon::WeaponId::is_custom(class);
        Self {
            kind: if custom {
                EquipmentTargetKind::ExtendedWeapon
            } else {
                EquipmentTargetKind::NativeWeapon
            },
            sub_kind: if custom { 0 } else { class as u8 },
            id,
            model_id,
            _pad: 0,
        }
    }

    pub const fn armor_part(series: u16, part: Option<ArmorPart>, model_id: u16) -> Self {
        let sub_kind = match part {
            Some(p) => p as u8,
            None => 0xFF,
        };
        Self {
            kind: EquipmentTargetKind::ArmorPart,
            sub_kind,
            id: series,
            model_id,
            _pad: 0,
        }
    }

    /// Key tuple ignoring `model_id` and `_pad` for cross-lookup consistency.
    pub const fn key(self) -> (u8, u8, u16) {
        (self.kind as u8, self.sub_kind, self.id)
    }
}

/// Runtime-assigned identifier for a registered template.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(transparent)]
pub struct TemplateId(pub u32);

impl TemplateId {
    pub const NONE: Self = Self(0);

    pub const fn new(raw: u32) -> Option<Self> {
        if raw == 0 { None } else { Some(Self(raw)) }
    }

    pub const fn get(self) -> u32 {
        self.0
    }
}

/// Opaque per-equipment plugin instance handle returned by `instantiate` (`0` = rejected).
pub type InstanceHandle = usize;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegisterError {
    Conflict,
    Invalid,
    NotFound,
}

/// The seven positions in a GU hunter's equipment set. Armor uses table order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum EquipmentSlot {
    Weapon,
    Armor(ArmorPart),
    Amulet,
}

impl EquipmentSlot {
    pub const ALL: [Self; 7] = [
        Self::Weapon,
        Self::Armor(ArmorPart::Head),
        Self::Armor(ArmorPart::Body),
        Self::Armor(ArmorPart::Arm),
        Self::Armor(ArmorPart::Waist),
        Self::Armor(ArmorPart::Leg),
        Self::Amulet,
    ];

    pub const fn index(self) -> usize {
        match self {
            Self::Weapon => 0,
            Self::Armor(part) => 1 + part.table_index(),
            Self::Amulet => 6,
        }
    }
}

/// A resolved GU item. Only weapons and armor have a model and a one-based level.
/// Equipment numbers belong to their category, so a series and a tier cannot
/// accidentally resolve to a weapon with the same number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum EquipmentView {
    Weapon {
        class: u16,
        id: u16,
        model_id: u16,
        level: u16,
    },
    Armor {
        part: ArmorPart,
        series: u16,
        model_id: u16,
        level: u16,
    },
    Amulet {
        tier: u8,
    },
}

impl EquipmentView {
    pub const fn slot(self) -> EquipmentSlot {
        match self {
            Self::Weapon { .. } => EquipmentSlot::Weapon,
            Self::Armor { part, .. } => EquipmentSlot::Armor(part),
            Self::Amulet { .. } => EquipmentSlot::Amulet,
        }
    }

    /// EEF1 and ETR1 only define callbacks for weapons and armor.
    pub const fn target(self) -> Option<EquipmentTarget> {
        match self {
            Self::Weapon {
                class,
                id,
                model_id,
                ..
            } => Some(EquipmentTarget::for_weapon(class, id, model_id)),
            Self::Armor {
                part,
                series,
                model_id,
                ..
            } => Some(EquipmentTarget::armor_part(series, Some(part), model_id)),
            Self::Amulet { .. } => None,
        }
    }
}

#[cfg(all(target_arch = "arm", target_endian = "little"))]
mod service;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub use service::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equipment_slots_have_distinct_record_indices_and_identity() {
        assert_eq!(
            EquipmentSlot::ALL.map(EquipmentSlot::index),
            [0, 1, 2, 3, 4, 5, 6]
        );
        let armor = EquipmentView::Armor {
            part: ArmorPart::Leg,
            series: 140,
            model_id: 901,
            level: 3,
        };
        let weapon = EquipmentView::Weapon {
            class: 0,
            id: 140,
            model_id: 901,
            level: 3,
        };
        let amulet = EquipmentView::Amulet { tier: 140 };
        assert_eq!(armor.slot(), EquipmentSlot::Armor(ArmorPart::Leg));
        assert_ne!(
            armor.target().unwrap().key(),
            weapon.target().unwrap().key()
        );
        assert_eq!(amulet.slot(), EquipmentSlot::Amulet);
        assert_eq!(amulet.target(), None);
    }

    #[test]
    fn equipment_target_constructors_and_keys() {
        let weapon = EquipmentTarget {
            kind: EquipmentTargetKind::NativeWeapon,
            sub_kind: 0,
            id: 140,
            model_id: 0,
            _pad: 0,
        };
        assert_ne!(
            weapon.key(),
            EquipmentTarget {
                sub_kind: 1,
                ..weapon
            }
            .key()
        );
        assert_eq!(
            weapon.key(),
            EquipmentTarget {
                model_id: 210,
                ..weapon
            }
            .key()
        );
        assert_eq!(core::mem::size_of::<EquipmentTarget>(), 8);

        let ap_head = EquipmentTarget::armor_part(1300, Some(ArmorPart::Head), 850);
        assert_eq!(ap_head.sub_kind, 0);
        let ap_all = EquipmentTarget::armor_part(1300, None, 850);
        assert_eq!(ap_all.sub_kind, 0xFF);
        assert_ne!(ap_head.key(), ap_all.key());
    }
}
