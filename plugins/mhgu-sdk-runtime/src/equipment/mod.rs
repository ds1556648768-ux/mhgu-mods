//! Hunter equipment, inventory, My Sets and native table extensions.
pub(crate) mod inventory;
pub(crate) mod layout;

#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub(crate) mod grid;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub(crate) mod fallback;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub(crate) mod sets;

#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub(crate) fn install_inventory(base: u32) {
    grid::install(base);
    fallback::install(base);
    sets::install(base);
}

#[cfg_attr(not(target_arch = "arm"), allow(dead_code))]
#[cfg(any(test, all(target_arch = "arm", target_endian = "little")))]
mod manifest;

#[cfg(any(test, all(target_arch = "arm", target_endian = "little")))]
pub(crate) mod effects;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub(crate) mod traits;

#[cfg(all(target_arch = "arm", target_endian = "little"))]
mod model;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub(crate) mod scanner;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub(crate) mod wide;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
mod tables;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub(crate) mod text;

#[cfg(all(target_arch = "arm", target_endian = "little"))]
mod runtime {
    use super::{
        manifest::{
            LocalizedText, ParsedAmuletTier, ParsedArmorSeries, ParsedNativeDerivation,
            ParsedNativeWeapon,
        },
        model::{
            self, ArmorModelOverride, WeaponModelOverride, check_path_valid,
            mark_extensions_active, register_armor_model_override, register_weapon_model_override,
        },
        scanner,
        tables::{
            AMULET_DATA_FNS, AMULET_SKILL_FNS, AMULET_SLOT_FNS, ARMOR_BUILD_FNS,
            ARMOR_CREATE_FNS, ARMOR_PROCESS_FNS, ARMOR_SERIES_FNS, ARMOR_SHOP_FNS, ARMOR_SHOP_SLOT,
            NATIVE_WEAPON_COUNT, PWL_FNS, WEAPON_CREATE_FNS, WEAPON_PROCESS_FNS, WEAPON_TABLES,
            extend_table, is_table_extended, parse_armor_part_create_name,
            parse_weapon_kind_from_table_name, patch_weapon_base_derivation, read_u32,
            weapon_table, write_amulet_skill, write_amulet_slot, write_amulet_tier,
            write_armor_build, write_armor_create, write_armor_process, write_armor_series,
            write_msg_index, write_pwl_entry, write_shop_entry, write_weapon_base,
            write_weapon_create, write_weapon_level, write_weapon_process,
        },
        text::{self, AmuletTextSet, ArmorTextSet, WeaponTextSet, c_slots_from_raw},
    };
    use alloc::vec::Vec;
    use core::{
        ffi::{CStr, c_char},
        sync::atomic::{AtomicBool, Ordering},
    };
    use mhgu_sdk::{
        amulet::{
            self, AMULET_SKILL_POOLS, AMULET_SLOT_POOLS, AmuletSkillEntry, AmuletSlotEntry,
            AmuletTierRegistration, NATIVE_AMULET_TIER_COUNT,
        },
        armor::{
            self, ArmorCreateRecipe, ArmorProcessRecipe, ArmorSeriesRegistration,
            NATIVE_ARMOR_BUILD_COUNT, NATIVE_ARMOR_MODEL_LIMIT, NATIVE_ARMOR_SERIES_COUNT,
        },
        service::on_game_thread,
        sync::Shared,
        weapon::{
            WeaponKind,
            native::{
                self, MAX_NATIVE_WEAPON_INDEX, NativeWeaponCreate,
                NativeWeaponDerivationRegistration, NativeWeaponProcess, NativeWeaponRegistration,
                is_valid_extended_index, native_model_limit,
            },
        },
    };

    struct StoredNativeWeapon {
        parsed: ParsedNativeWeapon,
        resolved_index: Option<u16>,
    }

    struct StoredArmorSeries {
        parsed: ParsedArmorSeries,
        resolved_index: Option<u32>,
        resolved_model_id: u16,
    }

    struct StoredAmuletTier {
        parsed: ParsedAmuletTier,
        resolved_index: Option<u32>,
    }

    struct Store {
        native_weapons: [Vec<StoredNativeWeapon>; NATIVE_WEAPON_COUNT],
        native_derivations: [Vec<ParsedNativeDerivation>; NATIVE_WEAPON_COUNT],
        armor_series: Vec<StoredArmorSeries>,
        armor_build_curves: Vec<[u8; 20]>,
        amulet_tiers: Vec<StoredAmuletTier>,
        amulet_skills: [Vec<AmuletSkillEntry>; AMULET_SKILL_POOLS as usize],
        amulet_slots: [Vec<AmuletSlotEntry>; AMULET_SLOT_POOLS as usize],
    }

    const EMPTY_WEAPONS: Vec<StoredNativeWeapon> = Vec::new();
    const EMPTY_DERIVS: Vec<ParsedNativeDerivation> = Vec::new();
    const EMPTY_SKILLS: Vec<AmuletSkillEntry> = Vec::new();
    const EMPTY_SLOTS: Vec<AmuletSlotEntry> = Vec::new();

    static STORE: Shared<Store> = Shared::new(Store {
        native_weapons: [EMPTY_WEAPONS; NATIVE_WEAPON_COUNT],
        native_derivations: [EMPTY_DERIVS; NATIVE_WEAPON_COUNT],
        armor_series: Vec::new(),
        armor_build_curves: Vec::new(),
        amulet_tiers: Vec::new(),
        amulet_skills: [EMPTY_SKILLS; AMULET_SKILL_POOLS as usize],
        amulet_slots: [EMPTY_SLOTS; AMULET_SLOT_POOLS as usize],
    });

    static NATIVE_HOOKS_INSTALLED: AtomicBool = AtomicBool::new(false);
    static SHARPNESS_HOOK_INSTALLED: AtomicBool = AtomicBool::new(false);
    // Only live rows emitted by the registered table extension may override GU.
    struct ExactSharpnessTable { object: u32, rows: u32, entries: Vec<(u32, [u16; 7])> }
    static EXACT_SHARPNESS: Shared<[Option<ExactSharpnessTable>; NATIVE_WEAPON_COUNT]> =
        Shared::new([const { None }; NATIVE_WEAPON_COUNT]);

    #[forge::hook(offset = 0xF4724)]
    unsafe fn exact_sharpness(row: u32, colour: u32) -> u32 {
        if colour < 7 {
            if let Some(value) = crate::equipment::wide::exact_sharpness(row, colour as usize) {
                return value;
            }
            let value = EXACT_SHARPNESS.with(|tables| tables.iter().flatten().find_map(|table| {
                if unsafe { read_u32(table.object + 108) } != table.rows { return None; }
                table.entries.iter().find(|(ptr, _)| *ptr == row)
                    .map(|(_, bounds)| u32::from(bounds[colour as usize]))
            }));
            if let Some(value) = value { return value; }
        }
        original!(row, colour)
    }
    static ARMOR_TABLE_LOADED: AtomicBool = AtomicBool::new(false);
    static NATIVE_WEAPON_BASE_COUNTS: Shared<[Option<usize>; NATIVE_WEAPON_COUNT]> =
        Shared::new([None; NATIVE_WEAPON_COUNT]);
    static NATIVE_WEAPON_BASE_OBJS: Shared<[u32; NATIVE_WEAPON_COUNT]> =
        Shared::new([0; NATIVE_WEAPON_COUNT]);

    pub(crate) fn set_native_weapon_special_skill(kind: u8, m_index: u16, value: u8) {
        let Some(desc) = WEAPON_TABLES.iter().find(|d| d.kind == kind) else {
            return;
        };
        let Some(native_limit) = NATIVE_WEAPON_BASE_COUNTS.with(|c| c[desc.s_equip_slot]) else {
            return;
        };
        if usize::from(m_index) < native_limit {
            return;
        }
        STORE.with(|s| {
            if let Some(item) = s.native_weapons[desc.s_equip_slot]
                .iter_mut()
                .find(|item| item.resolved_index == Some(m_index))
            {
                item.parsed.base.special_skill = value;
            }
        });
        let base_obj = NATIVE_WEAPON_BASE_OBJS.with(|objs| objs[desc.s_equip_slot]);
        if base_obj == 0 {
            return;
        }
        unsafe {
            let count = read_u32(base_obj + 100) as usize;
            let rows_ptr = read_u32(base_obj + 108);
            if rows_ptr == 0 || usize::from(m_index) >= count {
                return;
            }
            let row = rows_ptr + (usize::from(m_index) * desc.base_fns.stride) as u32;
            let off = match desc.base_variant {
                super::tables::BaseVariant::Standard | super::tables::BaseVariant::ExtraByte => 27,
                super::tables::BaseVariant::Bowgun => 25,
            };
            *((row + off) as *mut u8) = value;
        }
    }

