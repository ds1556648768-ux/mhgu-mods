//! Shared slot and record resolution for the hunter's entire equipment set.
mod bindings;
mod weapons;

use super::{effects, schema::Binding, traits};
use crate::gu::read;
use alloc::vec::Vec;
pub(in crate::equipment) use bindings::{EFFECTS, Instance, TRAITS};
use mhgu_sdk::{
    amulet::{self, NATIVE_AMULET_TIER_COUNT},
    armor::{self, ArmorPart, NATIVE_ARMOR_SERIES_COUNT},
    equipment::{self, EquipmentSlot, EquipmentTarget, EquipmentTargetKind, EquipmentView},
    service::on_game_thread,
    weapon::{EquipmentId, native},
};
pub(in crate::equipment) use weapons::{
    calc_kind, effective_kind, row, set_special_skill, sound_request,
};

enum TargetReadiness {
    Rejected(i32),
    Wait,
    Ready(EquipmentTarget),
}

pub(super) fn bind_weapon(id: EquipmentId, effects: Vec<Binding>, traits: Vec<Binding>) {
    if let Some(target) = weapons::target(id) {
        queue(target, effects, traits);
    }
}

pub(super) fn queue(target: EquipmentTarget, effects: Vec<Binding>, traits: Vec<Binding>) {
    EFFECTS.queue(effects.into_iter().map(|b| (target, b)));
    TRAITS.queue(traits.into_iter().map(|b| (target, b)));
}

pub(super) fn flush_pending() {
    EFFECTS.flush_pending();
    TRAITS.flush_pending();
}

pub(crate) fn weapon_profile(id: EquipmentId, expected: usize, hash: u32) -> Option<u32> {
    TRAITS.profile(weapons::target(id)?, expected, hash)
}

fn canonical(target: EquipmentTarget) -> EquipmentTarget {
    if target.kind == EquipmentTargetKind::ArmorPart {
        target
    } else {
        weapons::canonical(target)
    }
}

fn check_target(mut target: EquipmentTarget) -> TargetReadiness {
    use TargetReadiness::*;
    if target.kind != EquipmentTargetKind::ArmorPart {
        return weapons::check(target);
    }
    if u32::from(target.id) < NATIVE_ARMOR_SERIES_COUNT
        || target.sub_kind != 0xFF && target.sub_kind > 4
    {
        return Rejected(2);
    }
    if let Some(model_id) = super::is_registered_armor_series(u32::from(target.id)) {
        target.model_id = model_id;
        Ready(target)
    } else if !super::armor_table_loaded() && super::has_pending_armor_series(u32::from(target.id))
    {
        Wait
    } else {
        Rejected(3)
    }
}

// 13C208 uses separate tables for each weapon class, armor series and amulets.
// During startup some tables may not yet have been loaded.
fn table_row(slot: u32, stride: usize, id: u16) -> Option<u32> {
    unsafe {
        let manager = read::<u32>(forge::mem::text_addr(), 0x1856b18);
        if manager == 0 {
            return None;
        }
        let table = read::<u32>(manager, 4 * slot);
        if table == 0 || u32::from(id) >= read::<u32>(table, 100) {
            return None;
        }
        let rows = read::<u32>(table, 108);
        (rows != 0).then(|| rows + u32::from(id) * stride as u32)
    }
}

fn record_level(record: u32) -> u16 {
    ((unsafe { read::<u16>(record, 4) } >> 5) & 31) + 1
}

fn armor_view(record: u32, part: ArmorPart, mode: Loadout) -> Option<EquipmentView> {
    let visual = match mode {
        Loadout::Displayed => unsafe { read(record, 8) },
        Loadout::Actual => 0,
    };
    let series = if visual != 0 {
        visual
    } else {
        unsafe { read(record, 6) }
    };
    if series == 0 {
        return None;
    }
    let model_id = if u32::from(series) < NATIVE_ARMOR_SERIES_COUNT {
        let row = table_row(15, super::tables::ARMOR_SERIES_FNS.stride, series)?;
        unsafe { read(row, 16) }
    } else {
        super::is_registered_armor_series(u32::from(series))?
    };
    Some(EquipmentView::Armor {
        part,
        series,
        model_id,
        level: record_level(record),
    })
}

fn amulet_view(record: u32) -> Option<EquipmentView> {
    if unsafe { read::<u8>(record, 4) } & 31 != 6 {
        return None;
    }
    let id = unsafe { read::<u16>(record, 6) };
    let tier = u8::try_from(id).ok()?;
    if u32::from(tier) >= NATIVE_AMULET_TIER_COUNT && !super::has_amulet_tier(u32::from(tier)) {
        return None;
    }
    Some(EquipmentView::Amulet { tier })
}

unsafe fn record_view(record: u32) -> Option<EquipmentView> {
    if record == 0 {
        return None;
    }
    let category = unsafe { read::<u8>(record, 4) } & 31;
    match category {
        1..=5 => armor_view(
            record,
            ArmorPart::from_table_index(usize::from(category - 1))?,
            Loadout::Actual,
        ),
        6 => amulet_view(record),
        _ => unsafe { weapons::record(record, category) },
    }
}

