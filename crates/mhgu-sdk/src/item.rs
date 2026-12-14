//! Append-only custom item / material registration for MHGU 1.4 (`rItemData`).
//!
//! Retail GU 1.4 defines `2991` `rItemData` rows (`0` empty sentinel, `1..=2990`
//! retail items). Custom items must use explicit stable IDs in `2991..=65534`;
//! overwriting or patching any retail item row or text is rejected.

use core::ffi::CStr;

/// Number of retail `rItemData` rows in GU 1.4 (`0..=2990`, where `0` is empty).
pub const NATIVE_ITEM_COUNT: u16 = 2991;
/// First custom item ID available to content plugins and JSON manifests.
pub const FIRST_CUSTOM_ITEM_ID: u16 = NATIVE_ITEM_COUNT;
/// Highest valid custom item ID (`0xFFFF` is reserved as an invalid sentinel).
pub const MAX_CUSTOM_ITEM_ID: u16 = u16::MAX - 1;
/// Number of language slots indexed by GU's language byte (`0..=8`:
/// `jpn, eng, fre, spa, ger, ita, kor, chT, chS`).
pub const LANGUAGE_SLOTS: usize = 9;

/// Return whether `id` is a valid append-only custom item ID (`2991..=65534`).
pub const fn is_valid_custom_item_id(id: u16) -> bool {
    id >= FIRST_CUSTOM_ITEM_ID && id <= MAX_CUSTOM_ITEM_ID
}

/// Core fields mapped directly onto one 56-byte GU `rItemData` entry (`0x185694`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct ItemRowData {
    /// Stable custom item ID (`2991..=65534`).
    pub id: u16,
    /// Sort key in item box / lists (`mSortId`, offset `+16`). Defaults to `id`.
    pub sort_id: u16,
    /// Sell price in zenny (`mSell`, offset `+28`).
    pub sell_price: u32,
    /// Buy price in zenny (`mBuy`, offset `+32`).
    pub buy_price: u32,
    /// Category / crafting type tags (`mCategoryType[0..8]`, offsets `+38..+54`).
    pub category_types: [u16; 8],
    /// Item class (`mType`, offset `+12`). `0` = standard item / material.
    pub item_type: u8,
    /// Rarity byte (`mRare`, offset `+13`).
    pub rarity: u8,
    /// Maximum pouch/box stack size (`mMaxCount`, offset `+14`, `1..=99`).
    pub max_carry: u8,
    /// GU item icon tile index (`mIconType`, offset `+24`).
    pub icon_type: u8,
    /// GU item icon color index (`mIconCol`, offset `+25`).
    pub icon_color: u8,
    /// Item use/UI sound type (`mSeType`, offset `+26`).
    pub se_type: u8,
    /// Category value (`mCategoryValue`, offset `+36`).
    pub category_value: u8,
    /// Account item (`mSeisan`, offset `+18`).
    pub account: bool,
    /// Supply item (`mShikyu`, offset `+19`).
    pub supply: bool,
    /// Consumable / eatable flag (`mEatable`, offset `+20`).
    pub eatable: bool,
    /// Eligible for the in-quest item selector (`mShowWindow`, offset `+21`).
    pub show_window: bool,
    /// Appraisal item (`mKantei`, offset `+22`).
    pub appraise: bool,
    /// Combination / material flag (`mChougou`, offset `+4`).
    pub chougou: bool,
    /// Infinite use flag (`mInfinity`, offset `+23`).
    pub infinity: bool,
    pub _pad: [u8; 2],
}

impl ItemRowData {
    /// Convenience constructor for a standard monster / quest material (`max_carry = 99`, `show_window = false`).
    pub const fn material(
        id: u16,
        rarity: u8,
        sell_price: u32,
        icon_type: u8,
        icon_color: u8,
    ) -> Self {
        Self {
            id,
            sort_id: id,
            sell_price,
            buy_price: sell_price.saturating_mul(10),
            category_types: [0; 8],
            item_type: 0,
            rarity,
            max_carry: 99,
            icon_type,
            icon_color,
            se_type: 0,
            category_value: 0,
            account: false,
            supply: false,
            eatable: false,
            show_window: false,
            appraise: false,
            chougou: false,
            infinity: false,
            _pad: [0; 2],
        }
    }
}

