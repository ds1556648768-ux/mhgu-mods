//! Multi-manifest convention-directory equipment scanner (`app:/nativeNX/table/equipment`).

use super::manifest::{
    LocalizedText, ParsedExtendedDerivation, ParsedExtendedWeapon, infer_dir_hint,
    parse_manifest_bytes,
};
use crate::save::fs;
use alloc::{
    boxed::Box,
    collections::{BTreeMap, BTreeSet},
    ffi::CString,
    format,
    string::String,
    vec::Vec,
};
use core::ffi::CStr;
use mhgu_sdk::{
    sync::Shared,
    weapon::{EquipmentLevel, EquipmentModel, WeaponEquipment, WeaponId},
};

const EQUIPMENT_DIR_REL: &str = "nativeNX/table/equipment";
const MAX_SCAN_DEPTH: usize = 3;
const MAX_MANIFEST_BYTES: usize = 4 * 1024 * 1024;

static SCANNED_FILES: Shared<BTreeSet<String>> = Shared::new(BTreeSet::new());
// A pending declaration owns its ID even before its weapon class is loaded.
static SOURCES: Shared<BTreeMap<u16, &'static str>> = Shared::new(BTreeMap::new());
static PENDING_EXTENDED: Shared<BTreeMap<u16, Vec<ParsedExtendedWeapon>>> =
    Shared::new(BTreeMap::new());
static PENDING_EXTENDED_DERIVATIONS: Shared<BTreeMap<u16, Vec<ParsedExtendedDerivation>>> =
    Shared::new(BTreeMap::new());

pub(super) fn pick_active_cstr(text: &LocalizedText) -> Option<&'static CStr> {
    let sys = unsafe { *((forge::mem::text_addr() + 0x188CA48) as *const u32) };
    let lang = if sys == 0 {
        8
    } else {
        unsafe { *((sys + 165) as *const u8) as usize }
    };
    let s = text.pick(lang)?;
    Some(Box::leak(s.clone().into_boxed_c_str()))
}

fn leak_cstr(c: CString) -> &'static CStr {
    Box::leak(c.into_boxed_c_str())
}

fn commit_extended_weapon(item: ParsedExtendedWeapon) {
    let equip_id = item.equipment.id;
    let weapon_id = item.equipment.weapon;
    if !WeaponId::is_custom(weapon_id.get()) {
        forge::log::prelude::warn!(
            "Rejected extended equipment {} targeting protected native weapon {}",
            equip_id.get(),
            weapon_id.get()
        );
        return;
    }
    let Some(name) = pick_active_cstr(&item.name) else {
        forge::log::prelude::warn!("Skipping extended equipment {} with empty name", equip_id.get());
        return;
    };
    let Some(details) = pick_active_cstr(&item.details) else {
        forge::log::prelude::warn!("Skipping extended equipment {} with empty details", equip_id.get());
        return;
    };
    let model = match (item.archive, item.model) {
        (Some(archive), Some(model)) => Some(EquipmentModel {
            archive: leak_cstr(archive),
            model: leak_cstr(model),
        }),
        _ => None,
    };
    let equipment: &'static WeaponEquipment = Box::leak(Box::new(item.equipment));
    let levels: &'static [EquipmentLevel] = Box::leak(item.levels.into_boxed_slice());

    let rc = crate::weapon::inventory::register_equipment_parsed(
        equipment,
        levels,
        name,
        details,
        model,
        Box::leak(item.sharpness.into_boxed_slice()),
    );
    if rc == 2 {
        // Already registered (idempotent re-scan / duplicate manifest entry).
        return;
    }
    if rc != 0 {
        forge::log::prelude::warn!(
            "Failed to register extended equipment {} (weapon {}, rc={rc})",
            equip_id.get(),
            weapon_id.get()
        );
        return;
    }

    if let Some(offhand_model) = item.offhand_model {
        let model_cstr = leak_cstr(offhand_model);
        crate::weapon::inventory::bind_offhand_model(equip_id, weapon_id, model_cstr);
    }

    if let Some(shop) = item.shop {
        let _ = crate::weapon::trade::register_shop_parsed(
            equip_id.get(),
            shop.open_flag,
            shop.open_flag2,
        );
    }
    if let Some(forge_recipe) = item.forge_recipe {
        let _ = crate::weapon::trade::register_forge_parsed(equip_id.get(), forge_recipe, [0; 4]);
    }
    for (lvl, recipe, points) in item.upgrades {
        let _ = crate::weapon::trade::register_upgrade_parsed(equip_id.get(), lvl, recipe, points);
    }
    let target = mhgu_sdk::equipment_effect::EquipmentTarget::extended_weapon(equip_id);
    for binding in item.effects {
        super::effects::queue_binding(target, binding);
    }
    for binding in item.traits {
        super::traits::queue_binding(target, binding);
    }
}