pub(super) type Key = (u8, u8, u16);

fn keys(target: EquipmentTarget) -> impl Iterator<Item = Key> {
    let series = (target.kind == EquipmentTargetKind::ArmorPart && target.sub_kind <= 4)
        .then_some((target.kind as u8, 0xff, target.id));
    core::iter::once(target.key()).chain(series)
}

#[derive(Clone, Copy)]
pub(super) enum Loadout {
    Actual,
    Displayed,
}

unsafe fn actor_slot(actor: u32, slot: EquipmentSlot, mode: Loadout) -> Option<EquipmentView> {
    if actor == 0 || unsafe { read::<u8>(actor, 5068) } & 8 != 0 {
        return None;
    }
    let equip = unsafe { read::<u32>(actor, 5060) };
    let record = equip + 24 + 44 * slot.index() as u32;
    match slot {
        EquipmentSlot::Weapon => unsafe {
            weapons::actor(actor, equip, matches!(mode, Loadout::Displayed))
        },
        _ if equip == 0 => None,
        EquipmentSlot::Armor(part) => armor_view(record, part, mode),
        EquipmentSlot::Amulet => amulet_view(record),
    }
}

pub(super) unsafe fn displayed_armor(actor: u32, part: ArmorPart) -> Option<EquipmentTarget> {
    unsafe { actor_slot(actor, EquipmentSlot::Armor(part), Loadout::Displayed) }?.target()
}

pub(super) unsafe fn displayed_weapon(actor: u32) -> Option<(EquipmentTarget, u16)> {
    let view = unsafe { actor_slot(actor, EquipmentSlot::Weapon, Loadout::Displayed) }?;
    let EquipmentView::Weapon { class, .. } = view else {
        return None;
    };
    Some((view.target()?, class))
}

pub(super) unsafe fn weapon_level(actor: u32, target: EquipmentTarget) -> Option<u16> {
    let view = unsafe { actor_slot(actor, EquipmentSlot::Weapon, Loadout::Displayed) }?;
    let EquipmentView::Weapon { level, .. } = view else {
        return None;
    };
    (view.target()?.key() == target.key()).then_some(level)
}

fn loadout(mut resolve: impl FnMut(EquipmentSlot) -> Option<EquipmentView>) -> Vec<Key> {
    let mut result = Vec::with_capacity(11);
    for slot in EquipmentSlot::ALL {
        if let Some(target) = resolve(slot).and_then(EquipmentView::target) {
            for key in keys(target) {
                // A series-wide binding runs once, even with several matching parts.
                if !result.contains(&key) {
                    result.push(key);
                }
            }
        }
    }
    result
}

pub(super) unsafe fn actor_keys(actor: u32, mode: Loadout) -> Vec<Key> {
    loadout(|slot| unsafe { actor_slot(actor, slot, mode) })
}

pub(super) unsafe fn calc_keys(calc: u32) -> Vec<Key> {
    if calc == 0 || unsafe { read::<u32>(calc, 328) } == 15 {
        return Vec::new();
    }
    loadout(|slot| {
        let record = calc + 20 + 44 * slot.index() as u32;
        match slot {
            EquipmentSlot::Armor(part) => armor_view(record, part, Loadout::Actual),
            EquipmentSlot::Weapon => unsafe { record_view(record) },
            EquipmentSlot::Amulet => amulet_view(record),
        }
    })
}

pub(super) unsafe fn record_keys(record: u32) -> impl Iterator<Item = Key> {
    unsafe { record_view(record) }
        .and_then(EquipmentView::target)
        .into_iter()
        .flat_map(keys)
}

unsafe fn output<T>(out: *mut T, get: impl FnOnce() -> Option<T>) -> bool {
    if !on_game_thread() || out.is_null() {
        return false;
    }
    let Some(result) = get() else {
        return false;
    };
    unsafe { out.write(result) };
    true
}

unsafe extern "C" fn api_slot(
    actor: u32,
    slot: EquipmentSlot,
    displayed: bool,
    out: *mut EquipmentView,
) -> bool {
    let mode = if displayed {
        Loadout::Displayed
    } else {
        Loadout::Actual
    };
    unsafe { output(out, || actor_slot(actor, slot, mode)) }
}

unsafe extern "C" fn api_record(record: u32, out: *mut EquipmentView) -> bool {
    unsafe { output(out, || record_view(record)) }
}

pub(super) const fn service(
    native: &'static native::Service,
    armor: &'static armor::Service,
    amulets: &'static amulet::Service,
) -> equipment::ServiceV1 {
    equipment::ServiceV1 {
        weapons: weapons::service(native),
        armor,
        amulets,
        slot: api_slot,
        record: api_record,
        effects: bindings::service(),
        traits: bindings::service(),
        bind_state_provider: crate::weapon::model::bind_state_provider,
    }
}

pub(super) fn install(service: &'static equipment::ServiceV1) {
    effects::builtin::register_all();
    traits::builtin::register_all();
    unsafe { equipment::publish(service) };
}
