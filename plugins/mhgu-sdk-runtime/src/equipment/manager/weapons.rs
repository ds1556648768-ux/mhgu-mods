//! GU class rows and global weapon definitions share one display and binding path.
use super::{TargetReadiness, output, table_row};
use crate::{
    equipment as data,
    gu::read,
    weapon::{inventory, model, records},
};
use mhgu_sdk::{
    equipment::{EquipmentTarget, EquipmentTargetKind, EquipmentView},
    weapon::{
        EquipmentId, EquippedWeapon, WeaponEquipment, WeaponKind, catalogue,
        native::{self, is_valid_extended_index, native_weapon_count},
    },
};

pub(in crate::equipment) fn row(kind: WeaponKind, id: u16) -> EquipmentTarget {
    EquipmentTarget::for_weapon(u16::from(kind.gu_id()), id, 0)
}

fn registered(w: inventory::RegisteredEquipment) -> EquipmentTarget {
    EquipmentTarget::for_weapon(
        w.equipment.weapon.get(),
        w.equipment.id.get(),
        w.native.map_or(0, |n| n.current_model_id()),
    )
}

pub(super) fn target(id: EquipmentId) -> Option<EquipmentTarget> {
    inventory::definition(id.get()).map(registered)
}

// A caller may hold only an EquipmentId. Resolve it before both registration
// and lookup, so either spelling identifies exactly one set of bindings.
pub(super) fn canonical(target: EquipmentTarget) -> EquipmentTarget {
    if target.kind == EquipmentTargetKind::ExtendedWeapon {
        inventory::definition(target.id).map_or(target, registered)
    } else {
        target
    }
}

pub(super) fn check(target: EquipmentTarget) -> TargetReadiness {
    use TargetReadiness::*;
    let mut target = target;
    if EquipmentId::is_custom(target.id) {
        let Some(w) = inventory::definition(target.id) else {
            return Rejected(3);
        };
        let resolved = registered(w);
        if target.kind == EquipmentTargetKind::NativeWeapon && target.key() != resolved.key() {
            return Rejected(2);
        }
        if w.native.is_some_and(|n| !n.model_assigned()) {
            return Wait;
        }
        return Ready(resolved);
    }
    if target.kind != EquipmentTargetKind::NativeWeapon {
        return Rejected(2);
    }
    let kind = target.sub_kind;
    if WeaponKind::from_gu(kind).is_none_or(|wk| !is_valid_extended_index(wk, target.id)) {
        return Rejected(2);
    }
    if let Some(model_id) = data::is_registered_native_weapon(kind, target.id) {
        target.model_id = model_id;
        Ready(target)
    } else if data::native_weapon_table_loaded(kind) {
        Rejected(2)
    } else if data::has_pending_native_weapon(kind, target.id) {
        Wait
    } else {
        Rejected(3)
    }
}

// Low rows require the class from a record. Never interpret an untracked
// full-width save field as the ID of a registered instance.
fn table(kind: u8, record: u32) -> Option<EquipmentView> {
    let kind = WeaponKind::from_gu(kind)?;
    let id = unsafe { read::<u16>(record, 6) };
    if id == 0 && unsafe { read::<u8>(record, 4) } & 31 == 0 {
        return None;
    }
    let model_id = if id < native_weapon_count(kind) {
        let desc = data::tables::weapon_table(kind)?;
        let base = table_row(20 + desc.s_equip_slot as u32, desc.base_fns.stride, id)?;
        unsafe { read(base, 8) }
    } else {
        data::is_registered_native_weapon(kind.gu_id(), id)?
    };
    Some(EquipmentView::Weapon {
        class: u16::from(kind.gu_id()),
        id,
        model_id,
        level: super::record_level(record),
    })
}

fn view(display: records::DisplayEquipment) -> EquipmentView {
    let w = display.definition;
    EquipmentView::Weapon {
        class: w.equipment.weapon.get(),
        id: w.equipment.id.get(),
        model_id: w.native.map_or(0, |n| n.current_model_id()),
        level: display.upgrade + 1,
    }
}

pub(super) unsafe fn actor(actor: u32, equip: u32, displayed: bool) -> Option<EquipmentView> {
    if displayed && let Some(w) = unsafe { model::active_display(actor) } {
        return Some(view(w));
    }
    if equip == 0 {
        return None;
    }
    if !displayed && let Some(w) = unsafe { records::for_record(equip + 24) } {
        return Some(view(w));
    }
    table(unsafe { read(equip, 1236) }, equip + 24)
}

pub(super) unsafe fn record(record: u32, category: u8) -> Option<EquipmentView> {
    if let Some(w) = unsafe { records::for_record(record) } {
        return Some(view(w));
    }
    (7..=21)
        .contains(&category)
        .then(|| table(category - 7, record))
        .flatten()
}

pub(in crate::equipment) fn set_special_skill(target: EquipmentTarget, value: u8) {
    if target.kind == EquipmentTargetKind::NativeWeapon {
        data::set_native_weapon_special_skill(target.sub_kind, target.id, value);
    }
}

pub(in crate::equipment) unsafe fn effective_kind(actor: u32) -> u8 {
    let equip = unsafe { inventory::actor_equipment(actor) };
    if equip == 0 {
        return 0;
    }
    let raw = unsafe { read(equip, 1236) };
    unsafe { model::active_display(actor).or_else(|| records::for_record(equip + 24)) }
        .map_or(raw, |w| w.effective_kind(raw))
}

pub(in crate::equipment) unsafe fn calc_kind(calc: u32) -> u8 {
    let raw = unsafe { read::<u32>(calc, 328) as u8 };
    unsafe { records::for_record(calc + 20) }.map_or(raw, |w| w.effective_kind(raw))
}

/// GU archive request 38 uses the class and the sound request number, not a
/// weapon ID. Only a class with a GU sound directory can supply that route.
pub(in crate::equipment) fn sound_request(
    target: EquipmentTarget,
    number: u16,
) -> Option<(u32, u32, u32)> {
    (target.kind == EquipmentTargetKind::NativeWeapon && number >= 200).then_some((
        38,
        u32::from(target.sub_kind),
        u32::from(number),
    ))
}

extern "C" fn api_definition(id: u16) -> *const WeaponEquipment<EquippedWeapon> {
    inventory::definition(id).map_or(core::ptr::null(), |w| w.equipment)
}

unsafe extern "C" fn api_weapon(id: u16, out: *mut EquipmentTarget) -> bool {
    unsafe { output(out, || target(EquipmentId::new(id)?)) }
}

pub(super) const fn service(native: &'static native::Service) -> catalogue::Service {
    catalogue::Service {
        inventory: &inventory::API,
        native,
        definition: api_definition,
        target: api_weapon,
    }
}
