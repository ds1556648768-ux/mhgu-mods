//! Native weapon identity and optional SDK weapon extensions.

#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub mod catalogue;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub mod controller;
pub mod customization;
pub mod native;
pub mod style;
pub mod trade;

/// A GU hunter weapon type, suitable for indexing native weapon tables.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(transparent)]
pub struct WeaponKind(u8);

impl WeaponKind {
    pub const COUNT: usize = 15;

    pub const fn from_gu(id: u8) -> Option<Self> {
        if (id as usize) < Self::COUNT {
            Some(Self(id))
        } else {
            None
        }
    }

    pub const fn gu_id(self) -> u8 {
        self.0
    }
}

/// Stable SDK identity of a custom weapon.
///
/// `0..=15` are reserved for GU's native weapon types; custom weapons start at
/// `16` ([`WeaponId::FIRST_CUSTOM`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(transparent)]
pub struct WeaponId(u16);

impl WeaponId {
    pub const FIRST_CUSTOM: u16 = 16;

    pub const fn is_custom(id: u16) -> bool {
        id >= Self::FIRST_CUSTOM
    }

    pub const fn new(id: u16) -> Option<Self> {
        if id < Self::FIRST_CUSTOM {
            None
        } else {
            Some(Self(id))
        }
    }

    pub const fn style_key(self) -> u32 {
        0x10000 | self.0 as u32
    }

    pub const fn get(self) -> u16 {
        self.0
    }
}

/// An SDK weapon class, shared by its equipment and hunting styles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct Weapon {
    pub id: WeaponId,
    /// Gunner equipment when true, Blademaster otherwise.
    pub ranged: bool,
    /// Icon slot shown beside this weapon type.
    pub icon: u8,
}

/// Global ID shared by independent weapons and native classes backed by SDK instances.
///
/// `0..=255` are reserved for GU native weapon rows. Class is never inferred from ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(transparent)]
pub struct EquipmentId(u16);

impl EquipmentId {
    pub const FIRST_CUSTOM: u16 = native::MAX_NATIVE_WEAPON_INDEX + 1;

    pub const fn is_custom(id: u16) -> bool {
        id >= Self::FIRST_CUSTOM
    }

    pub const fn new(id: u16) -> Option<Self> {
        if id < Self::FIRST_CUSTOM {
            None
        } else {
            Some(Self(id))
        }
    }
    pub const fn get(self) -> u16 {
        self.0
    }
}

/// Resources provided by this weapon. Paths use GU resource
/// names relative to nativeNX, without file extensions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EquipmentModel {
    pub archive: &'static core::ffi::CStr,
    pub model: &'static core::ffi::CStr,
}

/// One registered weapon's base data, shared by all its upgrade levels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct WeaponEquipment<W = WeaponId> {
    pub id: EquipmentId,
    pub weapon: W,
    /// Display rarity (1-based, 1..=11), applied to the weapon type's icon.
    pub rarity: u8,
    /// GU mElement and, for dual-element equipment, mElement2.
    pub elements: [Element; 2],
    /// GU mSpecialSkill, mSndMaterial and mSrqrNo identifiers.
    pub special_skill: u8,
    pub sound_material: u8,
    pub sound_request: u16,
    /// GU mPrice base value (0..=9_999_999).
    pub price: u32,
    /// GU mPriceChangeLv (0 = none, >= 2 = 1-based level for +10x jump).
    pub price_change_level: u8,
    /// GU mMaxLvForLimit (number of trailing G-rank limit-break levels; 0 = none).
    pub limit_level: u8,
}

/// One of the two element/status channels in a GU weapon definition.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[repr(transparent)]
pub struct Element(u8);
impl Element {
    pub const NONE: Self = Self(0);

    pub const fn from_raw(id: u8) -> Self {
        Self(id)
    }
    pub const FIRE: Self = Self(1);
    pub const WATER: Self = Self(2);
    pub const THUNDER: Self = Self(3);
    pub const ICE: Self = Self(5);
    pub const DRAGON: Self = Self(4);
    pub const POISON: Self = Self(6);
    pub const PARALYSIS: Self = Self(7);
    pub const SLEEP: Self = Self(8);
    pub const BLAST: Self = Self(9);
    pub const fn id(self) -> u8 {
        self.0
    }
}

/// GU level-row values. Index zero describes the newly forged equipment.
/// Sharpness selects a GU kireajiData row and its native gauge level.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[repr(C)]
pub struct EquipmentLevel {
    pub attack: i16,
    pub element_values: [i16; 2],
    pub defense: u8,
    pub affinity: i8,
    pub slots: u8,
    pub sharpness_type: u8,
    pub sharpness_level: u8,
}

/// A weapon instance owned by the currently loaded hunter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct WeaponInstance {
    pub id: u32,
    pub equipment: EquipmentId,
    pub upgrade: u16,
}

/// Class stored in the equipment manager’s definition table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u16)]
pub enum EquippedWeapon {
    Native(WeaponKind),
    Custom(WeaponId),
}

impl EquippedWeapon {
    /// Manifest weapon class. Equipment numbers are independent of this value.
    pub const fn get(self) -> u16 {
        match self {
            Self::Native(kind) => kind.gu_id() as u16,
            Self::Custom(id) => id.get(),
        }
    }
}

#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub mod registry;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weapon_id_protects_native_range() {
        for raw in 0..WeaponId::FIRST_CUSTOM {
            assert!(WeaponId::new(raw).is_none(), "expected {raw} to be rejected");
            assert!(!WeaponId::is_custom(raw));
        }
        for raw in [WeaponId::FIRST_CUSTOM, 17, 18, u16::MAX] {
            let id = WeaponId::new(raw).expect("custom id should be accepted");
            assert!(WeaponId::is_custom(raw));
            assert_eq!(id.get(), raw);
            assert_eq!(id.style_key(), 0x10000 | u32::from(raw));
        }
    }

    #[test]
    fn equipment_id_protects_native_range() {
        for raw in 0..EquipmentId::FIRST_CUSTOM {
            assert!(
                EquipmentId::new(raw).is_none(),
                "expected native equipment id {raw} to be rejected"
            );
            assert!(!EquipmentId::is_custom(raw));
        }
        for raw in [EquipmentId::FIRST_CUSTOM, 257, 4097, u16::MAX] {
            let id = EquipmentId::new(raw).expect("custom equipment id should be accepted");
            assert!(EquipmentId::is_custom(raw));
            assert_eq!(id.get(), raw);
        }
    }

    #[test]
    fn weapon_equipment_layout_matches_c_abi() {
        assert_eq!(core::mem::size_of::<WeaponEquipment>(), 20);
        assert_eq!(core::mem::align_of::<WeaponEquipment>(), 4);
        assert_eq!(core::mem::offset_of!(WeaponEquipment, price), 12);
        assert_eq!(core::mem::offset_of!(WeaponEquipment, price_change_level), 16);
        assert_eq!(core::mem::offset_of!(WeaponEquipment, limit_level), 17);
    }
}
