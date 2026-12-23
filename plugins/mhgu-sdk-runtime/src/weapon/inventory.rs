//! Shared equipment catalogue, ownership and current weapon selection.
use super::{
    gu, local_hunter, profile,
    style::{Entry, register_entry, registered_entries},
};
use crate::save::{CHARACTER, OwnedWeapon};
use crate::equipment::{fallback, grid, inventory::{Instance, Inventory, StoredWeapon}};
use alloc::collections::BTreeMap;
use core::ffi::{CStr, c_char};
use mhgu_sdk::sync::Shared;
use alloc::boxed::Box;
use mhgu_sdk::weapon::{
    EquipmentId, EquipmentLevel, EquipmentModel, EquippedWeapon, Weapon, WeaponEquipment, WeaponId, WeaponInstance,
    registry,
    style::{Style, part_motion::{Offhand, OffhandTemplate}},
};

unsafe extern "C" fn register(
    weapon: *const Weapon,
    style: *const Style,
    weapon_name: *const c_char,
    name: *const c_char,
    details: *const c_char,
) -> u32 {
    let (Some(&weapon), Some(style)) = (unsafe { weapon.as_ref() }, unsafe { style.as_ref() })
    else {
        return 1;
    };
    if style.weapon != weapon.id.style_key()
        || !WeaponId::is_custom(weapon.id.get())
        || name.is_null()
        || weapon_name.is_null()
    {
        return 1;
    }
    let rc = unsafe {
        register_entry(
            style,
            Some((weapon, CStr::from_ptr(weapon_name))),
            name,
            details,
        )
    };
    if rc == 0 {
        crate::equipment::on_custom_weapon_registered(weapon.id);
    }
    rc
}

pub(crate) fn is_weapon_type_registered(id: WeaponId) -> bool {
    weapon_type(id.get()).is_some()
}

pub(super) fn weapon_type(id: u16) -> Option<(&'static Entry, Weapon)> {
    registered_entries().find_map(|entry| {
        let kind = entry.kind?;
        (kind.id.get() == id).then_some((entry, kind))
    })
}

#[derive(Clone, Copy)]
pub(crate) struct Presentation {
    pub ranged: bool,
    pub icon: u8,
}

#[derive(Clone, Copy)]
pub(crate) struct RegisteredEquipment {
    pub entry: Option<&'static Entry>,
    pub equipment: &'static WeaponEquipment<EquippedWeapon>,
    // WPN9 exposes only independent definitions, whose ABI requires a WeaponId.
    pub custom: Option<&'static WeaponEquipment>,
    pub native: Option<&'static crate::equipment::wide::Native>,
    pub kind: Presentation,
    pub levels: &'static [EquipmentLevel],
    pub sharpness: &'static [Option<[u16; 7]>],
    pub name: &'static CStr,
    pub details: &'static CStr,
    pub model: Option<mhgu_sdk::weapon::EquipmentModel>,
    pub offhand: Option<&'static mhgu_sdk::weapon::style::part_motion::Offhand>,
}

pub(crate) static EQUIPMENT: Shared<BTreeMap<u16, RegisteredEquipment>> = Shared::new(BTreeMap::new());
static OFFHAND_TEMPLATES: Shared<BTreeMap<u16, &'static OffhandTemplate>> =
    Shared::new(BTreeMap::new());