    pub(crate) fn is_registered_native_weapon(kind: u8, m_index: u16) -> Option<u16> {
        let desc = WEAPON_TABLES.iter().find(|d| d.kind == kind)?;
        let base = NATIVE_WEAPON_BASE_COUNTS.with(|c| c[desc.s_equip_slot])?;
        if usize::from(m_index) < base {
            return None;
        }
        STORE.with(|s| {
            s.native_weapons[desc.s_equip_slot]
                .iter()
                .find(|item| item.resolved_index == Some(m_index))
                .map(|item| item.parsed.base.model_id)
        })
    }

    pub(crate) fn native_weapon_table_loaded(kind: u8) -> bool {
        let Some(desc) = WEAPON_TABLES.iter().find(|d| d.kind == kind) else {
            return false;
        };
        NATIVE_WEAPON_BASE_COUNTS.with(|c| c[desc.s_equip_slot].is_some())
    }

    pub(crate) fn has_pending_native_weapon(kind: u8, m_index: u16) -> bool {
        if m_index == 0 {
            return false;
        }
        let Some(desc) = WEAPON_TABLES.iter().find(|d| d.kind == kind) else {
            return false;
        };
        STORE.with(|s| {
            s.native_weapons[desc.s_equip_slot].iter().any(|item| {
                item.resolved_index == Some(m_index)
                    || (item.resolved_index.is_none() && item.parsed.base.index == m_index)
            })
        })
    }

    pub(crate) fn is_registered_armor_series(series: u32) -> Option<u16> {
        if series < NATIVE_ARMOR_SERIES_COUNT {
            return None;
        }
        STORE.with(|s| {
            s.armor_series
                .iter()
                .find(|item| item.resolved_index == Some(series))
                .map(|item| item.resolved_model_id)
        })
    }

    pub(crate) fn armor_table_loaded() -> bool {
        ARMOR_TABLE_LOADED.load(Ordering::Acquire)
    }

    pub(crate) fn has_pending_armor_series(series: u32) -> bool {
        if series < NATIVE_ARMOR_SERIES_COUNT {
            return false;
        }
        STORE.with(|s| {
            s.armor_series.iter().any(|item| {
                item.resolved_index == Some(series)
                    || (item.resolved_index.is_none() && item.parsed.index == series)
            })
        })
    }

    pub(super) fn has_amulet_tier(index: u32) -> bool {
        STORE.with(|s| s.amulet_tiers.iter().any(|item| item.parsed.index == index))
    }

    fn ensure_native_hooks_installed() {
        if !NATIVE_HOOKS_INSTALLED.swap(true, Ordering::AcqRel) {
            let base = forge::mem::text_addr();
            forge::install_hook!(base, load_weapons);
            forge::install_hook!(base, load_armor_series);
            forge::install_hook!(base, load_armor_build);
            forge::install_hook!(base, load_weapon_create);
            forge::install_hook!(base, load_weapon_process);
            forge::install_hook!(base, load_armor_create);
            forge::install_hook!(base, load_armor_process);
            forge::install_hook!(base, load_shop_lists);
            text::install(base);
            model::install();
        }
    }

    fn weapon_text_from_parsed(w: &ParsedNativeWeapon) -> WeaponTextSet {
        WeaponTextSet {
            base_name: w.base_name.clone(),
            base_desc: w.base_desc.clone(),
            final_name: w.final_name.clone(),
            final_desc: w.final_desc.clone(),
            limit_name: w.limit_name.clone(),
            limit_desc: w.limit_desc.clone(),
        }
    }

    pub(super) fn register_native_weapon_parsed(
        parsed: ParsedNativeWeapon,
    ) -> Result<u16, i32> {
        let kind = parsed.base.kind;
        if parsed.base.index > MAX_NATIVE_WEAPON_INDEX {
            if !native::is_supported_native_kind(kind) || !(1..=11).contains(&parsed.base.rarity)
                || parsed.validate_wide().is_err() {
                return Err(2);
            }
            let exact = parsed.sharpness.iter().any(Option::is_some);
            let id = crate::equipment::wide::register(parsed)?;
            if exact && !SHARPNESS_HOOK_INSTALLED.swap(true, Ordering::AcqRel) {
                forge::install_hook!(forge::mem::text_addr(), exact_sharpness);
            }
            return Ok(id);
        }
        if !is_valid_extended_index(kind, parsed.base.index) || parsed.levels.is_empty() {
            return Err(2);
        }
        let desc = weapon_table(kind).ok_or(2)?;
        if parsed.base.rarity == 0 || parsed.base.rarity > 11 {
            return Err(2);
        }

        let idx = parsed.base.index;
        let has_exact_sharpness = parsed.sharpness.iter().any(Option::is_some);
        let auto_model_id = parsed.auto_model_id;
        let model_override = if parsed.archive.is_some()
            || parsed.primary_model.is_some()
            || parsed.secondary_model.is_some()
        {
            Some((
                parsed.base.model_id,
                WeaponModelOverride {
                    archive: parsed.archive.clone(),
                    primary_model: parsed.primary_model.clone(),
                    secondary_model: parsed.secondary_model.clone(),
                },
            ))
        } else {
            None
        };
        if !auto_model_id
            && parsed.base.model_id < native_model_limit(kind)
            && (model_override.is_some() || parsed.pwl.is_some())
        {
            return Err(2);
        }

        STORE.with(|s| {
            let vec = &mut s.native_weapons[desc.s_equip_slot];
            if vec
                .iter()
                .any(|e| e.parsed.base.index == idx || e.resolved_index == Some(idx))
            {
                return Err(1);
            }
            vec.push(StoredNativeWeapon {
                parsed,
                resolved_index: Some(idx),
            });
            Ok(())
        })?;

        if let Some((model_id, ov)) = model_override
            && !auto_model_id
        {
            register_weapon_model_override(desc.kind, model_id, ov);
        } else {
            mark_extensions_active();
        }
        ensure_native_hooks_installed();
        if has_exact_sharpness && !SHARPNESS_HOOK_INSTALLED.swap(true, Ordering::AcqRel) {
            forge::install_hook!(forge::mem::text_addr(), exact_sharpness);
        }
        Ok(idx)
    }

    pub(super) fn register_native_derivation_parsed(
        parsed: ParsedNativeDerivation,
    ) -> Result<(), i32> {
        if parsed.from > MAX_NATIVE_WEAPON_INDEX || parsed.target > MAX_NATIVE_WEAPON_INDEX {
            let from = crate::weapon::inventory::definition(parsed.from).ok_or(2)?;
            if from.native.is_none_or(|n| n.kind != parsed.kind.gu_id()) || parsed.level == 0 {
                return Err(2);
            }
            let p = parsed.process.filter(|p| p.lv == 1).ok_or(2)?;
            let recipe = super::manifest::process_recipe(&p).map_err(|_| 2)?;
            return match crate::weapon::trade::register_derivation_parsed(
                parsed.from, u16::from(parsed.level - 1), parsed.target, 0, recipe, Vec::new(),
            ) {
                0 => Ok(()),
                2 => Err(1),
                _ => Err(2),
            };
        }
        if !is_valid_extended_index(parsed.kind, parsed.from) {
            return Err(2);
        }
        let desc = weapon_table(parsed.kind).ok_or(2)?;
        if parsed.target == 0
            || parsed.target > MAX_NATIVE_WEAPON_INDEX
            || parsed.from == parsed.target
            || parsed.level == 0
            || (parsed.process.is_some() && !is_valid_extended_index(parsed.kind, parsed.target))
        {
            return Err(2);
        }
        STORE.with(|s| {
            let list = &mut s.native_derivations[desc.s_equip_slot];
            if let Some(existing) = list
                .iter()
                .find(|d| d.from == parsed.from && d.target == parsed.target)
            {
                if existing.level == parsed.level && existing.process == parsed.process {
                    return Ok(());
                }
                return Err(1);
            }
            list.push(parsed);
            Ok(())
        })?;
        ensure_native_hooks_installed();
        Ok(())
    }