pub(crate) fn pending_id(id: u16) -> bool {
    PENDING_EXTENDED.with(|pending| pending.values().any(|rows| {
        rows.iter().any(|item| item.equipment.id.get() == id)
    }))
}

fn process_manifest(rel_subpath: &str, bytes: &[u8]) {
    let hint = infer_dir_hint(rel_subpath);
    let parsed = match parse_manifest_bytes(bytes, hint) {
        Ok(p) => p,
        Err(err) => {
            forge::log::prelude::warn!("Failed parsing equipment manifest {rel_subpath}: {err}");
            return;
        }
    };

    // Reject the whole conflicting file before binding any recipes, presets or effects.
    let mut ids = BTreeSet::new();
    for id in parsed.native_weapons.iter().map(|w| w.base.index).filter(|&i| i >= 256)
        .chain(parsed.extended_weapons.iter().map(|w| w.equipment.id.get()))
    {
        let conflict = if !ids.insert(id) {
            Some(rel_subpath)
        } else {
            SOURCES.with(|map| map.get(&id).copied()).or_else(||
                crate::weapon::inventory::is_equipment_registered(id).then_some("code registration"))
        };
        if let Some(first) = conflict {
            forge::log::prelude::warn!("Equipment ID {id} conflict: {rel_subpath} and {first}, rejecting {rel_subpath}");
            return;
        }
    }
    if !ids.is_empty() {
        let source: &'static str = Box::leak(String::from(rel_subpath).into_boxed_str());
        SOURCES.with(|map| map.extend(ids.into_iter().map(|id| (id, source))));
    }

    for (name, preset) in parsed.effect_presets {
        super::effects::register_preset(name, preset);
    }
    for (name, preset) in parsed.trait_presets {
        super::traits::register_preset(name, preset);
    }

    for nw in parsed.native_weapons {
        if let Err(rc) = super::register_native_weapon_parsed(nw) {
            forge::log::prelude::warn!("Rejected native weapon in {rel_subpath} (code {rc})");
        }
    }
    for arm in parsed.armor {
        if let Err(rc) = super::register_armor_parsed(arm) {
            forge::log::prelude::warn!("Rejected armor series in {rel_subpath} (code {rc})");
        }
    }
    for tier in parsed.amulet_tiers {
        if let Err(rc) = super::register_amulet_tier_parsed(tier) {
            forge::log::prelude::warn!("Rejected amulet tier in {rel_subpath} (code {rc})");
        }
    }
    for skill in parsed.amulet_skills {
        if let Err(rc) = super::register_amulet_skill_parsed(skill) {
            forge::log::prelude::warn!("Rejected amulet skill in {rel_subpath} (code {rc})");
        }
    }
    for slot in parsed.amulet_slots {
        if let Err(rc) = super::register_amulet_slot_parsed(slot) {
            forge::log::prelude::warn!("Rejected amulet slot in {rel_subpath} (code {rc})");
        }
    }
    for nd in parsed.native_derivations {
        if let Err(rc) = super::register_native_derivation_parsed(nd) {
            forge::log::prelude::warn!("Rejected native derivation in {rel_subpath} (code {rc})");
        }
    }
    for ew in parsed.extended_weapons {
        let wid = ew.equipment.weapon;
        if crate::weapon::inventory::is_weapon_type_registered(wid) {
            commit_extended_weapon(ew);
        } else {
            PENDING_EXTENDED.with(|pending| {
                let list = pending.entry(wid.get()).or_default();
                if list.iter().any(|existing| existing.equipment.id == ew.equipment.id) {
                    forge::log::prelude::warn!(
                        "Duplicate pending extended weapon id {} in {rel_subpath}",
                        ew.equipment.id.get()
                    );
                } else {
                    list.push(ew);
                }
            });
        }
    }
    for ed in parsed.extended_derivations {
        PENDING_EXTENDED_DERIVATIONS.with(|pending| {
            let list = pending.entry(ed.weapon).or_default();
            if let Some(existing) = list
                .iter()
                .find(|existing| existing.from == ed.from && existing.target == ed.target)
            {
                if existing.min_upgrade != ed.min_upgrade
                    || existing.target_upgrade != ed.target_upgrade
                    || existing.steps != ed.steps
                    || existing.recipe != ed.recipe
                {
                    forge::log::prelude::warn!(
                        "Conflicting pending extended derivation {} -> {} in {rel_subpath}",
                        ed.from.get(),
                        ed.target.get()
                    );
                }
            } else {
                list.push(ed);
            }
        });
    }
}