static OFFHAND_MODELS: Shared<BTreeMap<u16, (u16, &'static CStr)>> = Shared::new(BTreeMap::new());

pub(crate) fn register_equipment_parsed(
    equipment: &'static WeaponEquipment,
    levels: &'static [EquipmentLevel],
    name: &'static CStr,
    details: &'static CStr,
    model: Option<EquipmentModel>,
    sharpness: &'static [Option<[u16; 7]>],
) -> u32 {
    let archive = model.map_or(core::ptr::null(), |m| m.archive.as_ptr());
    let mesh = model.map_or(core::ptr::null(), |m| m.model.as_ptr());
    unsafe {
        register_with_curves(
            equipment,
            levels.as_ptr(),
            levels.len() as u32,
            name.as_ptr(),
            details.as_ptr(),
            archive,
            mesh,
            sharpness,
        )
    }
}

unsafe extern "C" fn register_equipment(
    raw: *const WeaponEquipment,
    levels: *const EquipmentLevel,
    count: u32,
    name: *const c_char,
    details: *const c_char,
    archive: *const c_char,
    mesh: *const c_char,
) -> u32 {
    unsafe { register_with_curves(raw, levels, count, name, details, archive, mesh, &[]) }
}

unsafe fn register_with_curves(
    raw: *const WeaponEquipment,
    levels: *const EquipmentLevel,
    count: u32,
    name: *const c_char,
    details: *const c_char,
    archive: *const c_char,
    mesh: *const c_char,
    sharpness: &'static [Option<[u16; 7]>],
) -> u32 {
    let Some(equipment) = (unsafe { raw.as_ref() }) else {
        return 1;
    };
    if !WeaponId::is_custom(equipment.weapon.get()) {
        return 1;
    }
    let Some((entry, kind)) = weapon_type(equipment.weapon.get()) else {
        return 1;
    };
    if !EquipmentId::is_custom(equipment.id.get()) || name.is_null() || details.is_null() {
        return 1;
    }
    if !(1..=255).contains(&count)
        || levels.is_null()
        || !(1..=11).contains(&equipment.rarity)
        || equipment.price > mhgu_sdk::weapon::trade::MAX_ZENNY
        || equipment.price_change_level == 1
        || u32::from(equipment.limit_level) >= count
        || equipment.elements.iter().any(|e| e.id() > 9)
    {
        return 1;
    }
    let levels = unsafe { core::slice::from_raw_parts(levels, count as usize) };
    if levels.iter().any(|row| {
        row.attack < 0
            || row.sharpness_type >= 164
            || row.sharpness_level > 12
            || row.slots > 3
            || !(-100..=100).contains(&row.affinity)
            || row
                .element_values
                .iter()
                .zip(equipment.elements)
                .any(|(&v, kind)| v < 0 || kind.id() == 0 && v != 0)
    }) {
        return 1;
    }
    let model = match (archive.is_null(), mesh.is_null()) {
        (true, true) => None,
        (false, false) => {
            let archive = unsafe { CStr::from_ptr(archive) };
            let model = unsafe { CStr::from_ptr(mesh) };
            if [archive, model]
                .iter()
                .any(|path| !(1..64).contains(&path.to_bytes().len()))
            {
                return 1;
            }
            Some(mhgu_sdk::weapon::EquipmentModel { archive, model })
        }
        _ => return 1,
    };
    if crate::equipment::scanner::pending_id(equipment.id.get()) {
        return 2;
    }
    let result = EQUIPMENT.with(|models| match models.entry(equipment.id.get()) {
        alloc::collections::btree_map::Entry::Vacant(slot) => {
            slot.insert(RegisteredEquipment {
                entry: Some(entry),
                equipment: Box::leak(Box::new(WeaponEquipment {
                    weapon: EquippedWeapon::Custom(equipment.weapon),
                    id: equipment.id,
                    rarity: equipment.rarity,
                    elements: equipment.elements,
                    special_skill: equipment.special_skill,
                    sound_material: equipment.sound_material,
                    sound_request: equipment.sound_request,
                    price: equipment.price,
                    price_change_level: equipment.price_change_level,
                    limit_level: equipment.limit_level,
                })),
                custom: Some(equipment),
                native: None,
                kind: Presentation { ranged: kind.ranged, icon: kind.icon },
                levels,
                sharpness,
                model,
                offhand: None,
                name: unsafe { CStr::from_ptr(name) },
                details: unsafe { CStr::from_ptr(details) },
            });
            0
        }
        _ => 2,
    });
    if result == 0 {
        crate::equipment::on_equipment_registered(equipment.weapon);
    }
    result
}

pub(super) extern "C" fn bind_offhand(id: u16, part: &'static Offhand) -> bool {
    EQUIPMENT.with(|rows| {
        let Some(row) = rows.get_mut(&id) else { return false };
        if row.model.is_none() || !(1..64).contains(&part.model.to_bytes().len())
            || !(1..=8).contains(&part.motions.banks.len()) {
            return false;
        }
        row.offhand = Some(part);
        true
    })
}

pub(crate) fn bind_offhand_model(
    id: EquipmentId,
    weapon: WeaponId,
    model: &'static CStr,
) -> bool {
    if !(1..64).contains(&model.to_bytes().len()) {
        return false;
    }
    OFFHAND_MODELS.with(|m| {
        m.insert(id.get(), (weapon.get(), model));
    });
    let tpl = OFFHAND_TEMPLATES.with(|t| t.get(&weapon.get()).copied());
    if let Some(tpl) = tpl {
        let offhand: &'static Offhand = Box::leak(Box::new(Offhand {
            model,
            motions: tpl.motions,
            overlay: tpl.overlay,
        }));
        return bind_offhand(id.get(), offhand);
    }
    true
}