    pub(super) fn register_armor_parsed(parsed: ParsedArmorSeries) -> Result<u32, i32> {
        if parsed.index < NATIVE_ARMOR_SERIES_COUNT || parsed.index > u32::from(u16::MAX) {
            return Err(2);
        }
        let idx = parsed.index;
        if !parsed.auto_model_id
            && parsed.model_id < NATIVE_ARMOR_MODEL_LIMIT
            && !parsed.model_overrides.is_empty()
        {
            return Err(2);
        }

        STORE.with(|s| {
            if let Some(existing) = s
                .armor_series
                .iter_mut()
                .find(|e| e.parsed.index == idx || e.resolved_index == Some(idx))
            {
                if armor_table_loaded() {
                    return Err(1);
                }
                if let Err(err) = existing.parsed.merge_into(parsed) {
                    forge::log::prelude::warn!("{err}");
                    return Err(1);
                }
                existing.resolved_model_id = existing.parsed.model_id;
                return Ok(());
            }
            let initial_model_id = parsed.model_id;
            s.armor_series.push(StoredArmorSeries {
                parsed,
                resolved_index: Some(idx),
                resolved_model_id: initial_model_id,
            });
            Ok(())
        })?;

        mark_extensions_active();
        ensure_native_hooks_installed();
        Ok(idx)
    }

    pub(super) fn register_amulet_tier_parsed(parsed: ParsedAmuletTier) -> Result<u32, i32> {
        if parsed.index < NATIVE_AMULET_TIER_COUNT || parsed.index > 255 {
            return Err(2);
        }
        let idx = parsed.index;
        STORE.with(|s| {
            if s.amulet_tiers
                .iter()
                .any(|e| e.parsed.index == idx || e.resolved_index == Some(idx))
            {
                return Err(1);
            }
            s.amulet_tiers.push(StoredAmuletTier {
                parsed,
                resolved_index: Some(idx),
            });
            Ok(())
        })?;
        ensure_native_hooks_installed();
        Ok(idx)
    }

    pub(super) fn register_amulet_skill_parsed(entry: AmuletSkillEntry) -> Result<(), i32> {
        if entry.pool >= AMULET_SKILL_POOLS {
            return Err(2);
        }
        STORE.with(|s| {
            s.amulet_skills[usize::from(entry.pool)].push(entry);
        });
        ensure_native_hooks_installed();
        Ok(())
    }

    pub(super) fn register_amulet_slot_parsed(entry: AmuletSlotEntry) -> Result<(), i32> {
        if entry.pool >= AMULET_SLOT_POOLS {
            return Err(2);
        }
        let sum: u16 = entry.probs.iter().map(|&p| u16::from(p)).sum();
        if sum > 100 {
            return Err(2);
        }
        STORE.with(|s| {
            s.amulet_slots[usize::from(entry.pool)].push(entry);
        });
        ensure_native_hooks_installed();
        Ok(())
    }

    // ---- Native GU Table Extension Hooks ----

