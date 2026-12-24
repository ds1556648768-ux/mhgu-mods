//! Native weapon classes backed by SDK instances. Private rows are never inserted
//! into GU's byte-indexed level/derivation tables or written to a retail slot.
pub(crate) mod view;
use super::{
    manifest::{self, ParsedNativeWeapon},
    scanner::pick_active_cstr,
    tables,
};
use crate::{
    gu::{gu, read, set},
    weapon::{
        inventory::{self, Presentation, RegisteredEquipment},
        records, trade,
    },
};
use alloc::{boxed::Box, collections::BTreeMap, vec, vec::Vec};
use core::{
    ffi::CStr,
    sync::atomic::{AtomicBool, Ordering},
};
use mhgu_sdk::sync::Shared;
use mhgu_sdk::{
    weapon::{
        Element, EquipmentId, EquipmentLevel, EquipmentModel, EquippedWeapon, WeaponEquipment,
        native::NativePlayerWeaponListEntry,
    },
};

// GU 0x560C5C indexes the atlas-0 icon table by equipment class.
const EQUIPMENT_ICONS: u32 = 0x162e7dc;
const FIRST_WEAPON_CLASS: u32 = 7;

pub(crate) struct Native {
    pub kind: u8,
    pub default_kinsect: u8,
    pub sort_id: u16,
    pub offhand: Option<&'static CStr>,
    model_id: Option<u16>,
    pub final_text: [Option<&'static CStr>; 2],
    pub limit_text: [Option<&'static CStr>; 2],
    pub pwl: Option<NativePlayerWeaponListEntry>,
    pub signature: u32,
    pub trait_count: usize,
    bases: view::Bases,
    levels: Box<[u32]>,
    stride: u32,
}

impl Native {
    pub(super) fn set_special_skill(&self, variant: tables::BaseVariant, value: u8) {
        unsafe { self.bases.write(variant.special_skill_offset() as u32, value) };
    }

    pub(crate) fn current_model_id(&self) -> u16 {
        unsafe { read(self.bases.at(0), 8) }
    }

    pub(crate) fn model_assigned(&self) -> bool {
        self.model_id.is_some() || self.current_model_id() != 0
    }

    fn level(&self, upgrade: u16) -> u32 {
        self.levels.as_ptr() as u32 + self.stride * u32::from(upgrade)
    }
}

static EXACT: Shared<BTreeMap<u32, [u16; 7]>> = Shared::new(BTreeMap::new());

pub(super) fn exact_sharpness(row: u32, colour: usize) -> Option<u32> {
    EXACT.with(|rows| Some(u32::from(rows.get(&row)?[colour])))
}

pub(crate) fn mix(h: u32, value: u32) -> u32 {
    (h ^ value).wrapping_mul(16777619)
}

// Reserve explicit high-ID model slots before GU allocates automatic
// slots for appended low IDs. The item ID and model ID are independent.
pub(super) fn model_end(kind: u8) -> usize {
    inventory::EQUIPMENT.with(|db| {
        db.values()
            .filter_map(|w| w.native.filter(|n| n.kind == kind)?.model_id)
            .max()
            .map_or(0, |last| usize::from(last) + 1)
    })
}

// The real class table owns the first PWL rows. Allocate only model rows,
// never weapon IDs, and never advance the cursor on a second initialization.
pub(super) fn append_models(
    kind: u8,
    old_count: usize,
    template: Option<NativePlayerWeaponListEntry>,
    max_model: &mut usize,
    entries: &mut Vec<(usize, NativePlayerWeaponListEntry)>,
) {
    if !enabled() {
        return;
    }
    let native = inventory::EQUIPMENT.with(|db| {
        db.values()
            .filter_map(|w| Some((w.native.filter(|n| n.kind == kind)?, w.model)))
            .collect::<Vec<_>>()
    });
    let min = mhgu_sdk::weapon::native::native_model_limit(
        mhgu_sdk::weapon::WeaponKind::from_gu(kind).unwrap(),
    );
    let mut next = old_count.max(*max_model).max(usize::from(min));
    for (n, _) in &native {
        if let Some(id) = n.model_id {
            next = next.max(usize::from(id) + 1);
        }
    }
    for (n, model) in native {
        let id = match n.model_id {
            Some(id) => usize::from(id),
            None => {
                let old = n.current_model_id();
                if old != 0 {
                    usize::from(old)
                } else {
                    let Ok(id) = u16::try_from(next) else {
                        forge::log::prelude::warn!("No free model slot for weapon class {kind}");
                        continue;
                    };
                    unsafe { n.bases.write(8, id) };
                    next += 1;
                    usize::from(id)
                }
            }
        };
        *max_model = (*max_model).max(id + 1);
        if id < old_count || id < usize::from(min) {
            continue;
        }
        if let Some(model) = model {
            super::model::register_weapon_model_override(
                kind,
                id as u16,
                super::model::WeaponModelOverride {
                    archive: Some(model.archive.into()),
                    primary_model: Some(model.model.into()),
                    secondary_model: n.offhand.map(Into::into),
                },
            );
        }
        // For a new mesh with no declaration, copy the same class's
        // starter PWL. A zero-filled row loses the switch axe's gimmick
        // bank, for example. Explicit zeros are an intentional override.
        if let Some(pwl) = n.pwl.or(template) {
            if entries.iter().any(|&(i, _)| i == id) {
                forge::log::prelude::warn!("Duplicate model slot {kind}/{id}, keeping first PWL");
            } else {
                entries.push((id, pwl));
            }
        }
    }
}

static INSTALLED: AtomicBool = AtomicBool::new(false);

pub(crate) fn enabled() -> bool {
    INSTALLED.load(Ordering::Acquire)
}

fn keep(s: alloc::ffi::CString) -> &'static CStr {
    Box::leak(s.into_boxed_c_str())
}

pub(super) fn register(w: ParsedNativeWeapon) -> Result<u16, i32> {
    let b = w.base;
    let id = EquipmentId::new(b.index).ok_or(2)?;
    let desc = tables::weapon_table(b.kind).ok_or(2)?;
    if inventory::is_equipment_registered(b.index) || super::scanner::pending_id(b.index) {
        return Err(1);
    }
    if !w.auto_model_id
        && b.model_id < mhgu_sdk::weapon::native::native_model_limit(b.kind)
        && (w.archive.is_some() || w.pwl.is_some())
    {
        return Err(2);
    }
    let kind = b.kind.gu_id();
    let name = pick_active_cstr(&w.base_name).ok_or(2)?;
    let details = pick_active_cstr(&w.base_desc).ok_or(2)?;
    let model = match (w.archive, w.primary_model) {
        (Some(a), Some(m)) => Some(EquipmentModel {
            archive: keep(a),
            model: keep(m),
        }),
        (None, None) if w.secondary_model.is_none() => None,
        _ => return Err(2),
    };

    // The GU constructors provide class-specific vtables. Use one private
    // base and a dense level array per ID; no allocation up to max(ID).
    let stride = desc.level_fns.stride;
    let mut base = vec![0u32; desc.base_fns.stride / 4];
    let mut rows = vec![0u32; stride / 4 * w.levels.len()].into_boxed_slice();
    let ptr = base.as_mut_ptr() as u32;
    let mut levels = Vec::with_capacity(w.levels.len());
    unsafe {
        gu!(desc.base_fns.ctor, ptr);
        tables::write_weapon_base(ptr, desc.base_variant, b.index, &b);
        set(
            ptr,
            13,
            (w.levels.len() - usize::from(b.max_lv_for_limit)) as u8,
        );
        for (i, l) in w.levels.iter().enumerate() {
            let at = rows.as_mut_ptr() as u32 + (i * stride) as u32;
            gu!(desc.level_fns.ctor, at);
            // mNo is only meaningful to GU's 13DDB0 table join. These rows
            // are looked up by (instance, upgrade), never by that byte.
            tables::write_weapon_level(at, desc.level_variant, i as u32, 0, l);
            levels.push(EquipmentLevel {
                attack: l.attack,
                defense: l.defense,
                slots: l.slots,
                affinity: l.affinity,
                sharpness_type: l.kire_type,
                sharpness_level: l.kire_level,
                element_values: [
                    l.element_value,
                    if kind == 11 {
                        l.element_value2_or_extra
                    } else {
                        0
                    },
                ],
            });
        }
    }
    let equipment = WeaponEquipment {
        id,
        weapon: EquippedWeapon::Native(b.kind),
        rarity: b.rarity,
        elements: [
            Element::from_raw(b.element),
            Element::from_raw(if kind == 11 { b.element2_or_extra } else { 0 }),
        ],
        sound_material: b.snd_material,
        sound_request: b.srqr_no,
        special_skill: b.special_skill,
        price: b.price,
        price_change_level: b.price_change_lv,
        limit_level: b.max_lv_for_limit,
    };
    // Compare initialized data, never vtable addresses, translated strings or paths.
    let signature = rows
        .chunks_exact(stride / 4)
        .flat_map(|r| &r[1..])
        .chain(&base[3..])
        .copied()
        .fold(u32::from(kind), mix);
    let signature = w
        .sharpness
        .iter()
        .enumerate()
        .fold(signature, |sum, (i, row)| {
            row.map_or(sum, |values| {
                values
                    .into_iter()
                    .map(u32::from)
                    .fold(mix(sum, i as u32), mix)
            })
        });
    EXACT.with(|exact| {
        for (i, bounds) in w.sharpness.iter().enumerate() {
            if let Some(bounds) = bounds {
                exact.insert(rows.as_ptr() as u32 + (i * stride) as u32, *bounds);
            }
        }
    });
    let native = Box::leak(Box::new(Native {
        kind,
        default_kinsect: if kind == 13 { b.element2_or_extra } else { 0 },
        sort_id: if b.sort_id == 0 { b.index } else { b.sort_id },
        bases: view::Bases::new(base, levels.len()),
        levels: rows,
        stride: stride as u32,
        model_id: (!w.auto_model_id).then_some(b.model_id),
        final_text: [
            pick_active_cstr(&w.final_name),
            pick_active_cstr(&w.final_desc),
        ],
        limit_text: [
            pick_active_cstr(&w.limit_name),
            pick_active_cstr(&w.limit_desc),
        ],
        trait_count: w.traits.len(),
        // GU uses the second socket for the instance's live kinsect.
        offhand: w.secondary_model.filter(|_| kind != 13).map(keep),
        pwl: w.pwl,
        signature,
    }));
    let class = FIRST_WEAPON_CLASS + u32::from(kind);
    let registered = RegisteredEquipment {
        entry: None,
        custom: None,
        native: Some(native),
        kind: Presentation {
            icon: unsafe { read(forge::mem::text_addr(), EQUIPMENT_ICONS + class) },
            ranged: crate::weapon::menu::ranged(u32::from(kind)),
        },
        equipment: Box::leak(Box::new(equipment)),
        levels: Box::leak(levels.into_boxed_slice()),
        sharpness: Box::leak(w.sharpness.into_boxed_slice()),
        name,
        details,
        model,
        offhand: None,
    };
    inventory::EQUIPMENT.with(|db| db.insert(b.index, registered));
    if model.is_some()
        || w.auto_model_id
        || b.model_id >= mhgu_sdk::weapon::native::native_model_limit(b.kind)
    {
        super::model::install();
        super::model::mark_extensions_active();
    }
    if kind == 13 {
        super::grid::kinsect::install(forge::mem::text_addr());
    }
    if !INSTALLED.swap(true, Ordering::AcqRel) {
        let base = forge::mem::text_addr();
        view::install(base);
        crate::weapon::stats::install_native_queries(base);
        crate::weapon::model::projection::install(base);
        forge::install_hook!(base, base_for_record);
        forge::install_hook!(base, display_base);
        forge::install_hook!(base, level_for_record);
        unsafe {
            forge::sys::hook::forge_hook_create(
                (base + 0xdf814) as *const _,
                equipment_part as *const _,
                core::ptr::null_mut(),
            );
        }
    }
    if let Some(shop) = w.shop {
        trade::register_shop_parsed(b.index, shop.open_flag, shop.open_flag2);
    }
    if let Some(c) = w.creates.first() {
        trade::register_forge_parsed(
            b.index,
            manifest::fixed_recipe(c.items, c.nums).map_err(|_| 2)?,
            c.keys,
        );
    }
    for p in w.processes {
        trade::register_upgrade_parsed(
            b.index,
            p.lv - 2,
            manifest::process_recipe(&p).map_err(|_| 2)?,
            None,
        );
    }
    super::manager::bind_weapon(registered.equipment.id, w.effects, w.traits);
    Ok(b.index)
}

// 38EAE4 chooses the eligible participant itself. Its sole read at
// 38ECC4 takes the weapon category for the usage counter and diary.
// Keep that selection intact without touching the retail or peer record.
#[unsafe(naked)]
unsafe extern "C" fn equipment_part(_stats: u32, _part: u32) -> u32 {
    core::arch::naked_asm!("mov r2, lr", "b {query}", query = sym equipment_part_at);
}

extern "C" fn equipment_part_at(stats: u32, part: u32, caller: u32) -> u32 {
    if part == 0
        && caller.wrapping_sub(forge::mem::text_addr()) == 0x38ecc4
        && let Some(kind) = inventory::selected_native()
    {
        static HEADERS: [[u32; 2]; 15] = {
            let mut rows = [[0; 2]; 15];
            let mut i = 0;
            while i < rows.len() {
                rows[i][1] = FIRST_WEAPON_CLASS + i as u32;
                i += 1;
            }
            rows
        };
        return HEADERS[kind as usize].as_ptr() as u32;
    }
    // Retail DF814 is exactly this address calculation.
    stats.wrapping_add(20).wrapping_add(part.wrapping_mul(44))
}

fn native(record: u32) -> Option<(&'static Native, u16)> {
    if record == 0 {
        return None;
    }
    let shown = if mhgu_sdk::service::on_game_thread() {
        unsafe { records::for_record(record) }?
    } else {
        records::snapshot(record)?
    };
    Some((shown.definition.native?, shown.upgrade))
}

#[forge::hook(offset = 0x13f03c)]
unsafe fn base_for_record(manager: u32, record: u32) -> u32 {
    if let Some((n, rank)) = native(record) {
        return n.bases.at(rank);
    }
    original!(manager, record)
}

#[forge::hook(offset = 0x13f060)]
unsafe fn display_base(manager: u32, record: u32) -> u32 {
    if let Some((n, rank)) = native(record) {
        return n.bases.at(rank);
    }
    original!(manager, record)
}

#[forge::hook(offset = 0x13f0f0)]
unsafe fn level_for_record(manager: u32, record: u32) -> u32 {
    if let Some((n, rank)) = native(record) {
        return n.level(rank);
    }
    original!(manager, record)
}