pub(super) extern "C" fn bind_offhand_template(
    weapon_id: u16,
    template: &'static OffhandTemplate,
) -> bool {
    if !WeaponId::is_custom(weapon_id)
        || !(1..=8).contains(&template.motions.banks.len())
        || template
            .motions
            .banks
            .iter()
            .any(|p| !(1..64).contains(&p.to_bytes().len()))
    {
        return false;
    }
    OFFHAND_TEMPLATES.with(|t| {
        t.insert(weapon_id, template);
    });
    let matching: alloc::vec::Vec<(u16, &'static CStr)> = OFFHAND_MODELS.with(|m| {
        m.iter()
            .filter_map(|(&eq_id, &(wid, model))| (wid == weapon_id).then_some((eq_id, model)))
            .collect()
    });
    for (eq_id, model) in matching {
        let already = EQUIPMENT.with(|rows| rows.get(&eq_id).is_some_and(|r| r.offhand.is_some()));
        if !already {
            let offhand: &'static Offhand = Box::leak(Box::new(Offhand {
                model,
                motions: template.motions,
                overlay: template.overlay,
            }));
            bind_offhand(eq_id, offhand);
        }
    }
    true
}

pub(crate) fn is_model_archive(path: &CStr) -> bool {
    EQUIPMENT.with(|rows| {
        rows.values()
            .any(|r| r.model.is_some_and(|model| model.archive == path))
    })
}
impl RegisteredEquipment {
    pub fn part_model(self, index: usize) -> Option<mhgu_sdk::weapon::EquipmentModel> {
        let primary = self.model?;
        match index {
            0 => Some(primary),
            1 => Some(mhgu_sdk::weapon::EquipmentModel { model: self.native.and_then(|n| n.offhand).or_else(|| self.offhand.map(|o| o.model))?, ..primary }),
            _ => None,
        }
    }

    pub fn at_upgrade(mut self, upgrade: u16) -> Self {
        let Some(n) = self.native else { return self };
        let level = usize::from(upgrade) + 1;
        if level >= self.levels.len() - usize::from(self.equipment.limit_level) {
            self.name = n.final_text[0].unwrap_or(self.name);
            self.details = n.final_text[1].unwrap_or(self.details);
        }
        if level == self.levels.len() && self.equipment.limit_level != 0 {
            self.name = n.limit_text[0].unwrap_or(self.name);
            self.details = n.limit_text[1].unwrap_or(self.details);
        }
        self
    }

    pub fn max_upgrade(self) -> u16 {
        self.levels.len() as u16 - 1
    }
}
extern "C" fn base(id: u16) -> *const WeaponEquipment {
    EQUIPMENT.with(|m| m.get(&id).and_then(|r| r.custom).map_or(core::ptr::null(), core::ptr::from_ref))
}
extern "C" fn level(id: u16, upgrade: u16) -> *const EquipmentLevel {
    EQUIPMENT.with(|m| {
        m.get(&id)
            .and_then(|r| r.levels.get(usize::from(upgrade)))
            .map_or(core::ptr::null(), core::ptr::from_ref)
    })
}