    #[forge::hook(offset = 0x13CC80)]
    unsafe fn load_weapons(s_equip: u32) -> u32 {
        let ret = original!(s_equip);
        if s_equip == 0 {
            return ret;
        }
        for desc in WEAPON_TABLES {
            let base_obj = unsafe { read_u32(s_equip + 4 * (20 + desc.s_equip_slot as u32)) };
            let level_obj = unsafe { read_u32(s_equip + 4 * (34 + desc.s_equip_slot as u32)) };
            let msg_obj = unsafe { read_u32(s_equip + 4 * (48 + desc.s_equip_slot as u32)) };
            if base_obj == 0 || level_obj == 0 || msg_obj == 0 {
                continue;
            }
            let old_base_count = unsafe { read_u32(base_obj + 100) } as usize;
            EXACT_SHARPNESS.with(|tables| {
                let slot = &mut tables[desc.s_equip_slot];
                if slot.as_ref().is_some_and(|t| t.object != level_obj
                    || unsafe { read_u32(level_obj + 108) } != t.rows) {
                    *slot = None;
                }
            });
            let native_limit = NATIVE_WEAPON_BASE_COUNTS
                .with(|counts| *counts[desc.s_equip_slot].get_or_insert(old_base_count));
            NATIVE_WEAPON_BASE_OBJS.with(|objs| objs[desc.s_equip_slot] = base_obj);
            let (has_weapons, has_derivs) = STORE.with(|s| {
                (
                    !s.native_weapons[desc.s_equip_slot].is_empty(),
                    !s.native_derivations[desc.s_equip_slot].is_empty()
                        || s.native_weapons[desc.s_equip_slot]
                            .iter()
                            .any(|w| !w.parsed.reverse_derivations.is_empty()),
                )
            });
            if !has_weapons && !has_derivs {
                continue;
            }

            if has_weapons && !unsafe { is_table_extended(base_obj) } {
                let mut valid_plan = Vec::new();
                let mut max_target = old_base_count;
                let kind_lim = WeaponKind::from_gu(desc.kind)
                    .map(native_model_limit)
                    .unwrap_or(0);
                let mut next_auto_mid = usize::from(kind_lim);
                let pwl_obj = unsafe { read_u32(s_equip + 4 * (97 + u32::from(desc.kind))) };
                if pwl_obj != 0 {
                    next_auto_mid = next_auto_mid.max(unsafe { read_u32(pwl_obj + 100) } as usize);
                }
                let mut pending_models = Vec::new();

                STORE.with(|s| {
                    let list = &mut s.native_weapons[desc.s_equip_slot];
                    for item in list.iter() {
                        if !item.parsed.auto_model_id
                            && usize::from(item.parsed.base.model_id) >= usize::from(kind_lim)
                        {
                            next_auto_mid =
                                next_auto_mid.max(usize::from(item.parsed.base.model_id) + 1);
                        }
                    }
                    for (vec_pos, item) in list.iter_mut().enumerate() {
                        item.resolved_index = None;
                        let target = usize::from(item.parsed.base.index);
                        if target < old_base_count {
                            forge::log::prelude::warn!(
                                "Skipping w{:02} native weapon with colliding index {target} (< native {old_base_count})",
                                desc.kind
                            );
                            continue;
                        }
                        if target > usize::from(MAX_NATIVE_WEAPON_INDEX) {
                            forge::log::prelude::warn!(
                                "Skipping w{:02} native weapon index {target} (> 255)",
                                desc.kind
                            );
                            continue;
                        }
                        if item.parsed.auto_model_id {
                            if next_auto_mid > usize::from(u16::MAX) {
                                forge::log::prelude::warn!(
                                    "Skipping w{:02} auto model_id {next_auto_mid} (> 65535)",
                                    desc.kind
                                );
                                continue;
                            }
                            let mid = next_auto_mid as u16;
                            next_auto_mid += 1;
                            item.parsed.base.model_id = mid;
                            item.parsed.auto_model_id = false;
                            if item.parsed.archive.is_some()
                                || item.parsed.primary_model.is_some()
                                || item.parsed.secondary_model.is_some()
                            {
                                pending_models.push((
                                    mid,
                                    WeaponModelOverride {
                                        archive: item.parsed.archive.clone(),
                                        primary_model: item.parsed.primary_model.clone(),
                                        secondary_model: item.parsed.secondary_model.clone(),
                                    },
                                ));
                            }
                        }
                        item.resolved_index = Some(target as u16);
                        max_target = max_target.max(target + 1);
                        valid_plan.push((vec_pos, target as u16));
                    }
                });
                for (mid, ov) in pending_models {
                    register_weapon_model_override(desc.kind, mid, ov);
                }

                if !valid_plan.is_empty() {
                    // Collect base rows, level rows, and publish resolved text keys.
                    let total_levels: usize = STORE.with(|s| {
                        let list = &s.native_weapons[desc.s_equip_slot];
                        valid_plan
                            .iter()
                            .map(|&(pos, _)| list[pos].parsed.levels.len())
                            .sum()
                    });

                    unsafe {
                        extend_table(base_obj, desc.base_fns, max_target, |new_ptr, old_c, new_c| {
                            for row_idx in old_c..new_c {
                                let row = new_ptr + (row_idx * desc.base_fns.stride) as u32;
                                *((row + 4) as *mut u32) = row_idx as u32;
                            }
                            STORE.with(|s| {
                                let list = &s.native_weapons[desc.s_equip_slot];
                                for &(pos, idx) in &valid_plan {
                                    let row = new_ptr + (usize::from(idx) * desc.base_fns.stride) as u32;
                                    write_weapon_base(row, desc.base_variant, idx, &list[pos].parsed.base);
                                }
                            });
                        });

                        extend_table(msg_obj, desc.msg_fns, max_target, |new_ptr, old_c, new_c| {
                            for row_idx in old_c..new_c {
                                let row = new_ptr + (row_idx * desc.msg_fns.stride) as u32;
                                write_msg_index(row, row_idx as u32);
                            }
                        });

                        let old_lvl_count = read_u32(level_obj + 100) as usize;
                        extend_table(
                            level_obj,
                            desc.level_fns,
                            old_lvl_count + total_levels,
                            |new_ptr, old_c, _| {
                                let mut exact = Vec::new();
                                STORE.with(|s| {
                                    let list = &s.native_weapons[desc.s_equip_slot];
                                    let mut cur = old_c;
                                    for &(pos, w_idx) in &valid_plan {
                                        for (level_pos, lvl) in list[pos].parsed.levels.iter().enumerate() {
                                            let row = new_ptr + (cur * desc.level_fns.stride) as u32;
                                            write_weapon_level(
                                                row,
                                                desc.level_variant,
                                                cur as u32,
                                                w_idx as u8,
                                                lvl,
                                            );
                                            if let Some(Some(bounds)) = list[pos].parsed.sharpness.get(level_pos) {
                                                exact.push((row, *bounds));
                                            }
                                            cur += 1;
                                        }
                                    }
                                });
                                EXACT_SHARPNESS.with(|tables| tables[desc.s_equip_slot] =
                                    Some(ExactSharpnessTable { object: level_obj, rows: new_ptr, entries: exact }));
                            },
                        );
                    }

                    let (pending_effects, pending_traits) = STORE.with(|s| {
                        let list = &s.native_weapons[desc.s_equip_slot];
                        let mut queued_fx = Vec::new();
                        let mut queued_traits = Vec::new();
                        let wk = WeaponKind::from_gu(desc.kind);
                        for &(pos, w_idx) in &valid_plan {
                            text::set_weapon_text(
                                desc.kind,
                                u32::from(w_idx),
                                weapon_text_from_parsed(&list[pos].parsed),
                            );
                            if let Some(kind) = wk
                                && usize::from(w_idx) >= native_limit
                            {
                                let target = mhgu_sdk::equipment_effect::EquipmentTarget::native_weapon(
                                    kind,
                                    w_idx,
                                    list[pos].parsed.base.model_id,
                                );
                                for binding in &list[pos].parsed.effects {
                                    queued_fx.push((target, binding.clone()));
                                }
                                for binding in &list[pos].parsed.traits {
                                    queued_traits.push((target, binding.clone()));
                                }
                            }
                        }
                        (queued_fx, queued_traits)
                    });
                    for (target, binding) in pending_effects {
                        crate::equipment::effects::queue_binding(target, binding);
                    }
                    for (target, binding) in pending_traits {
                        crate::equipment::traits::queue_binding(target, binding);
                    }
                }
            }

            if has_derivs {
                let base_ptr = unsafe { read_u32(base_obj + 108) };
                let base_count = unsafe { read_u32(base_obj + 100) } as usize;
                if base_ptr != 0 {
                    let apply_derivation = |from: u16, level: u8, target: u16| {
                        if usize::from(from) < native_limit {
                            forge::log::prelude::warn!(
                                "Skipping w{:02} derivation {} -> {}: cannot patch built-in GU weapon (< {native_limit})",
                                desc.kind,
                                from,
                                target
                            );
                            return;
                        }
                        if usize::from(from) >= base_count || usize::from(target) >= base_count {
                            forge::log::prelude::warn!(
                                "Skipping w{:02} derivation {} -> {} (out of bounds {base_count})",
                                desc.kind,
                                from,
                                target
                            );
                            return;
                        }
                        let row_ptr = base_ptr + (usize::from(from) * desc.base_fns.stride) as u32;
                        if !unsafe {
                            patch_weapon_base_derivation(
                                row_ptr,
                                desc.base_variant,
                                level,
                                target as u8,
                            )
                        } {
                            forge::log::prelude::warn!(
                                "Skipping w{:02} derivation {} -> {} (no empty slot)",
                                desc.kind,
                                from,
                                target
                            );
                        }
                    };
                    STORE.with(|s| {
                        for w in &s.native_weapons[desc.s_equip_slot] {
                            let Some(target) = w.resolved_index else {
                                continue;
                            };
                            if usize::from(target) < native_limit {
                                continue;
                            }
                            for &(from, level, _) in &w.parsed.reverse_derivations {
                                apply_derivation(from, level, target);
                            }
                        }
                        for d in &s.native_derivations[desc.s_equip_slot] {
                            apply_derivation(d.from, d.level, d.target);
                        }
                    });
                }
            }
        }
        crate::equipment::effects::flush_pending();
        crate::equipment::traits::flush_pending();
        ret
    }

    fn assign_armor_build_curves(s: &mut Store) {
        for item in s.armor_series.iter_mut() {
            if !item.parsed.has_levels {
                continue;
            }
            let Some(curve) = item.parsed.defense_curve else {
                continue;
            };
            if let Some(existing_pos) = s.armor_build_curves.iter().position(|c| *c == curve) {
                item.parsed.def_lv_up_tbl_index = (NATIVE_ARMOR_BUILD_COUNT + existing_pos) as u8;
                continue;
            }
            let next_idx = NATIVE_ARMOR_BUILD_COUNT + s.armor_build_curves.len();
            if next_idx > usize::from(u8::MAX) {
                forge::log::prelude::warn!(
                    "Armor build curve table full (max 256); skipping curve for armor id {}",
                    item.parsed.index
                );
                continue;
            }
            s.armor_build_curves.push(curve);
            item.parsed.def_lv_up_tbl_index = next_idx as u8;
        }
    }

