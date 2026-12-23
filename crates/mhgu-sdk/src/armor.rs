//! Native GU 1.4 armor series registration (`rArmorSeriesData` and smithy/shop tables).

use crate::{stage::LANGUAGE_SLOTS, weapon::native::NativeShopEntry};
use core::ffi::c_char;

/// First native `mIndex` free after GU 1.4's built-in 1287 armor series (`0..=1286`).
pub const NATIVE_ARMOR_SERIES_COUNT: u32 = 1287;
/// First extended `model_id` free after GU 1.4's built-in armor model tables (`0..=799`).
pub const NATIVE_ARMOR_MODEL_LIMIT: u16 = 800;
/// Built-in growth curves in `rArmorBuildData` (`armorBuildData.abd`, `0..=21`).
pub const NATIVE_ARMOR_BUILD_COUNT: usize = 22;

/// Armor equipment part order used by `rArmorSeriesData`, `armorCreateA00..A04`,
/// `armorProcessA00`, and localized GMD slots (`0..=4`).
///
/// NOTE: GU's 3D part/model system (`off_173E650` / `sub_288D10` / `sub_15339C` cases 42 & 44)
/// uses a *different* slot numbering (`0=body, 1=arm, 2=wst, 3=leg, 4=helm`).
/// Always convert via [`ArmorPart::model_slot`] / [`ArmorPart::from_model_slot`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum ArmorPart {
    Head = 0,
    Body = 1,
    Arm = 2,
    Waist = 3,
    Leg = 4,
}

impl ArmorPart {
    pub const ALL: [Self; 5] = [Self::Head, Self::Body, Self::Arm, Self::Waist, Self::Leg];

    pub const fn from_table_index(index: usize) -> Option<Self> {
        match index {
            0 => Some(Self::Head),
            1 => Some(Self::Body),
            2 => Some(Self::Arm),
            3 => Some(Self::Waist),
            4 => Some(Self::Leg),
            _ => None,
        }
    }

    pub const fn table_index(self) -> usize {
        self as usize
    }

    /// Map table-order `ArmorPart` to GU's 3D model slot (`0=body, 1=arm, 2=wst, 3=leg, 4=helm`).
    pub const fn model_slot(self) -> u8 {
        match self {
            Self::Head => 4,
            Self::Body => 0,
            Self::Arm => 1,
            Self::Waist => 2,
            Self::Leg => 3,
        }
    }