extern "C" fn model_path(equipment: u16, archive: bool) -> *const c_char {
    EQUIPMENT
        .with(|m| m.get(&equipment).and_then(|record| record.model))
        .map_or(core::ptr::null(), |resource| {
            if archive {
                resource.archive.as_ptr()
            } else {
                resource.model.as_ptr()
            }
        })
}

pub(crate) fn is_equipment_registered(id: u16) -> bool {
    definition(id).is_some()
}

pub(crate) fn is_ranged_equipment(id: u16) -> Option<bool> {
    definition(id).map(|reg| reg.kind.ranged)
}

pub(crate) fn definition(id: u16) -> Option<RegisteredEquipment> {
    EQUIPMENT.with(|m| m.get(&id).copied())
}

extern "C" fn grant(weapon: u16) -> u32 {
    if definition(weapon).is_none() || !crate::save::character_loaded() {
        return 0;
    }
    CHARACTER.with(|prefs| insert(&mut prefs.equipment_box, weapon).unwrap_or(0))
}

pub(super) fn next_id(inventory: &Inventory) -> Option<u32> {
    (inventory.next_id < u32::MAX && inventory.remaining(grid::reserve::occupied()) != 0)
        .then_some(inventory.next_id)
}

pub(super) fn insert(inventory: &mut Inventory, weapon: u16) -> Option<u32> {
    next_id(inventory)?;
    inventory.issue(Instance::Weapon(StoredWeapon {
        equipment: weapon,
        upgrade: 0,
        decorations: [0; 3],
    }))
}

extern "C" fn upgrade(id: u32) -> bool {
    let upgraded = CHARACTER.with(|prefs| {
        let Some(item) = prefs.equipment_box.weapon_mut(id) else {
            return false;
        };
        let Some(kind) = definition(item.equipment) else {
            return false;
        };
        if item.upgrade >= kind.max_upgrade() {
            return false;
        }
        item.upgrade += 1;
        true
    });
    if upgraded {
        notify_equipped_upgrade(id, false);
    }
    upgraded
}

pub(super) fn notify_equipped_upgrade(id: u32, derived: bool) {
    if CHARACTER.with(|prefs| prefs.equipment_box.equipped == Some(id)) {
        if derived {
            unsafe {
                let actor = local_hunter();
                let eq = actor_equipment(actor);
                if eq != 0 && (7..=21).contains(&(read::<u16>(eq + 28) & 31)) {
                    super::model::refresh_weapon(actor, eq + 24);
                }
                super::decorations::refresh();
            }
        }
        profile::selection_changed();
    }
}

fn owned(id: u32, item: OwnedWeapon) -> Option<(WeaponInstance, RegisteredEquipment)> {
    let kind = definition(item.equipment)?;
    let upgrade = item.upgrade.min(kind.max_upgrade());
    Some((
        WeaponInstance {
            id,
            equipment: kind.equipment.id,
            upgrade,
        },
        kind.at_upgrade(upgrade),
    ))
}

pub(crate) fn owned_equipment(id: u32) -> Option<(WeaponInstance, RegisteredEquipment)> {
    let item = CHARACTER.with(|prefs| prefs.equipment_box.weapon(id).copied().map(Into::into))?;
    owned(id, item)
}

pub(crate) fn inventory() -> alloc::vec::Vec<(WeaponInstance, RegisteredEquipment)> {
    CHARACTER.with(|prefs| {
        prefs
            .equipment_box
            .weapons()
            .filter_map(|(id, &item)| owned(id, item.into()))
            .collect()
    })
}

pub(crate) fn select(id: Option<u32>) -> bool {
    let previous = super::style::arts::capture();
    if !set_selection(id) {
        return false;
    }
    super::style::arts::switched(previous);
    true
}