    unsafe fn extend_armor_series_table(armor_obj: u32) {
        if armor_obj == 0 || unsafe { is_table_extended(armor_obj) } {
            return;
        }
        let has_entries = STORE.with(|s| !s.armor_series.is_empty());
        if !has_entries {
            return;
        }
        let old_count = unsafe { read_u32(armor_obj + 100) } as usize;
        let mut next_auto_model = usize::from(NATIVE_ARMOR_MODEL_LIMIT);
        let mut max_target = old_count;
        let mut valid_plan = Vec::new();

        STORE.with(|s| {
            assign_armor_build_curves(s);
            for item in s.armor_series.iter() {
                if !item.parsed.auto_model_id
                    && item.parsed.model_id >= NATIVE_ARMOR_MODEL_LIMIT
                {
                    next_auto_model = next_auto_model.max(usize::from(item.parsed.model_id) + 1);
                }
            }
            for (pos, item) in s.armor_series.iter_mut().enumerate() {
                item.resolved_index = None;
                if !item.parsed.has_levels {
                    forge::log::prelude::warn!(
                        "Skipping armor series {} without levels",
                        item.parsed.index
                    );
                    continue;
                }
                let target = item.parsed.index as usize;
                if target < old_count {
                    forge::log::prelude::warn!(
                        "Skipping armor series with colliding index {target} (< native {old_count})"
                    );
                    continue;
                }
                let resolved_model_id = if item.parsed.auto_model_id {
                    if next_auto_model > usize::from(u16::MAX) {
                        forge::log::prelude::warn!(
                            "Skipping armor series {target} with auto model_id {next_auto_model} (> 65535)"
                        );
                        continue;
                    }
                    let mid = next_auto_model as u16;
                    next_auto_model += 1;
                    mid
                } else {
                    item.parsed.model_id
                };
                item.resolved_model_id = resolved_model_id;
                item.resolved_index = Some(target as u32);
                max_target = max_target.max(target + 1);
                valid_plan.push((pos, target as u32));
            }
        });

        if valid_plan.is_empty() {
            return;
        }

        unsafe {
            extend_table(armor_obj, ARMOR_SERIES_FNS, max_target, |new_ptr, old_c, new_c| {
                for row_idx in old_c..new_c {
                    let row = new_ptr + (row_idx * ARMOR_SERIES_FNS.stride) as u32;
                    *((row + 4) as *mut u32) = row_idx as u32;
                }
                STORE.with(|s| {
                    for &(pos, series_idx) in &valid_plan {
                        let stored = &s.armor_series[pos];
                        let reg = armor_reg_from_parsed(&stored.parsed, stored.resolved_model_id);
                        let row = new_ptr + (series_idx as usize * ARMOR_SERIES_FNS.stride) as u32;
                        write_armor_series(row, series_idx, &reg);
                    }
                });
            });
        }

        let (pending_effects, pending_traits, pending_models) = STORE.with(|s| {
            let mut queued_fx = Vec::new();
            let mut queued_traits = Vec::new();
            let mut queued_models = Vec::new();
            for &(pos, series_idx) in &valid_plan {
                let stored = &s.armor_series[pos];
                let parsed = &stored.parsed;
                let model_id = stored.resolved_model_id;
                text::set_armor_text(
                    series_idx,
                    ArmorTextSet {
                        names: parsed.names.clone(),
                        descriptions: parsed.descriptions.clone(),
                    },
                );
                if model_id >= NATIVE_ARMOR_MODEL_LIMIT {
                    for ov in &parsed.model_overrides {
                        queued_models.push((
                            ov.gender,
                            ov.part,
                            model_id,
                            ArmorModelOverride {
                                archive: ov.archive.clone(),
                                model: ov.model.clone(),
                                chain: ov.chain.clone(),
                            },
                        ));
                    }
                }
                if series_idx >= old_count as u32 && series_idx >= NATIVE_ARMOR_SERIES_COUNT {
                    for (part_opt, binding) in &parsed.effects {
                        let target = mhgu_sdk::equipment_effect::EquipmentTarget::armor_part(
                            series_idx as u16,
                            *part_opt,
                            model_id,
                        );
                        queued_fx.push((target, binding.clone()));
                    }
                    for (part_opt, binding) in &parsed.traits {
                        let target = mhgu_sdk::equipment_effect::EquipmentTarget::armor_part(
                            series_idx as u16,
                            *part_opt,
                            model_id,
                        );
                        queued_traits.push((target, binding.clone()));
                    }
                }
            }
            (queued_fx, queued_traits, queued_models)
        });
        ARMOR_TABLE_LOADED.store(true, Ordering::Release);
        for (gender, part, model_id, ov) in pending_models {
            register_armor_model_override(gender, part, model_id, ov);
        }
        for (target, binding) in pending_effects {
            crate::equipment::effects::queue_binding(target, binding);
        }
        for (target, binding) in pending_traits {
            crate::equipment::traits::queue_binding(target, binding);
        }
        crate::equipment::effects::flush_pending();
        crate::equipment::traits::flush_pending();
    }

    unsafe fn extend_armor_build_table(build_obj: u32) {
        if build_obj == 0 || unsafe { is_table_extended(build_obj) } {
            return;
        }
        let curves = STORE.with(|s| {
            assign_armor_build_curves(s);
            s.armor_build_curves.clone()
        });
        if curves.is_empty() {
            return;
        }
        let old_count = unsafe { read_u32(build_obj + 100) } as usize;
        let target_count = NATIVE_ARMOR_BUILD_COUNT + curves.len();
        if target_count <= old_count {
            return;
        }
        unsafe {
            extend_table(build_obj, ARMOR_BUILD_FNS, target_count, |new_ptr, old_c, new_c| {
                for (i, add_def) in curves.iter().enumerate() {
                    let dst_idx = NATIVE_ARMOR_BUILD_COUNT + i;
                    if dst_idx >= old_c && dst_idx < new_c {
                        let row = new_ptr + (dst_idx * ARMOR_BUILD_FNS.stride) as u32;
                        write_armor_build(row, add_def);
                    }
                }
            });
        }
    }

    fn armor_reg_from_parsed(p: &ParsedArmorSeries, model_id: u16) -> ArmorSeriesRegistration {
        let parts = core::array::from_fn(|i| mhgu_sdk::armor::ArmorPartSpec {
            enabled: p.enabled[i],
            slots: p.slots[i],
            skill_types: p.skill_types[i],
            skill_points: p.skill_points[i],
        });
        ArmorSeriesRegistration {
            index: p.index,
            sort_id: p.sort_id,
            model_id,
            male_wearable: p.male_wearable,
            female_wearable: p.female_wearable,
            blade_wearable: p.blade_wearable,
            gunner_wearable: p.gunner_wearable,
            price: p.price,
            unique_resist: p.unique_resist,
            unique_resist_id: p.unique_resist_id,
            resist: p.resist,
            parts,
            rarity: p.rarity,
            max_lv: p.max_lv,
            max_lv_for_limit: p.max_lv_for_limit,
            defense: p.defense,
            def_lv_up_tbl_index: p.def_lv_up_tbl_index,
            symbol_col: p.symbol_col,
            male_color: p.male_color,
            female_color: p.female_color,
            male_se: p.male_se,
            female_se: p.female_se,
            gimmick_disp_type: p.gimmick_disp_type,
            ..ArmorSeriesRegistration::default()
        }
    }

    #[forge::hook(offset = 0x129958)]
    unsafe fn load_armor_series(this: u32, stream: u32) -> u32 {
        let ok = original!(this, stream);
        if ok != 0 {
            unsafe { extend_armor_series_table(this) };
        }
        ok
    }

    #[forge::hook(offset = 0x12875C)]
    unsafe fn load_armor_build(this: u32, stream: u32) -> u32 {
        let ok = original!(this, stream);
        if ok != 0 {
            unsafe { extend_armor_build_table(this) };
        }
        ok
    }