/// Localized UTF-8 item text (`itemData_*.gmd`).
#[derive(Clone, Copy)]
pub enum ItemText {
    /// Single UTF-8 string used for all languages.
    Single(&'static CStr),
    /// Per-language UTF-8 strings indexed by GU language byte (`0..=8`).
    /// `None` entries fall back to `eng` (`[1]`) or the first `Some` entry.
    Localized([Option<&'static CStr>; LANGUAGE_SLOTS]),
}

/// Complete declarative definition of a custom item or material.
#[derive(Clone, Copy)]
pub struct ItemDefinition {
    pub data: ItemRowData,
    pub name: ItemText,
    pub description: ItemText,
}

#[cfg(all(target_arch = "arm", target_endian = "little"))]
mod runtime {
    use super::{
        ItemDefinition, ItemRowData, ItemText, LANGUAGE_SLOTS, is_valid_custom_item_id,
    };
    use core::{ffi::c_char, marker::PhantomData, ptr};

    /// FFI payload passed across the `mhgu::ItemRegistry` (`ITM1`) ABI boundary.
    #[repr(C)]
    #[doc(hidden)]
    pub struct ItemRegistration {
        pub data: ItemRowData,
        pub names: [*const c_char; LANGUAGE_SLOTS],
        pub descriptions: [*const c_char; LANGUAGE_SLOTS],
    }

    #[repr(C)]
    #[doc(hidden)]
    pub struct Service {
        pub register: unsafe extern "C" fn(*const ItemRegistration) -> i32,
        pub is_native: extern "C" fn(u16) -> bool,
        pub is_registered: extern "C" fn(u16) -> bool,
    }

    const SERVICE: crate::service::Endpoint<Service> =
        crate::service::Endpoint::new(c"mhgu::ItemRegistry", *b"ITM1");

    crate::service::startup_queue!(
        SERVICE,
        c"mhgu::ItemRegistry::Startup",
        b"IMS1",
        "Run `init` on GU's game thread once the item registration service is ready.",
        "Drain queued item registration callbacks after `mhgu-sdk-runtime` publishes `mhgu::ItemRegistry`."
    );

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Error {
        ServiceUnavailable,
        InvalidDefinition,
        Occupied,
    }

    /// Game-thread handle to `mhgu-sdk-runtime`'s item registry service.
    #[derive(Clone, Copy)]
    pub struct ItemRegistry(&'static Service, PhantomData<*const ()>);

    impl ItemRegistry {
        /// Acquire the item registry on GU's game thread.
        pub fn current() -> Option<Self> {
            unsafe { SERVICE.find_on_game_thread() }.map(|api| Self(api, PhantomData))
        }

        /// Return whether `id` belongs to GU's retail `rItemData` table (`1..=2990`).
        pub fn is_native(&self, id: u16) -> bool {
            (self.0.is_native)(id)
        }

        /// Return whether `id` has been registered as a custom item.
        pub fn is_registered(&self, id: u16) -> bool {
            (self.0.is_registered)(id)
        }

        /// Return whether `id` is an unoccupied custom item ID (`2991..=65534`).
        pub fn is_available(&self, id: u16) -> bool {
            is_valid_custom_item_id(id) && !self.is_native(id) && !self.is_registered(id)
        }

        /// Register an append-only custom item or material.
        /// Re-registering the exact same definition is idempotent.
        pub fn register(&self, def: &ItemDefinition) -> Result<(), Error> {
            if !is_valid_custom_item_id(def.data.id)
                || def.data.max_carry == 0
                || def.data.max_carry > 99
            {
                return Err(Error::InvalidDefinition);
            }
            let pack = |text: ItemText| -> [*const c_char; LANGUAGE_SLOTS] {
                match text {
                    ItemText::Single(s) => [s.as_ptr(); LANGUAGE_SLOTS],
                    ItemText::Localized(list) => {
                        let mut out = [ptr::null(); LANGUAGE_SLOTS];
                        for (dst, src) in out.iter_mut().zip(list.iter()) {
                            if let Some(s) = src {
                                *dst = s.as_ptr();
                            }
                        }
                        out
                    }
                }
            };
            let payload = ItemRegistration {
                data: def.data,
                names: pack(def.name),
                descriptions: pack(def.description),
            };
            match unsafe { (self.0.register)(&payload) } {
                0 => Ok(()),
                1 => Err(Error::Occupied),
                _ => Err(Error::InvalidDefinition),
            }
        }
    }

    /// # Safety
    /// Call once during provider initialization with a process-lifetime service.
    #[doc(hidden)]
    pub unsafe fn publish(api: &'static Service) -> bool {
        unsafe { SERVICE.publish(api) }
    }
}

#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub use runtime::{
    Error, ItemRegistration, ItemRegistry, Service, finish_startup, publish, when_ready,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn item_id_range_protects_retail_rows() {
        assert!(!is_valid_custom_item_id(0));
        assert!(!is_valid_custom_item_id(1));
        assert!(!is_valid_custom_item_id(NATIVE_ITEM_COUNT - 1));
        assert!(is_valid_custom_item_id(NATIVE_ITEM_COUNT));
        assert!(is_valid_custom_item_id(4096));
        assert!(is_valid_custom_item_id(MAX_CUSTOM_ITEM_ID));
        assert!(!is_valid_custom_item_id(u16::MAX));
    }

    #[test]
    fn material_constructor_sets_sensible_defaults() {
        let m = ItemRowData::material(3000, 9, 5000, 12, 4);
        assert_eq!(m.id, 3000);
        assert_eq!(m.sort_id, 3000);
        assert_eq!(m.rarity, 9);
        assert_eq!(m.max_carry, 99);
        assert_eq!(m.sell_price, 5000);
        assert_eq!(m.buy_price, 50000);
        assert!(!m.show_window);
        assert!(!m.account);
        assert!(!m.supply);
    }
}