fn flush_pending_derivations(weapon_filter: Option<u16>) {
    let candidates: Vec<ParsedExtendedDerivation> = PENDING_EXTENDED_DERIVATIONS.with(|pending| {
        let mut ready = Vec::new();
        let keys: Vec<u16> = match weapon_filter {
            Some(wid) => alloc::vec![wid],
            None => pending.keys().copied().collect(),
        };
        for wid in keys {
            if let Some(list) = pending.get_mut(&wid) {
                let mut i = 0;
                while i < list.len() {
                    let d = &list[i];
                    if crate::weapon::inventory::is_equipment_registered(d.from.get())
                        && crate::weapon::inventory::is_equipment_registered(d.target.get())
                    {
                        ready.push(list.remove(i));
                    } else {
                        i += 1;
                    }
                }
                if list.is_empty() {
                    pending.remove(&wid);
                }
            }
        }
        ready
    });
    for d in candidates {
        if crate::weapon::inventory::definition(d.from.get())
            .is_none_or(|w| w.equipment.weapon.get() != d.weapon)
        {
            forge::log::prelude::warn!("Wrong class for equipment {}", d.from.get());
            continue;
        }
        let rc = crate::weapon::trade::register_derivation_parsed(
            d.from.get(),
            d.min_upgrade,
            d.target.get(),
            d.target_upgrade,
            d.recipe,
            d.steps,
        );
        if rc != 0 {
            forge::log::prelude::warn!(
                "Failed to register extended derivation {} -> {} (rc={rc})",
                d.from.get(),
                d.target.get()
            );
        }
    }
}

fn is_json_file(name: &str) -> bool {
    name.len() > 5
        && name.as_bytes()[name.len() - 5..].eq_ignore_ascii_case(b".json")
        && !name.starts_with('.')
}

fn scan_dir(mount: &str, rel_subpath: &str, depth: usize) {
    if depth > MAX_SCAN_DEPTH {
        return;
    }
    let dir_path = if rel_subpath.is_empty() {
        format!("{mount}:/{EQUIPMENT_DIR_REL}")
    } else {
        format!("{mount}:/{EQUIPMENT_DIR_REL}/{rel_subpath}")
    };
    let Ok(dir_c) = CString::new(dir_path.as_str()) else {
        return;
    };
    let entries = match fs::list_dir(&dir_c) {
        Ok(Some(list)) => list,
        Ok(None) => return,
        Err(err) => {
            forge::log::prelude::warn!("Failed listing {dir_path}: {err}");
            return;
        }
    };
    for entry in entries {
        if entry.name.starts_with('.') {
            continue;
        }
        let child_rel = if rel_subpath.is_empty() {
            entry.name.clone()
        } else {
            format!("{rel_subpath}/{}", entry.name)
        };
        if entry.is_dir {
            scan_dir(mount, &child_rel, depth + 1);
        } else if is_json_file(&entry.name) {
            let already = SCANNED_FILES.with(|seen| seen.contains(&child_rel));
            if already {
                continue;
            }
            let file_path = format!("{mount}:/{EQUIPMENT_DIR_REL}/{child_rel}");
            let Ok(file_c) = CString::new(file_path.as_str()) else {
                continue;
            };
            match fs::read(&file_c, MAX_MANIFEST_BYTES) {
                Ok(Some(bytes)) => {
                    SCANNED_FILES.with(|seen| {
                        seen.insert(child_rel.clone());
                    });
                    process_manifest(&child_rel, &bytes);
                }
                Ok(None) => {}
                Err(err) => {
                    forge::log::prelude::warn!("Failed reading {file_path}: {err}");
                }
            }
        }
    }
}

/// Scan `app:/nativeNX/table/equipment` recursively for new JSON manifests.
/// Files already processed in previous scans are skipped cleanly.
pub(crate) fn scan_romfs() {
    let mount = fs::romfs_mount();
    scan_dir(mount, "", 0);
    flush_pending_derivations(None);
    super::effects::flush_pending();
    super::traits::flush_pending();
}

/// Called right after a custom `WeaponId >= 16` registers in `weapon::inventory`.
/// Re-scans RomFS (in case the weapon plugin loaded after `mhgu-sdk-runtime`)
/// and commits any deferred extended-weapon manifest entries for `weapon_id`.
pub(crate) fn on_custom_weapon_registered(weapon_id: WeaponId) {
    scan_romfs();
    let ready = PENDING_EXTENDED.with(|pending| pending.remove(&weapon_id.get()));
    if let Some(items) = ready {
        for item in items {
            commit_extended_weapon(item);
        }
    }
    flush_pending_derivations(Some(weapon_id.get()));
    super::effects::flush_pending();
    super::traits::flush_pending();
}

pub(crate) fn on_equipment_registered(weapon_id: WeaponId) {
    flush_pending_derivations(Some(weapon_id.get()));
}