    #[forge::hook(offset = 0x13C630)]
    unsafe fn s_equip_data_init(s_equip: u32) -> u32 {
        scanner::scan_romfs();
        if STORE.with(|s| {
            s.native_weapons.iter().any(|v| !v.is_empty())
                || s.native_derivations.iter().any(|v| !v.is_empty())
                || !s.armor_series.is_empty()
                || !s.amulet_tiers.is_empty()
                || s.amulet_skills.iter().any(|v| !v.is_empty())
                || s.amulet_slots.iter().any(|v| !v.is_empty())
        }) {
            ensure_native_hooks_installed();
        }
        let ret = original!(s_equip);
        if s_equip == 0 || (!NATIVE_HOOKS_INSTALLED.load(Ordering::Acquire) && !crate::equipment::wide::enabled()) {
            return ret;
        }

        // Extend rPlayerWeaponList (`a1[97 + kind]`) if any weapon needs extended/custom PWL rows.
        for desc in WEAPON_TABLES {
            let pwl_obj = unsafe { read_u32(s_equip + 4 * (97 + u32::from(desc.kind))) };
            if pwl_obj == 0 {
                continue;
            }
            let (mut entries, mut max_model) = STORE.with(|s| {
                let mut rows = Vec::new();
                let mut max_m = 0usize;
                for w in s.native_weapons[desc.s_equip_slot]
                    .iter()
                    .filter(|w| w.resolved_index.is_some())
                {
                    let mid = usize::from(w.parsed.base.model_id);
                    if w.parsed.pwl.is_some() || mid > 0 {
                        max_m = max_m.max(mid + 1);
                    }
                    if let Some(pwl) = w.parsed.pwl {
                        rows.push((mid, pwl));
                    }
                }
                (rows, max_m)
            });
            let old_count = unsafe { read_u32(pwl_obj + 100) } as usize;
            crate::equipment::wide::append_models(desc.kind, old_count, &mut max_model, &mut entries);
            if entries.is_empty() && max_model <= old_count {
                continue;
            }
            let native_mid_limit = usize::from(native_model_limit(
                WeaponKind::from_gu(desc.kind).unwrap(),
            ));
            unsafe {
                let target_count = old_count.max(max_model);
                extend_table(pwl_obj, PWL_FNS, target_count, |_, _, _| {});
                let ptr = read_u32(pwl_obj + 108);
                let total = read_u32(pwl_obj + 100) as usize;
                if ptr != 0 {
                    for (mid, pwl) in entries {
                        if mid >= old_count && mid >= native_mid_limit && mid < total {
                            write_pwl_entry(ptr + (mid * PWL_FNS.stride) as u32, &pwl);
                        } else {
                            forge::log::prelude::warn!(
                                "Skipping w{:02} PWL override for built-in model_id {mid}",
                                desc.kind
                            );
                        }
                    }
                }
            }
        }

        // Extend rAmuletData (`a1[62]`).
        let amulet_obj = unsafe { read_u32(s_equip + 4 * 62) };
        if amulet_obj != 0
            && !unsafe { is_table_extended(amulet_obj) }
            && STORE.with(|s| !s.amulet_tiers.is_empty())
        {
            let old_c = unsafe { read_u32(amulet_obj + 100) } as usize;
            let mut max_target = old_c;
            let mut valid = Vec::new();
            STORE.with(|s| {
                for (pos, item) in s.amulet_tiers.iter_mut().enumerate() {
                    item.resolved_index = None;
                    let target = item.parsed.index as usize;
                    if target < old_c {
                        forge::log::prelude::warn!(
                            "Skipping amulet tier with colliding index {target} (< native {old_c})"
                        );
                        continue;
                    }
                    if target > 255 {
                        forge::log::prelude::warn!("Skipping amulet tier index {target} (> 255)");
                        continue;
                    }
                    item.resolved_index = Some(target as u32);
                    max_target = max_target.max(target + 1);
                    valid.push((pos, target as u32));
                }
            });
            if !valid.is_empty() {
                unsafe {
                    extend_table(amulet_obj, AMULET_DATA_FNS, max_target, |new_ptr, old_cnt, new_cnt| {
                        for row_idx in old_cnt..new_cnt {
                            let row = new_ptr + (row_idx * AMULET_DATA_FNS.stride) as u32;
                            *((row + 4) as *mut u32) = row_idx as u32;
                        }
                        STORE.with(|s| {
                            for &(pos, idx) in &valid {
                                let t = &s.amulet_tiers[pos].parsed;
                                let reg = AmuletTierRegistration {
                                    index: idx,
                                    price: t.price,
                                    rarity: t.rarity,
                                    ..AmuletTierRegistration::default()
                                };
                                write_amulet_tier(
                                    new_ptr + (idx as usize * AMULET_DATA_FNS.stride) as u32,
                                    idx,
                                    &reg,
                                );
                            }
                        });
                    });
                }
                STORE.with(|s| {
                    for &(pos, idx) in &valid {
                        let t = &s.amulet_tiers[pos].parsed;
                        text::set_amulet_text(
                            idx,
                            AmuletTextSet {
                                name: t.name.clone(),
                                description: t.description.clone(),
                            },
                        );
                    }
                });
            }
        }

        // Extend rAmuletSkillData00..07 (`a1[118..=125]`).
        for pool in 0..usize::from(AMULET_SKILL_POOLS) {
            let obj = unsafe { read_u32(s_equip + 4 * (118 + pool as u32)) };
            if obj == 0 {
                continue;
            }
            let extra = STORE.with(|s| s.amulet_skills[pool].clone());
            if extra.is_empty() {
                continue;
            }
            let old_c = unsafe { read_u32(obj + 100) } as usize;
            unsafe {
                extend_table(obj, AMULET_SKILL_FNS, old_c + extra.len(), |new_ptr, old_cnt, _| {
                    for (i, skill) in extra.iter().enumerate() {
                        write_amulet_skill(
                            new_ptr + ((old_cnt + i) * AMULET_SKILL_FNS.stride) as u32,
                            skill,
                        );
                    }
                });
            }
        }

        // Extend rAmuletSlotData00..03 (`a1[126..=129]`).
        for pool in 0..usize::from(AMULET_SLOT_POOLS) {
            let obj = unsafe { read_u32(s_equip + 4 * (126 + pool as u32)) };
            if obj == 0 {
                continue;
            }
            let extra = STORE.with(|s| s.amulet_slots[pool].clone());
            if extra.is_empty() {
                continue;
            }
            let old_c = unsafe { read_u32(obj + 100) } as usize;
            unsafe {
                extend_table(obj, AMULET_SLOT_FNS, old_c + extra.len(), |new_ptr, old_cnt, _| {
                    for (i, slot) in extra.iter().enumerate() {
                        write_amulet_slot(
                            new_ptr + ((old_cnt + i) * AMULET_SLOT_FNS.stride) as u32,
                            slot,
                        );
                    }
                });
            }
        }

        let build_obj = unsafe { read_u32(s_equip + 4 * 19) };
        if build_obj != 0 {
            unsafe { extend_armor_build_table(build_obj) };
        }

        ret
    }

    #[forge::hook(offset = 0x4CA0C4)]
    unsafe fn load_weapon_create(this: u32, stream: u32) -> u32 {
        let ok = original!(this, stream);
        if ok == 0 || this == 0 {
            return ok;
        }
        let name = unsafe { CStr::from_ptr((this + 8) as *const c_char) }.to_str().unwrap_or("");
        let Some(kind_id) = parse_weapon_kind_from_table_name(name, "weaponCreateW") else {
            return ok;
        };
        let Some(desc) = weapon_table(WeaponKind::from_gu(kind_id).unwrap()) else {
            return ok;
        };
        let rows: Vec<(u16, NativeWeaponCreate)> = STORE.with(|s| {
            s.native_weapons[desc.s_equip_slot]
                .iter()
                .filter_map(|w| {
                    let w_no = w.resolved_index?;
                    Some(
                        w.parsed
                            .creates
                            .iter()
                            .copied()
                            .map(move |c| (w_no, c)),
                    )
                })
                .flatten()
                .collect()
        });
        if !rows.is_empty() {
            let old_c = unsafe { read_u32(this + 100) } as usize;
            unsafe {
                extend_table(this, WEAPON_CREATE_FNS, old_c + rows.len(), |new_ptr, old_cnt, _| {
                    for (i, (w_no, c)) in rows.iter().enumerate() {
                        write_weapon_create(
                            new_ptr + ((old_cnt + i) * WEAPON_CREATE_FNS.stride) as u32,
                            *w_no,
                            c,
                        );
                    }
                });
            }
        }
        ok
    }

    #[forge::hook(offset = 0x4CA540)]
    unsafe fn load_weapon_process(this: u32, stream: u32) -> u32 {
        let ok = original!(this, stream);
        if ok == 0 || this == 0 {
            return ok;
        }
        let name = unsafe { CStr::from_ptr((this + 8) as *const c_char) }.to_str().unwrap_or("");
        let Some(kind_id) = parse_weapon_kind_from_table_name(name, "weaponProcessW") else {
            return ok;
        };
        let Some(desc) = weapon_table(WeaponKind::from_gu(kind_id).unwrap()) else {
            return ok;
        };
        let native_limit = NATIVE_WEAPON_BASE_COUNTS.with(|c| c[desc.s_equip_slot]);
        let rows: Vec<(u16, NativeWeaponProcess)> = STORE.with(|s| {
            let mut out = Vec::new();
            for w in &s.native_weapons[desc.s_equip_slot] {
                if let Some(w_no) = w.resolved_index {
                    for &p in &w.parsed.processes {
                        out.push((w_no, p));
                    }
                    if native_limit.is_some_and(|lim| usize::from(w_no) >= lim) {
                        for &(from, _, ref p_opt) in &w.parsed.reverse_derivations {
                            if native_limit.is_some_and(|lim| usize::from(from) >= lim)
                                && let Some(p) = *p_opt
                            {
                                out.push((w_no, p));
                            }
                        }
                    }
                }
                if w.resolved_index
                    .is_some_and(|w_no| native_limit.is_some_and(|lim| usize::from(w_no) >= lim))
                {
                    for &(target_no, p) in &w.parsed.extra_processes {
                        if native_limit.is_some_and(|lim| usize::from(target_no) >= lim) {
                            out.push((target_no, p));
                        }
                    }
                }
            }
            for d in &s.native_derivations[desc.s_equip_slot] {
                if native_limit.is_some_and(|lim| {
                    usize::from(d.from) >= lim && usize::from(d.target) >= lim
                }) && let Some(p) = d.process
                {
                    out.push((d.target, p));
                }
            }
            out
        });
        if !rows.is_empty() {
            let old_c = unsafe { read_u32(this + 100) } as usize;
            unsafe {
                extend_table(this, WEAPON_PROCESS_FNS, old_c + rows.len(), |new_ptr, old_cnt, _| {
                    for (i, (w_no, p)) in rows.iter().enumerate() {
                        write_weapon_process(
                            new_ptr + ((old_cnt + i) * WEAPON_PROCESS_FNS.stride) as u32,
                            *w_no,
                            p,
                        );
                    }
                });
            }
        }
        ok
    }

