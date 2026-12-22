//! Material recipes and GU base-value pricing for the weapon shop and smithy.

use super::WeaponEquipment;

/// Maximum zenny value supported by GU's wallet and equipment pricing.
pub const MAX_ZENNY: u32 = 9_999_999;

/// One native GU item ID and its required quantity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[repr(C)]
pub struct Material {
    pub item: u16,
    pub quantity: u16,
}

impl Material {
    pub const EMPTY: Self = Self {
        item: 0,
        quantity: 0,
    };
}

/// Maximum number of forward derivation branches per weapon.
pub const MAX_DERIVATIONS: usize = 7;

/// Up to four distinct materials. Fill unused slots with `Material::EMPTY`.
/// GU takes materials from the pouch first, then the item box. Zenny costs are
/// derived from the weapon's base-value fields (`price`, `price_change_level`,
/// `limit_level`, and `rarity`) using GU's native formulas.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[repr(C)]
pub struct Recipe {
    pub materials: [Material; 4],
}

impl Recipe {
    pub const EMPTY: Self = Self {
        materials: [Material::EMPTY; 4],
    };
}

/// GU `cWeaponBase::calcLevelPrice` (`0x12711C` + `0x1272C4`) for 0-based `upgrade`
/// (`0` = Lv.1). Returns `0` when `level_count == 0` or `upgrade >= level_count`.
pub fn level_price<W>(equipment: &WeaponEquipment<W>, level_count: usize, upgrade: u16) -> u32 {
    let upgrade = usize::from(upgrade);
    if level_count == 0 || upgrade >= level_count {
        return 0;
    }
    let price = u64::from(equipment.price.min(MAX_ZENNY));
    let rarity_zero = equipment.rarity.saturating_sub(1);
    let max_lv = level_count.saturating_sub(usize::from(equipment.limit_level));
    let pcl = usize::from(equipment.price_change_level);
    let is_limit = upgrade >= max_lv;

    let (base_add, step, count) =
        if (7..10).contains(&rarity_zero) || (rarity_zero == 10 && level_count == 5) {
            (0u64, price, upgrade + 1)
        } else if pcl != 0 {
            if is_limit {
                ((max_lv as u64 + 9) * price, 3 * price, (upgrade - max_lv) + 1)
            } else if upgrade >= pcl - 1 {
                let count = usize::from((upgrade as u8).wrapping_sub(1)) + 1;
                (10 * price, price, count)
            } else {
                (0u64, price, upgrade + 1)
            }
        } else if is_limit {
            ((max_lv as u64) * price, (13 * price) / 10, (upgrade - max_lv) + 1)
        } else {
            (0u64, price, upgrade + 1)
        };

    (base_add + step * (count as u64)).min(u64::from(MAX_ZENNY)) as u32
}

/// GU weapon shop purchase price (`3 * price`, clamped to `MAX_ZENNY`).
pub fn shop_price<W>(equipment: &WeaponEquipment<W>) -> u32 {
    (u64::from(equipment.price) * 3).min(u64::from(MAX_ZENNY)) as u32
}

/// GU smithy forge Lv.1 price (`price + price / 2`, clamped to `MAX_ZENNY`).
pub fn forge_price<W>(equipment: &WeaponEquipment<W>) -> u32 {
    let p = u64::from(equipment.price);
    (p + (p >> 1)).min(u64::from(MAX_ZENNY)) as u32
}

/// GU smithy upgrade price when improving from 0-based `from_upgrade` to `from_upgrade + 1`.
pub fn upgrade_price<W>(equipment: &WeaponEquipment<W>, level_count: usize, from_upgrade: u16) -> u32 {
    from_upgrade
        .checked_add(1)
        .map_or(0, |next| level_price(equipment, level_count, next))
}

/// GU smithy derivation price into `target` at Lv.1 (`target.price`, clamped to `MAX_ZENNY`).
pub fn derivation_price<W>(target: &WeaponEquipment<W>) -> u32 {
    target.price.min(MAX_ZENNY)
}

/// GU base resale value (before installed decoration resale values) at 0-based `upgrade`.
pub fn base_sale_price<W>(equipment: &WeaponEquipment<W>, level_count: usize, upgrade: u16) -> u32 {
    level_price(equipment, level_count, upgrade)
}

#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub use native::*;