// My Sets supply their own arts. Native equip resolves the new weapon type
// only after GU has installed the record.
pub(crate) fn set_selection(id: Option<u32>) -> bool {
    let kind = id.and_then(owned_equipment).map(|(_, entry)| entry.kind);
    let fallback_equipment = if let Some(id) = id && kind.is_none() {
        let Some(eq) = hunter_equipment().filter(|_| fallback::missing_instance(id)) else {
            return false;
        };
        Some(eq)
    } else {
        None
    };
    let previous = CHARACTER.with(|prefs| core::mem::replace(&mut prefs.equipment_box.equipped, id));
    if let Some(equipment) = fallback_equipment {
        fallback::equip_sdk(equipment);
        profile::selection_changed();
    } else if previous != id {
        // 26E964 uses 2861C4 to schedule GU's live equipment-part refresh.
        unsafe {
            if let (Some(kind), Some(equipment)) = (kind, hunter_equipment()) {
                if previous.is_some_and(fallback::missing_instance) {
                    grid::physical_call(|| fallback::restore_carrier(equipment));
                }
                check_armor(equipment, kind.ranged, true);
            }
            let actor = local_hunter();
            let eq = actor_equipment(actor);
            if eq != 0 && (7..=21).contains(&(read::<u16>(eq + 28) & 31)) {
                super::model::refresh_weapon(actor, eq + 24);
            }
            super::style::validate_arts(actor, eq);
            super::decorations::refresh();
        }
        profile::selection_changed();
    }
    true
}

static CHECKING_ARMOR: Shared<bool> = Shared::new(false);

// 26EE54 only reads the incoming weapon category at record +4. GU clears
// incompatible armor via its usual slot setter and leaves the box rows intact.
pub(crate) unsafe fn check_armor(equipment: u32, ranged: bool, refresh: bool) {
    let weapon = [0u32, if ranged { 17 } else { 7 }];
    let prev = CHECKING_ARMOR.with(|active| core::mem::replace(active, true));
    unsafe { gu!(0x26ee54, equipment, weapon.as_ptr() as u32, u32::from(refresh)) };
    CHECKING_ARMOR.with(|active| *active = prev);
}

// Rebuilding or reapplying equipment (e.g. entering the hub, returning from a
// quest, closing the box, sorting, or editing decorations) re-runs 26EE54 with
// the underlying native weapon record. Project the active custom weapon's
// blademaster/gunner class so a native ranged carrier never strips melee armor.
#[forge::hook(offset = 0x26ee54)]
unsafe fn check_armor_compatibility(equipment: u32, record: u32, refresh: u32) -> u32 {
    if !CHECKING_ARMOR.with(|active| *active)
        && equipment != 0
        && record != 0
        && (7..=21).contains(&(unsafe { read::<u16>(record + 4) } & 0x1f))
        && let Some(weapon) = unsafe {
            crate::weapon::records::display(equipment)
                .or_else(|| crate::weapon::records::for_record(record))
        }
    {
        let projected = [0u32, if weapon.definition.kind.ranged { 17 } else { 7 }];
        return original!(equipment, projected.as_ptr() as u32, refresh);
    }
    original!(equipment, record, refresh)
}

unsafe fn read<T: Copy>(addr: u32) -> T {
    unsafe { (addr as *const T).read_unaligned() }
}

fn manager() -> u32 {
    unsafe { read(forge::mem::text_addr() + 0x1885b58) }
}

pub(crate) unsafe fn current_equipment() -> u32 {
    unsafe {
        let manager = manager();
        if manager != 0 {
            let current: unsafe extern "C" fn(u32) -> u32 =
                core::mem::transmute(forge::mem::text_addr() + 0x275a30);
            return current(manager);
        }
        0
    }
}

pub(crate) unsafe fn actor_equipment(actor: u32) -> u32 {
    if actor == 0 {
        0
    } else {
        unsafe { read(actor + 5060) }
    }
}

pub(crate) unsafe fn local_equipment() -> u32 {
    let equipment = unsafe { actor_equipment(local_hunter()) };
    if equipment != 0 {
        equipment
    } else {
        unsafe { current_equipment() }
    }
}