    #[forge::hook(offset = 0x4BFEA4)]
    unsafe fn load_armor_create(this: u32, stream: u32) -> u32 {
        let ok = original!(this, stream);
        if ok == 0 || this == 0 {
            return ok;
        }
        let name = unsafe { CStr::from_ptr((this + 8) as *const c_char) }.to_str().unwrap_or("");
        let Some(part) = parse_armor_part_create_name(name) else {
            return ok;
        };
        let rows: Vec<(u16, ArmorCreateRecipe)> = STORE.with(|s| {
            s.armor_series
                .iter()
                .filter_map(|a| {
                    let series_idx = u16::try_from(a.resolved_index?).ok()?;
                    Some(
                        a.parsed
                            .creates
                            .iter()
                            .filter(move |(p, _)| *p == part)
                            .map(move |&(_, c)| (series_idx, c)),
                    )
                })
                .flatten()
                .collect()
        });
        if !rows.is_empty() {
            let old_c = unsafe { read_u32(this + 100) } as usize;
            unsafe {
                extend_table(this, ARMOR_CREATE_FNS, old_c + rows.len(), |new_ptr, old_cnt, _| {
                    for (i, (series_idx, c)) in rows.iter().enumerate() {
                        write_armor_create(
                            new_ptr + ((old_cnt + i) * ARMOR_CREATE_FNS.stride) as u32,
                            *series_idx,
                            c,
                        );
                    }
                });
            }
        }
        ok
    }

    #[forge::hook(offset = 0x4C0324)]
    unsafe fn load_armor_process(this: u32, stream: u32) -> u32 {
        let ok = original!(this, stream);
        if ok == 0 || this == 0 {
            return ok;
        }
        let rows: Vec<(u16, ArmorProcessRecipe)> = STORE.with(|s| {
            s.armor_series
                .iter()
                .filter_map(|a| {
                    let series_idx = u16::try_from(a.resolved_index?).ok()?;
                    Some(
                        a.parsed
                            .processes
                            .iter()
                            .copied()
                            .map(move |p| (series_idx, p)),
                    )
                })
                .flatten()
                .collect()
        });
        if !rows.is_empty() {
            let old_c = unsafe { read_u32(this + 100) } as usize;
            unsafe {
                extend_table(this, ARMOR_PROCESS_FNS, old_c + rows.len(), |new_ptr, old_cnt, _| {
                    for (i, (series_idx, p)) in rows.iter().enumerate() {
                        write_armor_process(
                            new_ptr + ((old_cnt + i) * ARMOR_PROCESS_FNS.stride) as u32,
                            *series_idx,
                            p,
                        );
                    }
                });
            }
        }
        ok
    }

    #[forge::hook(offset = 0x6E7E08)]
    unsafe fn load_shop_lists(mgr: u32) -> u32 {
        let ret = original!(mgr);
        if mgr == 0 {
            return ret;
        }
        for desc in WEAPON_TABLES {
            let shop_obj = unsafe { read_u32(mgr + 4 * desc.shop_slot as u32) };
            if shop_obj == 0 {
                continue;
            }
            let entries: Vec<(u16, native::NativeShopEntry)> = STORE.with(|s| {
                s.native_weapons[desc.s_equip_slot]
                    .iter()
                    .filter_map(|w| Some((w.resolved_index?, w.parsed.shop?)))
                    .collect()
            });
            if !entries.is_empty() {
                let old_c = unsafe { read_u32(shop_obj + 100) } as usize;
                unsafe {
                    extend_table(
                        shop_obj,
                        desc.shop_fns,
                        old_c + entries.len(),
                        |new_ptr, old_cnt, _| {
                            for (i, (w_no, shop)) in entries.iter().enumerate() {
                                write_shop_entry(
                                    new_ptr + ((old_cnt + i) * desc.shop_fns.stride) as u32,
                                    *w_no,
                                    shop,
                                );
                            }
                        },
                    );
                }
            }
        }

        let armor_shop = unsafe { read_u32(mgr + 4 * ARMOR_SHOP_SLOT as u32) };
        if armor_shop != 0 {
            let entries: Vec<(u16, native::NativeShopEntry)> = STORE.with(|s| {
                s.armor_series
                    .iter()
                    .filter_map(|a| {
                        let idx = u16::try_from(a.resolved_index?).ok()?;
                        Some((idx, a.parsed.shop?))
                    })
                    .collect()
            });
            if !entries.is_empty() {
                let old_c = unsafe { read_u32(armor_shop + 100) } as usize;
                unsafe {
                    extend_table(
                        armor_shop,
                        ARMOR_SHOP_FNS,
                        old_c + entries.len(),
                        |new_ptr, old_cnt, _| {
                            for (i, (idx, shop)) in entries.iter().enumerate() {
                                write_shop_entry(
                                    new_ptr + ((old_cnt + i) * ARMOR_SHOP_FNS.stride) as u32,
                                    *idx,
                                    shop,
                                );
                            }
                        },
                    );
                }
            }
        }
        crate::equipment::effects::flush_pending();
        crate::equipment::traits::flush_pending();
        ret
    }

    // ---- C ABI Services ----

    unsafe extern "C" fn api_register_native_weapon(
        raw: *const NativeWeaponRegistration,
        out_index: *mut u16,
    ) -> i32 {
        if !on_game_thread() || raw.is_null() {
            return 2;
        }
        let r = unsafe { &*raw };
        if r.levels.is_null() || r.level_count == 0 || r.level_count > 255 {
            return 2;
        }
        let levels = unsafe { core::slice::from_raw_parts(r.levels, r.level_count) }.to_vec();
        if levels.iter().any(|l| {
            l.attack < 0 || l.kire_type >= 164 || l.kire_level > 12 || l.slots > 3 || !(-100..=100).contains(&l.affinity)
        }) {
            return 2;
        }
        let wrap_text = |raw_slots| unsafe { c_slots_from_raw(&raw_slots) };
        let (Some(base_name), Some(base_desc), Some(final_name), Some(final_desc), Some(limit_name), Some(limit_desc)) = (
            wrap_text(r.text.base_names),
            wrap_text(r.text.base_descriptions),
            wrap_text(r.text.final_names),
            wrap_text(r.text.final_descriptions),
            wrap_text(r.text.limit_names),
            wrap_text(r.text.limit_descriptions),
        ) else {
            return 2;
        };
        let creates = if r.create_count == 0 {
            Vec::new()
        } else if r.creates.is_null() {
            return 2;
        } else {
            unsafe { core::slice::from_raw_parts(r.creates, r.create_count) }.to_vec()
        };
        let processes = if r.process_count == 0 {
            Vec::new()
        } else if r.processes.is_null() {
            return 2;
        } else {
            unsafe { core::slice::from_raw_parts(r.processes, r.process_count) }.to_vec()
        };
        let shop = unsafe { r.shop.as_ref().copied() };
        let pwl = unsafe { r.pwl.as_ref().copied() };
        let (archive, primary_model, secondary_model) = if let Some(ov) = unsafe { r.model_override.as_ref() } {
            let (Some(a), Some(p), Some(s)) = (
                check_path_valid(ov.archive),
                check_path_valid(ov.primary_model),
                check_path_valid(ov.secondary_model),
            ) else {
                return 2;
            };
            (a, p, s)
        } else {
            (None, None, None)
        };
        let parsed = ParsedNativeWeapon {
            base: r.base,
            auto_model_id: false,
            levels,
            sharpness: Vec::new(),
            base_name,
            base_desc,
            final_name,
            final_desc,
            limit_name,
            limit_desc,
            creates,
            processes,
            extra_processes: Vec::new(),
            reverse_derivations: Vec::new(),
            shop,
            pwl,
            archive,
            primary_model,
            secondary_model,
            effects: Vec::new(),
            traits: Vec::new(),
        };
        match register_native_weapon_parsed(parsed) {
            Ok(idx) => {
                if !out_index.is_null() {
                    unsafe { out_index.write(idx) };
                }
                0
            }
            Err(code) => code,
        }
    }

