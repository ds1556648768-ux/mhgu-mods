//! Native GU 1.4 data table layouts and idempotent table extension helpers.

use alloc::collections::BTreeMap;
use core::mem;
use mhgu_sdk::{
    amulet::{AmuletSkillEntry, AmuletSlotEntry, AmuletTierRegistration},
    armor::{ArmorCreateRecipe, ArmorPart, ArmorProcessRecipe, ArmorSeriesRegistration},
    sync::Shared,
    weapon::{
        WeaponKind,
        native::{
            NativePlayerWeaponListEntry, NativeShopEntry, NativeWeaponBase, NativeWeaponCreate,
            NativeWeaponLevel, NativeWeaponProcess,
        },
    },
};

#[derive(Clone, Copy)]
pub(super) struct TableFns {
    pub stride: usize,
    pub alloc: u32,
    pub free: u32,
    pub ctor: u32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum BaseVariant {
    /// Standard layout (`w00, w01, w02, w03, w07, w10, w12`).
    Standard,
    /// Extra channel byte at `+22` shifting `mColorIndex` to `+23` (`w08, w09, w11, w13, w14`).
    ExtraByte,
    /// Bowgun layout with no `mElement` byte (`w04, w06`).
    Bowgun,
}

impl BaseVariant {
    fn sort_offset(self) -> usize {
        match self {
            Self::Bowgun => 22,
            Self::Standard | Self::ExtraByte => 24,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum LevelVariant {
    /// 20B melee (`w00, w01, w02, w03, w07, w13`).
    Melee,
    /// 20B gunlance (`+18: mShootLevel, +19: mSlotCount`).
    Gunlance,
    /// 20B hunting horn (`+18: mFueMusicType, +19: mSlotCount`).
    HuntingHorn,
    /// 24B dual-channel (`+18..20: i16/u16 extra, +20: mSlotCount`; `w08, w11, w14`).
    Dual24,
    /// 36B bow (`w10`).
    Bow,
    /// 104B bowgun (`w04, w06`).
    Bowgun,
}

#[derive(Clone, Copy)]
pub(super) struct WeaponTableDesc {
    pub kind: u8,
    pub s_equip_slot: usize, // offset within sEquipData dwords: base=20+s, level=34+s, msg=48+s
    pub gmd_global: u32,
    pub base_variant: BaseVariant,
    pub level_variant: LevelVariant,
    pub base_fns: TableFns,
    pub level_fns: TableFns,
    pub msg_fns: TableFns,
    pub shop_slot: usize, // 505..=518
    pub shop_fns: TableFns,
}

pub(super) const NATIVE_WEAPON_COUNT: usize = 14;

pub(super) const WEAPON_TABLES: [WeaponTableDesc; NATIVE_WEAPON_COUNT] = [
    WeaponTableDesc {
        kind: 0,
        s_equip_slot: 0,
        gmd_global: 0x1856B20,
        base_variant: BaseVariant::Standard,
        level_variant: LevelVariant::Melee,
        base_fns: TableFns { stride: 40, alloc: 0xF55C8, free: 0xF5604, ctor: 0xF5630 },
        level_fns: TableFns { stride: 20, alloc: 0xF6F18, free: 0xF6F54, ctor: 0xF6F80 },
        msg_fns: TableFns { stride: 8, alloc: 0xF7AEC, free: 0xF7B28, ctor: 0xF7B54 },
        shop_slot: 505,
        shop_fns: TableFns { stride: 16, alloc: 0x4B0FA0, free: 0x4B0FDC, ctor: 0x4B1008 },
    },
    WeaponTableDesc {
        kind: 1,
        s_equip_slot: 1,
        gmd_global: 0x1856B24,
        base_variant: BaseVariant::Standard,
        level_variant: LevelVariant::Melee,
        base_fns: TableFns { stride: 40, alloc: 0xF80F0, free: 0xF812C, ctor: 0xF8158 },
        level_fns: TableFns { stride: 20, alloc: 0xF9A6C, free: 0xF9AA8, ctor: 0xF9AD4 },
        msg_fns: TableFns { stride: 8, alloc: 0xFA640, free: 0xFA67C, ctor: 0xFA6A8 },
        shop_slot: 506,
        shop_fns: TableFns { stride: 16, alloc: 0x4B14A4, free: 0x4B14E0, ctor: 0x4B150C },
    },
    WeaponTableDesc {
        kind: 2,
        s_equip_slot: 2,
        gmd_global: 0x1856B28,
        base_variant: BaseVariant::Standard,
        level_variant: LevelVariant::Melee,
        base_fns: TableFns { stride: 40, alloc: 0xFAC44, free: 0xFAC80, ctor: 0xFACAC },
        level_fns: TableFns { stride: 20, alloc: 0xFC594, free: 0xFC5D0, ctor: 0xFC5FC },
        msg_fns: TableFns { stride: 8, alloc: 0xFD168, free: 0xFD1A4, ctor: 0xFD1D0 },
        shop_slot: 507,
        shop_fns: TableFns { stride: 16, alloc: 0x4B19A8, free: 0x4B19E4, ctor: 0x4B1A10 },
    },
    WeaponTableDesc {
        kind: 3,
        s_equip_slot: 3,
        gmd_global: 0x1856B2C,
        base_variant: BaseVariant::Standard,
        level_variant: LevelVariant::Melee,
        base_fns: TableFns { stride: 40, alloc: 0xFD76C, free: 0xFD7A8, ctor: 0xFD7D4 },
        level_fns: TableFns { stride: 20, alloc: 0xFF0BC, free: 0xFF0F8, ctor: 0xFF124 },
        msg_fns: TableFns { stride: 8, alloc: 0xFFC90, free: 0xFFCCC, ctor: 0xFFCF8 },
        shop_slot: 508,
        shop_fns: TableFns { stride: 16, alloc: 0x4B1EAC, free: 0x4B1EE8, ctor: 0x4B1F14 },
    },
    WeaponTableDesc {
        kind: 4,
        s_equip_slot: 4,
        gmd_global: 0x1856B30,
        base_variant: BaseVariant::Bowgun,
        level_variant: LevelVariant::Bowgun,
        base_fns: TableFns { stride: 40, alloc: 0x100288, free: 0x1002C4, ctor: 0x1002F0 },
        level_fns: TableFns { stride: 104, alloc: 0x101ACC, free: 0x101B08, ctor: 0x101B34 },
        msg_fns: TableFns { stride: 8, alloc: 0x1078A0, free: 0x1078DC, ctor: 0x107908 },
        shop_slot: 509,
        shop_fns: TableFns { stride: 16, alloc: 0x4B23B0, free: 0x4B23EC, ctor: 0x4B2418 },
    },
    WeaponTableDesc {
        kind: 6,
        s_equip_slot: 5,
        gmd_global: 0x1856B34,
        base_variant: BaseVariant::Bowgun,
        level_variant: LevelVariant::Bowgun,
        base_fns: TableFns { stride: 40, alloc: 0x107E98, free: 0x107ED4, ctor: 0x107F00 },
        level_fns: TableFns { stride: 104, alloc: 0x1096DC, free: 0x109718, ctor: 0x109744 },
        msg_fns: TableFns { stride: 8, alloc: 0x10F518, free: 0x10F554, ctor: 0x10F580 },
        shop_slot: 510,
        shop_fns: TableFns { stride: 16, alloc: 0x4B28B4, free: 0x4B28F0, ctor: 0x4B291C },
    },
    WeaponTableDesc {
        kind: 7,
        s_equip_slot: 6,
        gmd_global: 0x1856B38,
        base_variant: BaseVariant::Standard,
        level_variant: LevelVariant::Melee,
        base_fns: TableFns { stride: 40, alloc: 0x10FB1C, free: 0x10FB58, ctor: 0x10FB84 },
        level_fns: TableFns { stride: 20, alloc: 0x11146C, free: 0x1114A8, ctor: 0x1114D4 },
        msg_fns: TableFns { stride: 8, alloc: 0x112040, free: 0x11207C, ctor: 0x1120A8 },
        shop_slot: 511,
        shop_fns: TableFns { stride: 16, alloc: 0x4B2DB8, free: 0x4B2DF4, ctor: 0x4B2E20 },
    },
    WeaponTableDesc {
        kind: 8,
        s_equip_slot: 7,
        gmd_global: 0x1856B3C,
        base_variant: BaseVariant::ExtraByte,
        level_variant: LevelVariant::Dual24,
        base_fns: TableFns { stride: 40, alloc: 0x112640, free: 0x11267C, ctor: 0x1126A8 },
        level_fns: TableFns { stride: 24, alloc: 0x114080, free: 0x1140BC, ctor: 0x1140E8 },
        msg_fns: TableFns { stride: 8, alloc: 0x114D00, free: 0x114D3C, ctor: 0x114D68 },
        shop_slot: 512,
        shop_fns: TableFns { stride: 16, alloc: 0x4B32BC, free: 0x4B32F8, ctor: 0x4B3324 },
    },
    WeaponTableDesc {
        kind: 9,
        s_equip_slot: 8,
        gmd_global: 0x1856B40,
        base_variant: BaseVariant::ExtraByte,
        level_variant: LevelVariant::Gunlance,
        base_fns: TableFns { stride: 40, alloc: 0x115300, free: 0x11533C, ctor: 0x115368 },
        level_fns: TableFns { stride: 20, alloc: 0x116D38, free: 0x116D74, ctor: 0x116DA0 },
        msg_fns: TableFns { stride: 8, alloc: 0x1179F8, free: 0x117A34, ctor: 0x117A60 },
        shop_slot: 513,
        shop_fns: TableFns { stride: 16, alloc: 0x4B37C0, free: 0x4B37FC, ctor: 0x4B3828 },
    },
    WeaponTableDesc {
        kind: 10,
        s_equip_slot: 9,
        gmd_global: 0x1856B44,
        base_variant: BaseVariant::Standard,
        level_variant: LevelVariant::Bow,
        base_fns: TableFns { stride: 40, alloc: 0x117FFC, free: 0x118038, ctor: 0x118064 },
        level_fns: TableFns { stride: 36, alloc: 0x119948, free: 0x119984, ctor: 0x1199B0 },
        msg_fns: TableFns { stride: 8, alloc: 0x11B440, free: 0x11B47C, ctor: 0x11B4A8 },
        shop_slot: 514,
        shop_fns: TableFns { stride: 16, alloc: 0x4B3CC4, free: 0x4B3D00, ctor: 0x4B3D2C },
    },
    WeaponTableDesc {
        kind: 11,
        s_equip_slot: 10,
        gmd_global: 0x1856B48,
        base_variant: BaseVariant::ExtraByte,
        level_variant: LevelVariant::Dual24,
        base_fns: TableFns { stride: 40, alloc: 0x11BA40, free: 0x11BA7C, ctor: 0x11BAA8 },
        level_fns: TableFns { stride: 24, alloc: 0x11D4AC, free: 0x11D4E8, ctor: 0x11D514 },
        msg_fns: TableFns { stride: 8, alloc: 0x11E148, free: 0x11E184, ctor: 0x11E1B0 },
        shop_slot: 515,
        shop_fns: TableFns { stride: 16, alloc: 0x4B41C8, free: 0x4B4204, ctor: 0x4B4230 },
    },
    WeaponTableDesc {
        kind: 12,
        s_equip_slot: 11,
        gmd_global: 0x1856B4C,
        base_variant: BaseVariant::Standard,
        level_variant: LevelVariant::HuntingHorn,
        base_fns: TableFns { stride: 40, alloc: 0x11E74C, free: 0x11E788, ctor: 0x11E7B4 },
        level_fns: TableFns { stride: 20, alloc: 0x120094, free: 0x1200D0, ctor: 0x1200FC },
        msg_fns: TableFns { stride: 8, alloc: 0x120D78, free: 0x120DB4, ctor: 0x120DE0 },
        shop_slot: 516,
        shop_fns: TableFns { stride: 16, alloc: 0x4B46CC, free: 0x4B4708, ctor: 0x4B4734 },
    },
    WeaponTableDesc {
        kind: 13,
        s_equip_slot: 12,
        gmd_global: 0x1856B50,
        base_variant: BaseVariant::ExtraByte,
        level_variant: LevelVariant::Melee,
        base_fns: TableFns { stride: 40, alloc: 0x121378, free: 0x1213B4, ctor: 0x1213E0 },
        level_fns: TableFns { stride: 20, alloc: 0x122DB8, free: 0x122DF4, ctor: 0x122E20 },
        msg_fns: TableFns { stride: 8, alloc: 0x12398C, free: 0x1239C8, ctor: 0x1239F4 },
        shop_slot: 517,
        shop_fns: TableFns { stride: 16, alloc: 0x4B4BD0, free: 0x4B4C0C, ctor: 0x4B4C38 },
    },
    WeaponTableDesc {
        kind: 14,
        s_equip_slot: 13,
        gmd_global: 0x1856B54,
        base_variant: BaseVariant::ExtraByte,
        level_variant: LevelVariant::Dual24,
        base_fns: TableFns { stride: 40, alloc: 0x123F8C, free: 0x123FC8, ctor: 0x123FF4 },
        level_fns: TableFns { stride: 24, alloc: 0x1259CC, free: 0x125A08, ctor: 0x125A34 },
        msg_fns: TableFns { stride: 8, alloc: 0x12664C, free: 0x126688, ctor: 0x1266B4 },
        shop_slot: 518,
        shop_fns: TableFns { stride: 16, alloc: 0x4B50D4, free: 0x4B5110, ctor: 0x4B513C },
    },
];

pub(super) const WEAPON_CREATE_FNS: TableFns =
    TableFns { stride: 44, alloc: 0x4BD8A4, free: 0x4BD8E0, ctor: 0x4BD90C };
pub(super) const WEAPON_PROCESS_FNS: TableFns =
    TableFns { stride: 36, alloc: 0x4BED0C, free: 0x4BED48, ctor: 0x4BED74 };
pub(super) const PWL_FNS: TableFns =
    TableFns { stride: 20, alloc: 0x26BFC4, free: 0x26C000, ctor: 0x26C02C };

pub(super) const ARMOR_SERIES_FNS: TableFns =
    TableFns { stride: 140, alloc: 0xD4768, free: 0xD47A4, ctor: 0xD47D0 };
pub(super) const ARMOR_BUILD_FNS: TableFns =
    TableFns { stride: 24, alloc: 0xD082C, free: 0xD0868, ctor: 0xD0894 };
pub(super) const ARMOR_CREATE_FNS: TableFns =
    TableFns { stride: 48, alloc: 0x4A7F4C, free: 0x4A7F88, ctor: 0x4A7FB4 };
pub(super) const ARMOR_PROCESS_FNS: TableFns =
    TableFns { stride: 44, alloc: 0x4A94F8, free: 0x4A9534, ctor: 0x4A9560 };
pub(super) const ARMOR_SHOP_SLOT: usize = 519;
pub(super) const ARMOR_SHOP_FNS: TableFns =
    TableFns { stride: 16, alloc: 0x4B0A9C, free: 0x4B0AD8, ctor: 0x4B0B04 };

pub(super) const AMULET_DATA_FNS: TableFns =
    TableFns { stride: 16, alloc: 0xCDE9C, free: 0xCDED8, ctor: 0xCDF04 };
pub(super) const AMULET_SKILL_FNS: TableFns =
    TableFns { stride: 8, alloc: 0xCE49C, free: 0xCE4D8, ctor: 0xCE504 };
pub(super) const AMULET_SLOT_FNS: TableFns =
    TableFns { stride: 8, alloc: 0xCE9C0, free: 0xCE9FC, ctor: 0xCEA28 };

pub(super) fn weapon_table(kind: WeaponKind) -> Option<&'static WeaponTableDesc> {
    WEAPON_TABLES.iter().find(|t| t.kind == kind.gu_id())
}

// GU 142268 asks the base row's virtual method at +52 for its sort ID.
// Read the same fields for both resident and archived records, without
// constructing temporary equipment or requiring live armor wrappers.
pub(super) fn sort_id(kind: u8, id: u16) -> u16 {
    let (slot, stride, offset) = match kind {
        1..=5 => (15, ARMOR_SERIES_FNS.stride, 8),
        7..=21 => {
            let Some(d) = weapon_table(WeaponKind::from_gu(kind - 7).unwrap()) else {
                return id;
            };
            (
                20 + d.s_equip_slot,
                d.base_fns.stride,
                d.base_variant.sort_offset(),
            )
        }
        // Charm CDD48 -> CE338 returns the tier index itself.
        _ => return id,
    };
    unsafe {
        let manager = read_u32(forge::mem::text_addr() + 0x1856b18);
        if manager == 0 {
            return id;
        }
        let table = read_u32(manager + 4 * slot as u32);
        if table == 0 || u32::from(id) >= read_u32(table + 100) {
            return id;
        }
        let rows = read_u32(table + 108);
        if rows == 0 {
            return id;
        }
        read_at(rows + u32::from(id) * stride as u32, offset)
    }
}

// Tracks `(table_obj, current_data_ptr)` so repeated calls never double-extend
// the same table buffer while freshly loaded table objects still extend once.
static EXTENDED_BUFFERS: Shared<BTreeMap<(u32, u32), core::ops::Range<usize>>> =
    Shared::new(BTreeMap::new());

// Rows already present when we extended the table may belong to another mod.
pub(super) fn added_row(obj: u32, rows: u32, index: usize) -> bool {
    EXTENDED_BUFFERS.with(|seen| seen.get(&(obj, rows)).is_some_and(|range| range.contains(&index)))
}

unsafe fn read_at<T: Copy>(base: u32, offset: usize) -> T {
    unsafe { ((base as usize + offset) as *const T).read_unaligned() }
}

unsafe fn write_at<T: Copy>(base: u32, offset: usize, value: T) {
    unsafe { ((base as usize + offset) as *mut T).write_unaligned(value) };
}

pub(super) unsafe fn read_u32(addr: u32) -> u32 {
    unsafe { (addr as *const u32).read_unaligned() }
}

pub(super) unsafe fn is_table_extended(obj: u32) -> bool {
    obj != 0 && EXTENDED_BUFFERS.with(|seen| seen.contains_key(&(obj, unsafe { read_u32(obj + 108) })))
}

pub(super) unsafe fn extend_table(
    obj: u32,
    fns: TableFns,
    new_count: usize,
    fill: impl FnOnce(u32, usize, usize),
) -> Option<usize> {
    if obj == 0 {
        return None;
    }
    let old_count = unsafe { read_u32(obj + 100) } as usize;
    let old_ptr = unsafe { read_u32(obj + 108) };
    if EXTENDED_BUFFERS.with(|seen| seen.contains_key(&(obj, old_ptr))) {
        return Some(old_count);
    }
    if new_count <= old_count {
        EXTENDED_BUFFERS.with(|seen| {
            seen.insert((obj, old_ptr), old_count..old_count);
        });
        return Some(old_count);
    }
    let byte_len = fns.stride.checked_mul(new_count)?.checked_add(8)?;
    let base = forge::mem::text_addr();
    let alloc: unsafe extern "C" fn(u32, u32) -> u32 =
        unsafe { mem::transmute(base + fns.alloc) };
    let free: unsafe extern "C" fn(u32) -> u32 = unsafe { mem::transmute(base + fns.free) };
    let ctor: unsafe extern "C" fn(u32) -> u32 = unsafe { mem::transmute(base + fns.ctor) };

    let new_hdr = unsafe { alloc(byte_len as u32, 16) };
    if new_hdr == 0 {
        return None;
    }
    unsafe {
        *(new_hdr as *mut u32) = fns.stride as u32;
        *((new_hdr + 4) as *mut u32) = new_count as u32;
        let new_ptr = new_hdr + 8;
        if old_ptr != 0 && old_count != 0 {
            core::ptr::copy_nonoverlapping(
                old_ptr as *const u8,
                new_ptr as *mut u8,
                old_count * fns.stride,
            );
        }
        for row_idx in old_count..new_count {
            ctor(new_ptr + (row_idx * fns.stride) as u32);
        }
        fill(new_ptr, old_count, new_count);
        if old_ptr != 0 {
            free(old_ptr - 8);
        }
        *((obj + 108) as *mut u32) = new_ptr;
        *((obj + 100) as *mut u32) = new_count as u32;
        EXTENDED_BUFFERS.with(|seen| {
            seen.insert((obj, new_ptr), old_count..new_count);
        });
    }
    Some(old_count)
}

/// Write a `rWeaponXXBaseData` row at `row_ptr`.
pub(super) unsafe fn write_weapon_base(
    row_ptr: u32,
    variant: BaseVariant,
    index: u16,
    entry: &NativeWeaponBase,
) {
    unsafe {
        write_at::<u32>(row_ptr, 4, u32::from(index));
        write_at::<u16>(row_ptr, 8, entry.model_id);
        write_at::<u16>(row_ptr, 10, entry.srqr_no);
        write_at::<u8>(row_ptr, 12, entry.snd_material);
        write_at::<u8>(row_ptr, 13, entry.max_lv_for_limit); // overwritten in sub_13DDB0
        write_at::<u8>(row_ptr, 14, entry.max_lv_for_limit);
        write_at::<u8>(row_ptr, 15, entry.rarity);
        write_at::<u32>(row_ptr, 16, entry.price);
        write_at::<u8>(row_ptr, 20, entry.price_change_lv);
        write_at::<u16>(row_ptr, variant.sort_offset(), entry.sort_id);

        match variant {
            BaseVariant::Standard => {
                write_at::<u8>(row_ptr, 21, entry.element);
                write_at::<u8>(row_ptr, 22, entry.color_index);
                write_at::<u8>(row_ptr, 26, entry.named);
                write_at::<u8>(row_ptr, 27, entry.special_skill);
                write_at::<[u8; 5]>(row_ptr, 28, entry.derive_lv);
                write_at::<[u8; 5]>(row_ptr, 33, entry.derive_id);
            }
            BaseVariant::ExtraByte => {
                write_at::<u8>(row_ptr, 21, entry.element);
                write_at::<u8>(row_ptr, 22, entry.element2_or_extra);
                write_at::<u8>(row_ptr, 23, entry.color_index);
                write_at::<u8>(row_ptr, 26, entry.named);
                write_at::<u8>(row_ptr, 27, entry.special_skill);
                write_at::<[u8; 5]>(row_ptr, 28, entry.derive_lv);
                write_at::<[u8; 5]>(row_ptr, 33, entry.derive_id);
            }
            BaseVariant::Bowgun => {
                write_at::<u8>(row_ptr, 21, entry.color_index);
                write_at::<u8>(row_ptr, 24, entry.named);
                write_at::<u8>(row_ptr, 25, entry.special_skill);
                write_at::<[u8; 5]>(row_ptr, 26, entry.derive_lv);
                write_at::<[u8; 5]>(row_ptr, 31, entry.derive_id);
            }
        }
    }
}

/// Patch an empty or matching derivation slot on a `rWeaponXXBaseData` row.
pub(super) unsafe fn patch_weapon_base_derivation(
    row_ptr: u32,
    variant: BaseVariant,
    level: u8,
    target: u8,
) -> bool {
    let (lv_off, id_off) = match variant {
        BaseVariant::Standard | BaseVariant::ExtraByte => (28, 33),
        BaseVariant::Bowgun => (26, 31),
    };
    unsafe {
        let mut lvs: [u8; 5] = read_at(row_ptr, lv_off);
        let mut ids: [u8; 5] = read_at(row_ptr, id_off);
        if let Some(slot) = ids.iter().position(|&id| id == target) {
            lvs[slot] = level;
        } else if let Some(slot) = ids.iter().position(|&id| id == 0) {
            lvs[slot] = level;
            ids[slot] = target;
        } else {
            return false;
        }
        write_at::<[u8; 5]>(row_ptr, lv_off, lvs);
        write_at::<[u8; 5]>(row_ptr, id_off, ids);
    }
    true
}

/// Write a `rWeaponXXLevelData` row at `row_ptr`.
pub(super) unsafe fn write_weapon_level(
    row_ptr: u32,
    variant: LevelVariant,
    row_index: u32,
    weapon_no: u8,
    lvl: &NativeWeaponLevel,
) {
    unsafe {
        write_at::<u32>(row_ptr, 4, row_index);
        write_at::<u8>(row_ptr, 8, weapon_no);
        write_at::<u8>(row_ptr, 9, lvl.level);

        match variant {
            LevelVariant::Melee | LevelVariant::Gunlance | LevelVariant::HuntingHorn | LevelVariant::Dual24 => {
                write_at::<u8>(row_ptr, 10, lvl.kire_type);
                write_at::<u8>(row_ptr, 11, lvl.kire_level);
                write_at::<i16>(row_ptr, 12, lvl.attack);
                write_at::<u8>(row_ptr, 14, lvl.defense);
                write_at::<i8>(row_ptr, 15, lvl.affinity);
                write_at::<i16>(row_ptr, 16, lvl.element_value);
                match variant {
                    LevelVariant::Melee => {
                        write_at::<u8>(row_ptr, 18, lvl.slots);
                    }
                    LevelVariant::Gunlance | LevelVariant::HuntingHorn => {
                        write_at::<u8>(row_ptr, 18, lvl.element_value2_or_extra as u8);
                        write_at::<u8>(row_ptr, 19, lvl.slots);
                    }
                    LevelVariant::Dual24 => {
                        write_at::<i16>(row_ptr, 18, lvl.element_value2_or_extra);
                        write_at::<u8>(row_ptr, 20, lvl.slots);
                    }
                    _ => {}
                }
            }
            LevelVariant::Bow => {
                write_at::<i16>(row_ptr, 10, lvl.attack);
                write_at::<u8>(row_ptr, 12, lvl.defense);
                write_at::<i8>(row_ptr, 13, lvl.affinity);
                write_at::<i16>(row_ptr, 14, lvl.element_value);
                write_at::<u8>(row_ptr, 16, lvl.slots);
                write_at::<u8>(row_ptr, 17, lvl.arc_shot);
                write_at::<u8>(row_ptr, 18, lvl.charge_levels);
                write_at::<[u8; 4]>(row_ptr, 19, lvl.charge_shots);
                write_at::<[u8; 12]>(row_ptr, 23, lvl.coatings);
            }
            LevelVariant::Bowgun => {
                write_at::<i16>(row_ptr, 10, lvl.attack);
                write_at::<u8>(row_ptr, 12, lvl.defense);
                write_at::<i8>(row_ptr, 13, lvl.affinity);
                write_at::<u8>(row_ptr, 14, lvl.slots);
                write_at::<u8>(row_ptr, 15, lvl.deviation);
                write_at::<u8>(row_ptr, 16, lvl.reload_speed);
                write_at::<u8>(row_ptr, 17, lvl.recoil);
                write_at::<[u8; 5]>(row_ptr, 18, lvl.special_shots);
                write_at::<[u8; 5]>(row_ptr, 23, lvl.unique_shell);
                write_at::<[u8; 5]>(row_ptr, 28, lvl.unique_have_shell_count);
                write_at::<[u8; 5]>(row_ptr, 33, lvl.unique_shell_count);
                write_at::<[u8; 33]>(row_ptr, 38, lvl.load_shell_count);
                write_at::<[u8; 33]>(row_ptr, 71, lvl.load_enable_shell);
            }
        }
    }
}

pub(super) unsafe fn write_msg_index(row_ptr: u32, m_index: u32) {
    unsafe { write_at::<u32>(row_ptr, 4, m_index) };
}

pub(super) unsafe fn write_weapon_create(row_ptr: u32, weapon_no: u16, c: &NativeWeaponCreate) {
    unsafe {
        write_at::<u16>(row_ptr, 4, c.lv);
        write_at::<u16>(row_ptr, 6, weapon_no);
        write_at::<u16>(row_ptr, 8, c.disp_flag);
        write_at::<[u16; 4]>(row_ptr, 10, c.items);
        write_at::<[u8; 4]>(row_ptr, 18, c.nums);
        write_at::<[u8; 4]>(row_ptr, 22, c.keys);
        write_at::<u16>(row_ptr, 26, c.category);
        write_at::<u16>(row_ptr, 28, c.rank);
        write_at::<[u16; 3]>(row_ptr, 30, c.pieces);
        write_at::<[u16; 3]>(row_ptr, 36, c.piece_nums);
    }
}

pub(super) unsafe fn write_weapon_process(row_ptr: u32, weapon_no: u16, p: &NativeWeaponProcess) {
    unsafe {
        write_at::<u16>(row_ptr, 4, weapon_no);
        write_at::<u16>(row_ptr, 6, p.lv);
        write_at::<[u16; 4]>(row_ptr, 8, p.items);
        write_at::<[u8; 4]>(row_ptr, 16, p.nums);
        write_at::<u16>(row_ptr, 20, p.category);
        write_at::<u16>(row_ptr, 22, p.rank);
        write_at::<[u16; 3]>(row_ptr, 24, p.pieces);
        write_at::<[u16; 3]>(row_ptr, 30, p.piece_nums);
    }
}

pub(super) unsafe fn write_shop_entry(row_ptr: u32, equip_no: u16, shop: &NativeShopEntry) {
    unsafe {
        write_at::<u16>(row_ptr, 4, equip_no);
        write_at::<i32>(row_ptr, 8, shop.open_flag);
        write_at::<i32>(row_ptr, 12, shop.open_flag2);
    }
}

pub(super) unsafe fn write_pwl_entry(row_ptr: u32, pwl: &NativePlayerWeaponListEntry) {
    unsafe {
        write_at::<u32>(row_ptr, 4, pwl.gmk_mot_no);
        write_at::<u32>(row_ptr, 8, pwl.disp_type);
        write_at::<u32>(row_ptr, 12, pwl.carry_type);
        write_at::<[u8; 4]>(row_ptr, 16, pwl.sub_param);
    }
}

pub(super) unsafe fn write_armor_series(
    row_ptr: u32,
    index: u32,
    entry: &ArmorSeriesRegistration,
) {
    unsafe {
        write_at::<u32>(row_ptr, 4, index);
        write_at::<u16>(row_ptr, 8, entry.sort_id);
        for (i, part) in entry.parts.iter().enumerate() {
            write_at::<u8>(row_ptr, 10 + i, u8::from(part.enabled));
            let skill_base = 36 + 16 * i;
            write_at::<[u16; 5]>(row_ptr, skill_base, part.skill_types);
            write_at::<[i8; 5]>(row_ptr, skill_base + 10, part.skill_points);
            write_at::<u8>(row_ptr, 120 + i, part.slots);
        }
        write_at::<u16>(row_ptr, 16, entry.model_id);
        write_at::<u8>(row_ptr, 18, u8::from(entry.male_wearable));
        write_at::<u8>(row_ptr, 19, u8::from(entry.female_wearable));
        write_at::<u8>(row_ptr, 20, u8::from(entry.blade_wearable));
        write_at::<u8>(row_ptr, 21, u8::from(entry.gunner_wearable));
        write_at::<u32>(row_ptr, 24, entry.price);
        write_at::<u8>(row_ptr, 28, entry.unique_resist);
        write_at::<u8>(row_ptr, 29, entry.unique_resist_id);
        write_at::<[i8; 5]>(row_ptr, 30, entry.resist);
        write_at::<u8>(row_ptr, 115, entry.rarity);
        write_at::<u8>(row_ptr, 116, entry.max_lv);
        write_at::<u8>(row_ptr, 117, entry.max_lv_for_limit);
        write_at::<u8>(row_ptr, 118, entry.defense);
        write_at::<u8>(row_ptr, 119, entry.def_lv_up_tbl_index);
        write_at::<u8>(row_ptr, 125, entry.symbol_col);
        write_at::<[u8; 3]>(row_ptr, 126, entry.male_color);
        write_at::<[u8; 3]>(row_ptr, 129, entry.female_color);
        write_at::<[u8; 3]>(row_ptr, 132, [entry.male_se[0], entry.male_se[1], entry.male_se[2]]);
        write_at::<[u8; 3]>(
            row_ptr,
            135,
            [entry.female_se[0], entry.female_se[1], entry.female_se[2]],
        );
        write_at::<u8>(row_ptr, 138, entry.gimmick_disp_type);
    }
}

pub(super) unsafe fn write_armor_build(row_ptr: u32, add_def: &[u8; 20]) {
    unsafe { write_at::<[u8; 20]>(row_ptr, 4, *add_def) };
}

pub(super) unsafe fn write_armor_create(row_ptr: u32, resolved_series: u16, c: &ArmorCreateRecipe) {
    let mut no = c.no;
    if no == [0; 4] {
        no[0] = resolved_series;
    }
    unsafe {
        write_at::<[u16; 4]>(row_ptr, 4, no);
        write_at::<u16>(row_ptr, 12, c.disp_flag);
        write_at::<[u16; 4]>(row_ptr, 14, c.items);
        write_at::<[u8; 4]>(row_ptr, 22, c.nums);
        write_at::<[u8; 4]>(row_ptr, 26, c.keys);
        write_at::<u16>(row_ptr, 30, c.category);
        write_at::<u16>(row_ptr, 32, c.rank);
        write_at::<[u16; 3]>(row_ptr, 34, c.pieces);
        write_at::<[u16; 3]>(row_ptr, 40, c.piece_nums);
    }
}

pub(super) unsafe fn write_armor_process(
    row_ptr: u32,
    resolved_series: u16,
    p: &ArmorProcessRecipe,
) {
    let mut no = p.no;
    if no == [0; 4] {
        no[0] = resolved_series;
    }
    unsafe {
        write_at::<[u16; 4]>(row_ptr, 4, no);
        write_at::<u16>(row_ptr, 12, p.lv);
        write_at::<[u16; 4]>(row_ptr, 14, p.items);
        write_at::<[u8; 4]>(row_ptr, 22, p.nums);
        write_at::<u16>(row_ptr, 26, p.category);
        write_at::<u16>(row_ptr, 28, p.rank);
        write_at::<[u16; 3]>(row_ptr, 30, p.pieces);
        write_at::<[u16; 3]>(row_ptr, 36, p.piece_nums);
    }
}

pub(super) unsafe fn write_amulet_tier(row_ptr: u32, index: u32, t: &AmuletTierRegistration) {
    unsafe {
        write_at::<u32>(row_ptr, 4, index);
        write_at::<u32>(row_ptr, 8, t.price);
        write_at::<u8>(row_ptr, 12, t.rarity);
    }
}

pub(super) unsafe fn write_amulet_skill(row_ptr: u32, s: &AmuletSkillEntry) {
    unsafe {
        write_at::<u16>(row_ptr, 4, s.skill_type);
        write_at::<i8>(row_ptr, 6, s.min_value);
        write_at::<i8>(row_ptr, 7, s.max_value);
    }
}

pub(super) unsafe fn write_amulet_slot(row_ptr: u32, s: &AmuletSlotEntry) {
    unsafe {
        write_at::<[u8; 4]>(row_ptr, 4, s.probs);
    }
}

pub(super) fn parse_armor_part_create_name(name: &str) -> Option<ArmorPart> {
    let tail = name.rsplit('\\').next()?.rsplit('/').next()?;
    let stem = tail.split('.').next()?;
    let idx = stem.strip_prefix("armorCreateA")?.parse::<usize>().ok()?;
    ArmorPart::from_table_index(idx)
}

pub(super) fn parse_weapon_kind_from_table_name(name: &str, prefix: &str) -> Option<u8> {
    let tail = name.rsplit('\\').next()?.rsplit('/').next()?;
    let stem = tail.split('.').next()?;
    let id = stem.strip_prefix(prefix)?.parse::<u8>().ok()?;
    if id != 5 && usize::from(id) < WeaponKind::COUNT {
        Some(id)
    } else {
        None
    }
}