#[cfg(all(target_arch = "arm", target_endian = "little"))]
mod native {
    use super::Recipe;
    use crate::{
        service,
        weapon::{EquipmentId, style::RegisterError},
    };

    const SERVICE: service::Endpoint<Service> =
        service::Endpoint::new(c"mhgu::WeaponTradeV3", *b"WTR3");

    #[doc(hidden)]
    #[repr(C)]
    pub struct Service {
        pub shop: extern "C" fn(u16, i32, i32) -> u32,
        pub forge: extern "C" fn(u16, Recipe) -> u32,
        pub upgrade: extern "C" fn(u16, u16, Recipe) -> u32,
        pub derive: extern "C" fn(u16, u16, u16, Recipe) -> u32,
    }

    /// # Safety
    /// Install on the GU initialization thread before weapon registration.
    #[doc(hidden)]
    pub unsafe fn publish(api: &'static Service) -> bool {
        unsafe { SERVICE.publish(api) }
    }

    fn register(call: impl FnOnce(&Service) -> u32) -> Result<(), RegisterError> {
        let api = unsafe { SERVICE.find_on_game_thread() }.ok_or(RegisterError::Invalid)?;
        match call(api) {
            0 => Ok(()),
            2 => Err(RegisterError::Conflict),
            _ => Err(RegisterError::Invalid),
        }
    }

    /// List a new level-zero instance in the weapon shop (always unlocked).
    /// Register its equipment first.
    pub fn register_shop(equipment: EquipmentId) -> Result<(), RegisterError> {
        register_shop_with_flags(equipment, 0, 0)
    }

    /// List a new level-zero instance in the weapon shop gated by GU shop unlock flags.
    /// Register its equipment first.
    pub fn register_shop_with_flags(
        equipment: EquipmentId,
        open_flag: i32,
        open_flag2: i32,
    ) -> Result<(), RegisterError> {
        register(|api| (api.shop)(equipment.get(), open_flag, open_flag2))
    }

    /// Make a new level-zero instance at the smithy.
    pub fn register_recipe(equipment: EquipmentId, recipe: Recipe) -> Result<(), RegisterError> {
        register(|api| (api.forge)(equipment.get(), recipe))
    }

    /// Improve an instance from `level` to `level + 1` at the smithy.
    pub fn register_upgrade(
        equipment: EquipmentId,
        level: u16,
        recipe: Recipe,
    ) -> Result<(), RegisterError> {
        register(|api| (api.upgrade)(equipment.get(), level, recipe))
    }

    /// Derive an instance of `equipment` (at `min_upgrade` or higher, 0-based)
    /// into a level-zero instance of `target` at the smithy.
    pub fn register_derivation(
        equipment: EquipmentId,
        min_upgrade: u16,
        target: EquipmentId,
        recipe: Recipe,
    ) -> Result<(), RegisterError> {
        register(|api| (api.derive)(equipment.get(), min_upgrade, target.get(), recipe))
    }