    unsafe extern "C" fn api_register_native_derivation(
        raw: *const NativeWeaponDerivationRegistration,
    ) -> i32 {
        if !on_game_thread() || raw.is_null() {
            return 2;
        }
        let r = unsafe { &*raw };
        let process = unsafe { r.process.as_ref().copied() };
        let parsed = ParsedNativeDerivation {
            kind: r.kind,
            from: r.from_index,
            level: r.required_level,
            target: r.target_index,
            process,
        };
        match register_native_derivation_parsed(parsed) {
            Ok(()) => 0,
            Err(code) => code,
        }
    }

    unsafe extern "C" fn api_register_armor(
        raw: *const ArmorSeriesRegistration,
        out_index: *mut u32,
    ) -> i32 {
        if !on_game_thread() || raw.is_null() {
            return 2;
        }
        let r = unsafe { &*raw };
        let mut names: [LocalizedText; 5] = core::array::from_fn(|_| LocalizedText::default());
        let mut descriptions: [LocalizedText; 5] = core::array::from_fn(|_| LocalizedText::default());
        for i in 0..5 {
            if r.parts[i].slots > 3 {
                return 2;
            }
            let Some(n) = (unsafe { c_slots_from_raw(&r.names[i]) }) else {
                return 2;
            };
            let Some(d) = (unsafe { c_slots_from_raw(&r.descriptions[i]) }) else {
                return 2;
            };
            names[i] = n;
            descriptions[i] = d;
        }
        let creates = if r.create_count == 0 {
            Vec::new()
        } else if r.creates.is_null() {
            return 2;
        } else {
            unsafe { core::slice::from_raw_parts(r.creates, r.create_count) }
                .iter()
                .map(|&c| (c.part, c))
                .collect()
        };
        let processes = if r.process_count == 0 {
            Vec::new()
        } else if r.processes.is_null() {
            return 2;
        } else {
            unsafe { core::slice::from_raw_parts(r.processes, r.process_count) }.to_vec()
        };
        let shop = unsafe { r.shop.as_ref().copied() };
        let mut model_overrides = Vec::new();
        if r.model_override_count > 0 {
            if r.model_overrides.is_null() {
                return 2;
            }
            for ov in unsafe { core::slice::from_raw_parts(r.model_overrides, r.model_override_count) } {
                let (Some(a), Some(m), Some(c)) = (
                    check_path_valid(ov.archive),
                    check_path_valid(ov.model),
                    check_path_valid(ov.chain),
                ) else {
                    return 2;
                };
                for (enabled, gender) in [(ov.male, 0u8), (ov.female, 1u8)] {
                    if enabled {
                        model_overrides.push(super::manifest::ParsedArmorPartOverride {
                            part: ov.part,
                            gender,
                            archive: a.clone(),
                            model: m.clone(),
                            chain: c.clone(),
                        });
                    }
                }
            }
        }
        let parsed = ParsedArmorSeries {
            index: r.index,
            specified_mask: u32::MAX,
            auto_model_id: false,
            has_levels: true,
            sort_id: r.sort_id,
            model_id: r.model_id,
            male_wearable: r.male_wearable,
            female_wearable: r.female_wearable,
            blade_wearable: r.blade_wearable,
            gunner_wearable: r.gunner_wearable,
            price: r.price,
            unique_resist: r.unique_resist,
            unique_resist_id: r.unique_resist_id,
            resist: r.resist,
            enabled: r.parts.map(|p| p.enabled),
            slots: r.parts.map(|p| p.slots),
            skill_types: r.parts.map(|p| p.skill_types),
            skill_points: r.parts.map(|p| p.skill_points),
            rarity: r.rarity,
            max_lv: r.max_lv,
            max_lv_for_limit: r.max_lv_for_limit,
            defense: r.defense,
            def_lv_up_tbl_index: r.def_lv_up_tbl_index,
            defense_curve: None,
            symbol_col: r.symbol_col,
            male_color: r.male_color,
            female_color: r.female_color,
            male_se: r.male_se,
            female_se: r.female_se,
            gimmick_disp_type: r.gimmick_disp_type,
            names,
            descriptions,
            creates,
            processes,
            shop,
            model_overrides,
            effects: Vec::new(),
            traits: Vec::new(),
        };
        match register_armor_parsed(parsed) {
            Ok(idx) => {
                if !out_index.is_null() {
                    unsafe { out_index.write(idx) };
                }
                0
            }
            Err(code) => code,
        }
    }

    unsafe extern "C" fn api_register_amulet_tier(
        raw: *const AmuletTierRegistration,
        out_index: *mut u32,
    ) -> i32 {
        if !on_game_thread() || raw.is_null() {
            return 2;
        }
        let r = unsafe { &*raw };
        let (Some(name), Some(description)) = (
            unsafe { c_slots_from_raw(&r.names) },
            unsafe { c_slots_from_raw(&r.descriptions) },
        ) else {
            return 2;
        };
        let parsed = ParsedAmuletTier {
            index: r.index,
            price: r.price,
            rarity: r.rarity,
            name,
            description,
        };
        match register_amulet_tier_parsed(parsed) {
            Ok(idx) => {
                if !out_index.is_null() {
                    unsafe { out_index.write(idx) };
                }
                0
            }
            Err(code) => code,
        }
    }

    unsafe extern "C" fn api_register_amulet_skill(raw: *const AmuletSkillEntry) -> i32 {
        if !on_game_thread() || raw.is_null() {
            return 2;
        }
        match register_amulet_skill_parsed(unsafe { *raw }) {
            Ok(()) => 0,
            Err(code) => code,
        }
    }

    unsafe extern "C" fn api_register_amulet_slot(raw: *const AmuletSlotEntry) -> i32 {
        if !on_game_thread() || raw.is_null() {
            return 2;
        }
        match register_amulet_slot_parsed(unsafe { *raw }) {
            Ok(()) => 0,
            Err(code) => code,
        }
    }

    pub(crate) fn install(base: u32) {
        static NATIVE_WEAPON_API: native::Service = native::Service {
            register: api_register_native_weapon,
            register_derivation: api_register_native_derivation,
        };
        static ARMOR_API: armor::Service = armor::Service {
            register: api_register_armor,
        };
        static AMULET_API: amulet::Service = amulet::Service {
            register_tier: api_register_amulet_tier,
            register_skill: api_register_amulet_skill,
            register_slot: api_register_amulet_slot,
        };
        unsafe {
            native::publish(&NATIVE_WEAPON_API);
            armor::publish(&ARMOR_API);
            amulet::publish(&AMULET_API);
        }
        super::effects::install();
        super::traits::install();
        forge::install_hook!(base, s_equip_data_init);
    }

    pub(crate) fn scan_romfs() {
        scanner::scan_romfs();
    }

    pub(crate) fn on_custom_weapon_registered(id: mhgu_sdk::weapon::WeaponId) {
        scanner::on_custom_weapon_registered(id);
    }

    pub(crate) fn on_equipment_registered(id: mhgu_sdk::weapon::WeaponId) {
        scanner::on_equipment_registered(id);
    }

    pub(crate) fn resolve_resource(key: u32) -> Option<u32> {
        model::resolve_resource(key)
    }

    pub(crate) unsafe fn rewrite_arc_path(
        out_mt_str: u32,
        case_id: u32,
        arg4: u32,
        arg5: u32,
    ) -> bool {
        unsafe { model::rewrite_arc_path(out_mt_str, case_id, arg4, arg5) }
    }

    pub(crate) unsafe fn prepare_native_part(actor: u32, slot: u32, part: u32) -> Option<u32> {
        unsafe { model::prepare_native_part(actor, slot, part) }
    }

    pub(crate) fn is_model_archive(path: &CStr) -> bool {
        model::is_model_archive(path)
    }
}

#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub(crate) use runtime::*;