pub(crate) fn hunter_equipment() -> Option<u32> {
    let manager = manager();
    // The manager selects separate equipment for Prowlers.
    (manager != 0 && unsafe { read::<u8>(manager + 40028) } == 0).then_some(manager + 124)
}

pub(super) unsafe fn is_native_local(equipment: u32) -> bool {
    hunter_equipment() == Some(equipment)
}

pub(super) unsafe fn is_local_room(equipment: u32) -> bool {
    if hunter_equipment().is_none() {
        return false;
    }
    let mgr = manager();
    let session: u32 = unsafe { read(forge::mem::text_addr() + 0x188ca48) };
    if mgr == 0 || session == 0 {
        return false;
    }
    let slot = unsafe { gu!(0x3f8398, session) };
    slot < 4 && equipment == mgr + 7004 + 1376 * slot
}

// The box and My Sets also need the instance when its definition is absent.
pub(crate) fn selection() -> Option<u32> {
    CHARACTER.with(|prefs| prefs.equipment_box.equipped)
}

pub(crate) fn selected() -> Option<(WeaponInstance, &'static Entry)> {
    let (item, definition) = selected_item()?;
    Some((item, definition.entry?))
}

pub(crate) fn selected_native() -> Option<u8> {
    Some(selected_item()?.1.native?.kind)
}

pub(crate) fn selected_item() -> Option<(WeaponInstance, RegisteredEquipment)> {
    hunter_equipment()?;
    owned_equipment(selection()?)
}

/// Temporarily project the local hunter's native weapon kind (`cEquip + 1236`)
/// to match the active custom weapon's blademaster/gunner class for GU queries
/// that inspect the native field directly.
pub(crate) unsafe fn with_effective_weapon_kind<T>(f: impl FnOnce() -> T) -> T {
    let Some((_, definition)) = selected_item() else {
        return f();
    };
    let kind = definition.kind;
    let equipment = unsafe { current_equipment() };
    if equipment == 0 {
        return f();
    }
    let projected = definition.native.map_or(if kind.ranged { 10 } else { 0 }, |n| n.kind);
    unsafe { with_weapon_kind(equipment, projected, f) }
}

/// Only the owning cEquip is relevant for a part callback (including previews).
pub(super) unsafe fn with_weapon_kind<T>(equipment: u32, projected: u8, f: impl FnOnce() -> T) -> T {
    let native_kind = unsafe { read::<u8>(equipment + 1236) };
    if native_kind == projected {
        return f();
    }
    unsafe { super::set(equipment, 1236, projected) };
    let result = f();
    unsafe { super::set(equipment, 1236, native_kind) };
    result
}

extern "C" fn equipped() -> u32 {
    unsafe {
        let equipment = local_equipment();
        if equipment == 0 {
            return u32::MAX;
        }
        if let Some((_, definition)) = selected_item() {
            return definition.entry.map_or(u32::from(definition.equipment.weapon.get()), |e| e.style.weapon);
        }
        profile::equipment_weapon(equipment)
    }
}

unsafe extern "C" fn instance(id: u32, out: *mut WeaponInstance) -> bool {
    let item = if id == 0 {
        selected_item().map(|(item, _)| item)
    } else {
        CHARACTER
            .with(|prefs| prefs.equipment_box.weapon(id).copied().map(Into::into))
            .and_then(|item| owned(id, item))
            .map(|(item, _)| item)
    };
    if let (Some(item), Some(out)) = (item, unsafe { out.as_mut() }) {
        *out = item;
        true
    } else {
        false
    }
}

pub(super) fn install(base: u32) {
    static API: registry::Service = registry::Service {
        register,
        register_equipment,
        model_path,
        register_icon: super::icon::register,
        base: self::base,
        level,
        equipped,
        grant,
        upgrade,
        instance,
    };
    unsafe { registry::publish(&API) };
    forge::install_hook!(base, check_armor_compatibility);
}