    /// Map GU's 3D model slot (`0=body, 1=arm, 2=wst, 3=leg, 4=helm`) back to [`ArmorPart`].
    pub const fn from_model_slot(slot: u8) -> Option<Self> {
        match slot {
            0 => Some(Self::Body),
            1 => Some(Self::Arm),
            2 => Some(Self::Waist),
            3 => Some(Self::Leg),
            4 => Some(Self::Head),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[repr(C)]
pub struct ArmorPartSpec {
    pub enabled: bool,
    pub slots: u8,
    pub skill_types: [u16; 5],
    pub skill_points: [i8; 5],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct ArmorCreateRecipe {
    pub part: ArmorPart,
    /// Up to 4 linked series indices (`mNo[0..4]`). `[0, 0, 0, 0]` fills `no[0]` with this series's resolved index.
    pub no: [u16; 4],
    pub disp_flag: u16,
    pub items: [u16; 4],
    pub nums: [u8; 4],
    pub keys: [u8; 4],
    pub category: u16,
    pub rank: u16,
    pub pieces: [u16; 3],
    pub piece_nums: [u16; 3],
}

impl Default for ArmorCreateRecipe {
    fn default() -> Self {
        Self {
            part: ArmorPart::Head,
            no: [0; 4],
            disp_flag: 0,
            items: [0; 4],
            nums: [0; 4],
            keys: [0; 4],
            category: 0,
            rank: 0,
            pieces: [0; 3],
            piece_nums: [0; 3],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[repr(C)]
pub struct ArmorProcessRecipe {
    /// Up to 4 linked series indices (`mNo[0..4]`). `[0, 0, 0, 0]` fills `no[0]` with this series's resolved index.
    pub no: [u16; 4],
    pub lv: u16,
    pub items: [u16; 4],
    pub nums: [u8; 4],
    pub category: u16,
    pub rank: u16,
    pub pieces: [u16; 3],
    pub piece_nums: [u16; 3],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct ArmorPartModelOverride {
    pub part: ArmorPart,
    pub male: bool,
    pub female: bool,
    pub archive: *const c_char,
    pub model: *const c_char,
    pub chain: *const c_char,
}

impl Default for ArmorPartModelOverride {
    fn default() -> Self {
        Self {
            part: ArmorPart::Head,
            male: true,
            female: true,
            archive: core::ptr::null(),
            model: core::ptr::null(),
            chain: core::ptr::null(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct ArmorSeriesRegistration {
    /// Explicit stable `mIndex` in `NATIVE_ARMOR_SERIES_COUNT..=65535` (`0` and `< 1287` are rejected).
    pub index: u32,
    pub sort_id: u16,
    pub model_id: u16,
    pub male_wearable: bool,
    pub female_wearable: bool,
    pub blade_wearable: bool,
    pub gunner_wearable: bool,
    pub price: u32,
    pub unique_resist: u8,
    pub unique_resist_id: u8,
    /// `[fire, water, thunder, ice, dragon]`
    pub resist: [i8; 5],
    /// `[Head, Body, Arm, Waist, Leg]`
    pub parts: [ArmorPartSpec; 5],
    pub rarity: u8,
    pub max_lv: u8,
    pub max_lv_for_limit: u8,
    pub defense: u8,
    pub def_lv_up_tbl_index: u8,
    pub symbol_col: u8,
    /// `[unique_base_color, unique_base_color_id, base_col]`
    pub male_color: [u8; 3],
    /// `[unique_base_color, unique_base_color_id, base_col]`
    pub female_color: [u8; 3],
    /// `[se_type, unique_se_type, unique_se_type_id]`
    pub male_se: [u8; 3],
    /// `[se_type, unique_se_type, unique_se_type_id]`
    pub female_se: [u8; 3],
    pub gimmick_disp_type: u8,
    pub names: [[*const c_char; LANGUAGE_SLOTS]; 5],
    pub descriptions: [[*const c_char; LANGUAGE_SLOTS]; 5],
    pub creates: *const ArmorCreateRecipe,
    pub create_count: usize,
    pub processes: *const ArmorProcessRecipe,
    pub process_count: usize,
    pub shop: *const NativeShopEntry,
    pub model_overrides: *const ArmorPartModelOverride,
    pub model_override_count: usize,
}

impl Default for ArmorSeriesRegistration {
    fn default() -> Self {
        Self {
            index: 0,
            sort_id: 0,
            model_id: 0,
            male_wearable: true,
            female_wearable: true,
            blade_wearable: true,
            gunner_wearable: true,
            price: 0,
            unique_resist: 0,
            unique_resist_id: 0,
            resist: [0; 5],
            parts: [ArmorPartSpec::default(); 5],
            rarity: 1,
            max_lv: 1,
            max_lv_for_limit: 0,
            defense: 1,
            def_lv_up_tbl_index: 0,
            symbol_col: 0,
            male_color: [0; 3],
            female_color: [0; 3],
            male_se: [0; 3],
            female_se: [0; 3],
            gimmick_disp_type: 0,
            names: [[core::ptr::null(); LANGUAGE_SLOTS]; 5],
            descriptions: [[core::ptr::null(); LANGUAGE_SLOTS]; 5],
            creates: core::ptr::null(),
            create_count: 0,
            processes: core::ptr::null(),
            process_count: 0,
            shop: core::ptr::null(),
            model_overrides: core::ptr::null(),
            model_override_count: 0,
        }
    }
}

#[cfg(all(target_arch = "arm", target_endian = "little"))]
mod runtime {
    use super::ArmorSeriesRegistration;
    use crate::service;
    #[deprecated(note = "Use mhgu_sdk::equipment::when_ready")]
    pub fn when_ready(init: extern "C" fn()) {
        crate::equipment::when_ready(init);
    }
    use core::marker::PhantomData;

    #[repr(C)]
    #[doc(hidden)]
    pub struct Service {
        pub register: unsafe extern "C" fn(*const ArmorSeriesRegistration, *mut u32) -> i32,
    }

    const SERVICE: service::Endpoint<Service> =
        service::Endpoint::new(c"mhgu::ArmorRegistry", *b"ARM1");

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Error {
        ServiceUnavailable,
        Conflict,
        InvalidRegistration,
    }

    #[derive(Clone, Copy)]
    pub struct ArmorRegistry(&'static Service, PhantomData<*const ()>);

    impl ArmorRegistry {
        pub(crate) fn new(api: &'static Service) -> Self {
            Self(api, PhantomData)
        }

        #[deprecated(note = "Use EquipmentManager::current()?.armor()")]
        pub fn current() -> Option<Self> {
            unsafe { SERVICE.find_on_game_thread() }.map(|api| Self(api, PhantomData))
        }

        pub fn register(&self, series: &ArmorSeriesRegistration) -> Result<u32, Error> {
            let mut out_index = 0u32;
            match unsafe { (self.0.register)(series, &mut out_index) } {
                0 => Ok(out_index),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn armor_part_and_model_slot_bijection() {
        let expected = [
            (ArmorPart::Head, 4),
            (ArmorPart::Body, 0),
            (ArmorPart::Arm, 1),
            (ArmorPart::Waist, 2),
            (ArmorPart::Leg, 3),
        ];
        for (part, model_slot) in expected {
            assert_eq!(part.model_slot(), model_slot);
            assert_eq!(ArmorPart::from_model_slot(model_slot), Some(part));
        }
        assert_eq!(ArmorPart::from_model_slot(5), None);
    }
}