    /// Declare a derivation from the child equipment's side (`target` derives from `from`
    /// when `from` is at `min_upgrade` or higher, 0-based). Equivalent to
    /// [`register_derivation(from, min_upgrade, target, recipe)`].
    pub fn register_derived_from(
        target: EquipmentId,
        from: EquipmentId,
        min_upgrade: u16,
        recipe: Recipe,
    ) -> Result<(), RegisterError> {
        register_derivation(from, min_upgrade, target, recipe)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::weapon::{Element, EquipmentId, WeaponId};

    fn make_eq(rarity: u8, price: u32, price_change_level: u8, limit_level: u8) -> WeaponEquipment {
        WeaponEquipment {
            id: EquipmentId::new(4097).unwrap(),
            weapon: WeaponId::new(16).unwrap(),
            rarity,
            elements: [Element::NONE; 2],
            special_skill: 0,
            sound_material: 0,
            sound_request: 0,
            price,
            price_change_level,
            limit_level,
        }
    }

    #[test]
    fn pricing_matches_mhgu_native_weapon_formulas() {
        // Petrified Blade (w00 id=1): rar=1, price=850, pcl=6, max_lv=8, lim=3 (11 levels)
        let petrified = make_eq(1, 850, 6, 3);
        assert_eq!(shop_price(&petrified), 2550);
        assert_eq!(forge_price(&petrified), 1275);
        assert_eq!(derivation_price(&petrified), 850);
        let got: [u32; 11] = core::array::from_fn(|u| level_price(&petrified, 11, u as u16));
        assert_eq!(
            got,
            [850, 1700, 2550, 3400, 4250, 12750, 13600, 14450, 17000, 19550, 22100]
        );
        assert_eq!(upgrade_price(&petrified, 11, 0), 1700);
        assert_eq!(base_sale_price(&petrified, 11, 10), 22100);

        // Iron Sword (w00 id=11): rar=1, price=1000, pcl=6, max_lv=8, lim=3 (11 levels)
        let iron = make_eq(1, 1000, 6, 3);
        assert_eq!(shop_price(&iron), 3000);
        assert_eq!(forge_price(&iron), 1500);
        assert_eq!(derivation_price(&iron), 1000);
        let got_iron: [u32; 11] = core::array::from_fn(|u| level_price(&iron, 11, u as u16));
        assert_eq!(
            got_iron,
            [1000, 2000, 3000, 4000, 5000, 15000, 16000, 17000, 20000, 23000, 26000]
        );

        // Rare 5 (w00 id=4): rar=5, price=10000, pcl=0, max_lv=3, lim=3 (6 levels)
        let r5 = make_eq(5, 10000, 0, 3);
        let got_r5: [u32; 6] = core::array::from_fn(|u| level_price(&r5, 6, u as u16));
        assert_eq!(got_r5, [10000, 20000, 30000, 43000, 56000, 69000]);

        // Rare 8 (w00 id=128): rar=8, price=35000, pcl=0, max_lv=2, lim=1 (3 levels)
        let r8 = make_eq(8, 35000, 0, 1);
        let got_r8: [u32; 3] = core::array::from_fn(|u| level_price(&r8, 3, u as u16));
        assert_eq!(got_r8, [35000, 70000, 105000]);

        // Rare 10 (w00 id=123): rar=10, price=52000, pcl=0, max_lv=2, lim=1 (3 levels)
        let r10 = make_eq(10, 52000, 0, 1);
        let got_r10: [u32; 3] = core::array::from_fn(|u| level_price(&r10, 3, u as u16));
        assert_eq!(got_r10, [52000, 104000, 156000]);

        // Rare X 15-level with pcl (w00 id=95): rar=11, price=1400, pcl=4, max_lv=10, lim=5
        let rx_pcl = make_eq(11, 1400, 4, 5);
        assert_eq!(level_price(&rx_pcl, 15, 0), 1400);
        assert_eq!(level_price(&rx_pcl, 15, 2), 4200);
        assert_eq!(level_price(&rx_pcl, 15, 3), 18200);
        assert_eq!(level_price(&rx_pcl, 15, 12), 39200);
        assert_eq!(level_price(&rx_pcl, 15, 13), 43400);
        assert_eq!(level_price(&rx_pcl, 15, 14), 47600);

        // Rare X 15-level without pcl (w00 id=98): rar=11, price=3300, pcl=0, max_lv=10, lim=5
        let rx_nopcl = make_eq(11, 3300, 0, 5);
        assert_eq!(level_price(&rx_nopcl, 15, 0), 3300);
        assert_eq!(level_price(&rx_nopcl, 15, 12), 45870);
        assert_eq!(level_price(&rx_nopcl, 15, 13), 50160);
        assert_eq!(level_price(&rx_nopcl, 15, 14), 54450);

        // Rare X 5-level (w00 id=113): rar=11, price=15000, pcl=0, max_lv=3, lim=2
        let rx_5 = make_eq(11, 15000, 0, 2);
        let got_rx5: [u32; 5] = core::array::from_fn(|u| level_price(&rx_5, 5, u as u16));
        assert_eq!(got_rx5, [15000, 30000, 45000, 60000, 75000]);

        // Huge price saturates cleanly to MAX_ZENNY without overflow.
        let huge = make_eq(1, MAX_ZENNY, 2, 1);
        assert_eq!(shop_price(&huge), MAX_ZENNY);
        assert_eq!(forge_price(&huge), MAX_ZENNY);
        assert_eq!(derivation_price(&huge), MAX_ZENNY);
        assert_eq!(level_price(&huge, 5, 4), MAX_ZENNY);
        assert_eq!(level_price(&huge, 5, 5), 0);
        assert_eq!(upgrade_price(&huge, 5, 4), 0);
    }
}
