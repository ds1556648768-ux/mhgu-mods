//! Project SDK-owned instances into GU's phase 7 equipment upgrade controller.
use super::super::{
    Blocked, CANDIDATES, CONTRIBUTIONS, Derivation, MAX_CANDIDATES, MAX_CONTRIBUTIONS, Offer,
    available, balance, decoration_overflow, derivation_offer, derivation_zenny, derivations,
    item_record, spend_checked, upgrade_offer, valid_recipe, wallet,
};
use super::{ACCEPT, BACK, global, inventory, native, put, read};
use crate::equipment::{grid, inventory::WeaponParameters};
use crate::save::CHARACTER;
use crate::weapon::{customization, icon, menu::details as display, model, records::DisplayEquipment};
use alloc::{format, vec::Vec};
use core::ffi::CStr;
use mhgu_sdk::{
    sync::Shared,
    weapon::{
        WeaponInstance,
        trade::{MAX_ZENNY, Material, Recipe},
    },
};

// Snapshot the actual rows supplied to GU, not the current rows at debit.
struct Preview {
    owner: u32,
    item: WeaponInstance,
    rows: Vec<UpgradeRow>,
    start: usize,
}
static PREVIEW: Shared<Option<Preview>> = Shared::new(None);

pub(super) fn selection(owner: u32) -> Option<WeaponInstance> {
    let item = grid::smith_instance(owner, None)?;
    // In the glaive submenu GU builds its own growth/evolution
    // recipes. Row zero still upgrades the weapon itself.
    if unsafe { read::<u16>(owner + 92) == 20 && read::<u8>(owner + 74) != 0 }
        && inventory::definition(item.equipment.get())?
            .native
            .is_some_and(|n| n.kind == 13)
    {
        return None;
    }
    Some(item)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum UpgradeRow {
    LevelUp(Offer),
    GunPart(GunPart),
    Custom(CustomPart),
    Derive {
        derivation: Derivation,
        offer: Offer,
        unlocked: bool,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct CustomPart {
    label: u32,
    zenny: u32,
    materials: [Material; 4],
    before: [u8; 8],
    after: [u8; 8],
    active: bool,
}

impl CustomPart {
    fn offers(w: DisplayEquipment) -> Vec<Self> {
        let before = w.custom_bytes();
        customization::options(w)
            .into_iter()
            .filter_map(|opt| {
                if opt.label.is_null()
                    || opt.zenny > MAX_ZENNY
                    || !valid_recipe(&Recipe {
                        materials: opt.materials,
                    })
                {
                    return None;
                }
                Some(Self {
                    label: opt.label as u32,
                    zenny: opt.zenny,
                    materials: opt.materials,
                    before,
                    after: opt.next_params,
                    active: opt.active,
                })
            })
            .collect()
    }

    fn check(self) -> Result<(), Blocked> {
        if self.active {
            return Err(Blocked::Changed);
        }
        if self.zenny != 0 && (wallet() == 0 || balance() < self.zenny) {
            return Err(Blocked::Money);
        }
        if self
            .materials
            .iter()
            .filter(|m| m.item != 0)
            .any(|m| item_record(m.item) == 0 || available(m.item) < u32::from(m.quantity))
        {
            return Err(Blocked::Material);
        }
        Ok(())
    }

    fn apply(self, item: WeaponInstance, debit: impl FnOnce()) -> Option<u32> {
        self.check().ok()?;
        let mats: Vec<_> = self
            .materials
            .into_iter()
            .filter(|m| m.item != 0)
            .collect();
        let next = (self.after != [0; 8]).then_some(WeaponParameters::Custom(self.after));
        let id = CHARACTER.with(|data| {
            let weapon = data.equipment_box.weapon_mut(item.id)?;
            if weapon.equipment != item.equipment.get()
                || weapon.upgrade != item.upgrade
                || weapon
                    .parameters
                    .and_then(WeaponParameters::custom)
                    .unwrap_or([0; 8])
                    != self.before
            {
                return None;
            }
            if (self.zenny != 0 || !mats.is_empty()) && !spend_checked(self.zenny, &mats, debit) {
                return None;
            }
            weapon.parameters = next;
            Some(item.id)
        })?;
        inventory::notify_equipped_upgrade(id, false);
        Some(id)
    }
}

// GU 6FFD40 and 701654: scope (0), LBG silencer/barrel (1/2),
// HBG shield/barrel (3/4). 70301C makes the two barrel options exclusive.
#[derive(Clone, Copy, PartialEq, Eq)]
struct GunPart {
    option: u32,
    before: u8,
    after: Option<WeaponParameters>,
    price: u32,
}

impl GunPart {
    fn offers(w: DisplayEquipment) -> Option<[Self; 3]> {
        let (options, alternate, params): (_, _, fn(u8) -> WeaponParameters) =
            match w.definition.native?.kind {
                4 => ([3, 4, 0], 16, WeaponParameters::HeavyBowgun),
                6 => ([1, 2, 0], 2, WeaponParameters::LightBowgun),
                _ => return None,
            };
        let before = w.parameters.map_or(0, |p| p.bytes()[0]);
        Some(options.map(|option| {
            let mask = match option {
                0 => 8,
                1 | 3 => alternate,
                _ => 4,
            };
            let flags = if mask == 8 {
                before ^ mask
            } else if before & mask != 0 {
                before & !mask
            } else {
                (before & 8) | mask
            };
            Self {
                option,
                before,
                after: (flags != 0).then_some(params(flags)),
                price: if before & mask == 0 {
                    3 * (w.definition.equipment.price / 10)
                } else {
                    10
                },
            }
        }))
    }

    fn apply(self, item: WeaponInstance) -> Option<u32> {
        let player = wallet();
        if player == 0 || balance() < self.price {
            return None;
        }
        let id = CHARACTER.with(|data| {
            let weapon = data.equipment_box.weapon_mut(item.id)?;
            if weapon.equipment != item.equipment.get()
                || weapon.upgrade != item.upgrade
                || weapon.parameters.map_or(0, |p| p.bytes()[0]) != self.before
                || !spend_checked(self.price, &[], || unsafe {
                    gu!(0x523150, player, self.price.wrapping_neg());
                })
            {
                return None;
            }
            weapon.parameters = self.after;
            Some(item.id)
        })?;
        inventory::notify_equipped_upgrade(id, true);
        Some(id)
    }
}

fn upgrade_rows(item: WeaponInstance) -> Vec<UpgradeRow> {
    let mut rows = Vec::new();
    if let Some(offer) = upgrade_offer(item) {
        rows.push(UpgradeRow::LevelUp(offer));
    }
    let valid: Vec<Derivation> = derivations(item)
        .into_iter()
        .filter(|d| inventory::definition(d.target).is_some())
        .collect();
    for &d in &valid {
        if item.upgrade >= d.min_upgrade
            && let Some(offer) = derivation_offer(item, d)
        {
            rows.push(UpgradeRow::Derive {
                derivation: d,
                offer,
                unlocked: true,
            });
        }
    }
    if let Some(w) = DisplayEquipment::owned(item) {
        if let Some(parts) = GunPart::offers(w) {
            rows.extend(parts.map(UpgradeRow::GunPart));
        } else {
            rows.extend(CustomPart::offers(w).into_iter().map(UpgradeRow::Custom));
        }
    }
    for &d in &valid {
        if item.upgrade < d.min_upgrade
            && let Some(offer) = derivation_offer(item, d)
        {
            rows.push(UpgradeRow::Derive {
                derivation: d,
                offer,
                unlocked: false,
            });
        }
    }
    rows
}

unsafe fn write_locked_label(owner: u32, slot: usize, req_lv: u16) -> u32 {
    let buf = (owner + 9810 + (slot as u32).min(9) * 64) as *mut u8;
    let messages = global(0x1899220);
    let fmt = if messages != 0 {
        let p = unsafe { gu!(0x55bc7c, messages, 14, 54) };
        if p != 0 {
            unsafe { CStr::from_ptr(p as *const core::ffi::c_char) }.to_bytes()
        } else {
            b""
        }
    } else {
        b""
    };
    // GU uses a space-padded level in e.g. chS "？？（LV%2d开放）".
    let field = fmt.iter().enumerate().find_map(|(pos, byte)| {
        if *byte != b'%' {
            return None;
        }
        match &fmt[pos + 1..] {
            [b'd' | b'u', ..] => Some((pos, 2, format!("{req_lv}"))),
            [b'2', b'd' | b'u', ..] => Some((pos, 3, format!("{req_lv:2}"))),
            _ => None,
        }
    });
    let mut out = Vec::with_capacity(64);
    if let Some((pos, size, lv_text)) = field {
        out.extend_from_slice(&fmt[..pos]);
        out.extend_from_slice(lv_text.as_bytes());
        out.extend_from_slice(&fmt[pos + size..]);
    } else {
        let title = if messages != 0 {
            unsafe { gu!(0x55bc7c, messages, 14, 51) }
        } else {
            0
        };
        if title != 0
            && unsafe { CStr::from_ptr(title as *const core::ffi::c_char) }.to_bytes()
                == "提升等级".as_bytes()
        {
            out.extend_from_slice(format!("？？（LV{req_lv:2}开放）").as_bytes());
        } else {
            out.extend_from_slice(format!("Lv.{req_lv}").as_bytes());
        }
    }
    let len = out.len().min(63);
    unsafe {
        core::ptr::copy_nonoverlapping(out.as_ptr(), buf, len);
        *buf.add(len) = 0;
    }
    buf as u32
}

unsafe fn show(owner: u32, panel: u32, shown: DisplayEquipment) {
    unsafe {
        let view = gu!(0x65cb3c, owner, panel);
        if view == 0 {
            return;
        }
        let comparing = read::<u8>(owner + 57) != 0;
        // GU 6F9B18 labels the main panel for the current comparison mode
        // and uses separate text colours on the candidate panel.
        if panel == 5 {
            put(view + 84, if comparing { 11u32 } else { 9 });
        }
        let colours = if panel == 6 && comparing {
            0x18a4180
        } else {
            0x191ea90
        };
        put(view + 176, global(colours));
        put(view + 180, global(colours + 4));
        let description = read::<u8>(owner + 8085) != 0;
        put(view + 248, if description { 5u32 } else { 1 });
        display(view, Some(shown), 0);
    }
}

#[forge::hook(offset = 0x6ff02c)]
unsafe fn box_details(
    owner: u32,
    page: u32,
    slot: u32,
    init: u32,
    mode: u32,
    compare: u32,
    other_page: u32,
    other_slot: u32,
) -> u32 {
    let Some(item) = grid::smith_instance(owner, Some(page * 100 + slot)).filter(|_| mode == 0)
    else {
        return original!(
            owner, page, slot, init, mode, compare, other_page, other_slot
        );
    };
    let mut flags = match inventory::definition(item.equipment.get())
        .and_then(|w| w.native)
        .map(|n| n.kind)
    {
        Some(4 | 6) => 4,
        Some(13) => 0x40,
        _ => 0,
    };
    if DisplayEquipment::owned(item).is_some_and(customization::has_options) {
        flags |= 4;
    }
    if let Some(offer) = upgrade_offer(item) {
        flags |= 1;
        if CHARACTER.with(|d| offer.check(&d.equipment_box).is_ok()) {
            flags |= 8;
        }
    }
    unsafe {
        // Retail 70A5FC rebuilds the branch rows read by cUIOShopSmithStreng.
        core::ptr::write_bytes((owner + 9810) as *mut u8, 0, 0x280);
        core::ptr::write_bytes((owner + 11952) as *mut u8, 0, 10 * 24);
        for branch_slot in 0..10u32 {
            put(owner + 11952 + branch_slot * 24 + 14, 0x7FFFu16);
        }
        let mut written = 0usize;
        for d in derivations(item) {
            let Some(target_entry) = inventory::definition(d.target) else {
                continue;
            };
            let Some(offer) = derivation_offer(item, d) else {
                continue;
            };
            let unlocked = item.upgrade >= d.min_upgrade;
            let craftable =
                unlocked && CHARACTER.with(|data| offer.check(&data.equipment_box).is_ok());
            let branch = owner + 11952 + written as u32 * 24;
            put(branch, icon::equipment_color(target_entry));
            put(branch + 4, u16::from(target_entry.kind.icon));
            put(branch + 6, if unlocked { 2u16 } else { 0x82u16 });
            put(branch + 8, if craftable { 1u16 } else { 2u16 });
            put(branch + 10, d.min_upgrade + 1);
            put(branch + 12, d.target);
            put(branch + 14, written as u16);
            put(branch + 16, offer.zenny);
            let label = if unlocked {
                target_entry.at_upgrade(d.target_upgrade).name.as_ptr() as u32
            } else {
                write_locked_label(owner, written, d.min_upgrade + 1)
            };
            put(branch + 20, label);
            written += 1;
            flags |= 2;
        }
        if flags == 0 {
            flags = 0x400;
        }
        put(owner + 11808, flags);
        if init != 0 {
            gu!(0x54edec, owner + 8072, 2, 2, 0);
        }
        if let Some(shown) = DisplayEquipment::owned(item) {
            show(owner, 5, shown);
        }
    }
    0
}

fn candidate(
    item: WeaponInstance,
    current: DisplayEquipment,
    index: usize,
) -> Option<DisplayEquipment> {
    match upgrade_rows(item).get(index).copied() {
        Some(UpgradeRow::GunPart(part)) => Some(DisplayEquipment {
            parameters: part.after,
            ..current
        }),
        Some(UpgradeRow::Custom(part)) => Some(DisplayEquipment {
            parameters: (part.after != [0; 8]).then_some(WeaponParameters::Custom(part.after)),
            ..current
        }),
        Some(UpgradeRow::LevelUp(_)) => DisplayEquipment::owned(WeaponInstance {
            upgrade: item.upgrade + 1,
            ..item
        }),
        Some(UpgradeRow::Derive {
            derivation: d,
            unlocked: true,
            ..
        }) => {
            let mut next = DisplayEquipment::registered(d.target, d.target_upgrade)?;
            if decoration_overflow(item, d.target, d.target_upgrade).is_none() {
                next.jewels = current.jewels;
            }
            if next.definition.native.is_some_and(|n| n.kind == 13) {
                next.parameters = current.parameters.filter(|p| p.kind() == 13);
            }
            Some(next)
        }
        Some(UpgradeRow::Derive {
            unlocked: false, ..
        }) => None,
        None => Some(current),
    }
}

unsafe fn cursor_index(owner: u32) -> usize {
    unsafe {
        let cursor = if read::<u8>(owner + 57) != 0 {
            68
        } else {
            8049
        };
        usize::from(read::<u16>(owner + 8052)) * 8 + usize::from(read::<u8>(owner + cursor))
    }
}

pub(super) unsafe fn details(owner: u32, item: WeaponInstance) -> u32 {
    let Some(current) = DisplayEquipment::owned(item) else {
        return 0;
    };
    unsafe {
        let proposed = candidate(item, current, cursor_index(owner)).unwrap_or(current);
        if read::<u8>(owner + 57) == 0 {
            show(owner, 5, proposed);
        } else {
            show(owner, 5, current);
            show(owner, 6, proposed);
        }
    }
    0
}

pub(super) unsafe fn preview(owner: u32, item: WeaponInstance) -> u32 {
    let viewer = unsafe { read::<u32>(owner + 12816) };
    if viewer == 0 {
        return 0;
    }
    let Some(current) = DisplayEquipment::owned(item) else {
        return 0;
    };
    let shown = if unsafe { read::<u8>(owner + 5) } == 25 {
        let Some(next) = candidate(item, current, unsafe { cursor_index(owner) }) else {
            model::clear_preview();
            unsafe {
                put(owner + 59, 0u8);
                gu!(0x4af894, viewer);
                gu!(0x65cbc4, owner, 24);
            }
            return 0;
        };
        next
    } else {
        current
    };
    let (category, id) = native::preview_pose(shown.definition.equipment.id.get());
    unsafe {
        let changed = model::select_trade_preview(viewer, Some(shown));
        put(viewer + 72, u32::from(category));
        put(viewer + 76, u32::from(id));
        put(viewer + 53, 0u8);
        put(viewer + 55, 0u8);
        put(viewer + 84, 0u32);
        if changed || read::<u8>(owner + 59) == 0 {
            put(owner + 59, 1u8);
            put(viewer + 60, 1u32);
            gu!(0x65cba0, owner, 24);
        }
    }
    0
}

#[forge::hook(offset = 0x6ffd40)]
unsafe fn recipes(owner: u32, page: u32, init: u32) -> u32 {
    PREVIEW.with(|p| *p = None);
    let Some(item) = selection(owner) else {
        return original!(owner, page, init);
    };
    unsafe {
        let record = owner + 10452;
        let row = owner + 11616;
        core::ptr::write_bytes(record as *mut u8, 0, 48 * 8);
        core::ptr::write_bytes(row as *mut u8, 0, 24 * 8);
        core::ptr::write_bytes((owner + 9810) as *mut u8, 0, 0x280);

        let rows = upgrade_rows(item);
        let total = rows.len().max(1);
        let start = (page as usize).saturating_mul(8);
        let messages = global(0x1899220);

        let count = if start >= rows.len() {
            put(record, 0x200u16);
            put(row + 6, 2u8);
            if let Some(entry) = inventory::definition(item.equipment.get()) {
                put(row, icon::equipment_color(entry));
                put(row + 4, u16::from(entry.kind.icon));
                put(
                    row + 20,
                    entry.at_upgrade(item.upgrade).name.as_ptr() as u32,
                );
                let msg = if messages != 0 {
                    gu!(0x55bc7c, messages, 14, 197)
                } else {
                    0
                };
                put(row + 16, msg);
            }
            1usize
        } else {
            let mut locked_slot = 0usize;
            for (idx, upgrade_row) in rows.iter().skip(start).take(8).enumerate() {
                let rec = record + idx as u32 * 48;
                let rw = row + idx as u32 * 24;
                match *upgrade_row {
                    UpgradeRow::GunPart(part) => {
                        let Some(w) = inventory::definition(item.equipment.get()) else { return 0 };
                        // Keep GU's localized text, icon, action mask and affordability flags.
                        put(owner + 100, idx as u16);
                        gu!(0x701654, owner, part.option, u32::from(item.upgrade),
                            icon::equipment_color(w), u32::from(part.before), part.price);
                    }
                    UpgradeRow::Custom(part) => {
                        let status = match part.check() {
                            Ok(()) => 0u16,
                            Err(Blocked::Money) => 4,
                            Err(Blocked::Material) => 8,
                            Err(_) => 0x200,
                        };
                        put(rec, status);
                        put(rec + 2, item.equipment.get());
                        // Non-zero action mask outside GU's level/derive (1|2) and bowgun (0x3FF0)
                        // bits keeps GU's panel 10 materials and generic customization confirm prompt.
                        put(rec + 12, 0x4000u16);
                        put(rec + 16, part.zenny);
                        for (i, mat) in part.materials.iter().enumerate() {
                            put(rec + 20 + i as u32 * 4, mat.item);
                            put(rec + 22 + i as u32 * 4, mat.quantity as u8);
                        }
                        if let Some(entry) = inventory::definition(item.equipment.get()) {
                            put(rw, icon::equipment_color(entry));
                            put(rw + 4, u16::from(entry.kind.icon));
                        }
                        put(rw + 6, if status == 0 { 1u8 } else { 2u8 });
                        put(rw + 8, part.zenny);
                        put(rw + 16, part.label);
                        put(rw + 20, part.label);
                    }
                    UpgradeRow::LevelUp(offer) => {
                        let status = CHARACTER.with(|d| match offer.check(&d.equipment_box) {
                            Ok(()) => 0u16,
                            Err(Blocked::Money) => 4,
                            Err(Blocked::Material) => 8,
                            Err(_) => 0x200,
                        });
                        put(rec, status);
                        put(rec + 2, offer.equipment);
                        // GU 6FCBCC subtracts fixed costs from selectable stock.
                        // +36..48 are separate extra items, not category points.
                        if let Some([category, points]) = offer.points {
                            let table = global(0x18583a8);
                            let info = if table != 0 && read::<u32>(table + 40) != 0 {
                                gu!(0x194fbc, table, u32::from(category))
                            } else {
                                0
                            };
                            put(rec + 6, category);
                            put(rec + 8, if info != 0 { read::<u8>(info + 10) } else { 0 });
                            put(rec + 10, points as u8);
                        }
                        put(rec + 12, 1u16);
                        put(rec + 16, offer.zenny);
                        for (i, mat) in offer.materials.iter().enumerate() {
                            put(rec + 20 + i as u32 * 4, mat.item);
                            put(rec + 22 + i as u32 * 4, mat.quantity as u8);
                        }
                        if let Some(entry) = inventory::definition(offer.equipment) {
                            put(rw, icon::equipment_color(entry));
                            put(rw + 4, u16::from(entry.kind.icon));
                            put(
                                rw + 20,
                                entry.at_upgrade(item.upgrade + 1).name.as_ptr() as u32,
                            );
                        }
                        put(rw + 6, if status == 0 { 1u8 } else { 2u8 });
                        put(rw + 8, offer.zenny);
                        let msg = if messages != 0 {
                            gu!(0x55bc7c, messages, 14, 51)
                        } else {
                            0
                        };
                        put(rw + 16, msg);
                    }
                    UpgradeRow::Derive {
                        derivation,
                        offer,
                        unlocked: true,
                    } => {
                        let status = CHARACTER.with(|d| match offer.check(&d.equipment_box) {
                            Ok(()) => 0u16,
                            Err(Blocked::Space) => 2,
                            Err(Blocked::Money) => 4,
                            Err(Blocked::Material) => 8,
                            Err(_) => 0x200,
                        });
                        put(rec, status);
                        put(rec + 2, derivation.target);
                        put(rec + 12, 2u16);
                        put(rec + 16, offer.zenny);
                        for (i, mat) in offer.materials.iter().enumerate() {
                            put(rec + 20 + i as u32 * 4, mat.item);
                            put(rec + 22 + i as u32 * 4, mat.quantity as u8);
                        }
                        if let Some(entry) = inventory::definition(derivation.target) {
                            put(rw, icon::equipment_color(entry));
                            put(rw + 4, u16::from(entry.kind.icon));
                            let name_ptr =
                                entry.at_upgrade(derivation.target_upgrade).name.as_ptr() as u32;
                            put(rw + 16, name_ptr);
                            put(rw + 20, name_ptr);
                        }
                        put(rw + 6, if status == 0 { 1u8 } else { 2u8 });
                        put(rw + 8, offer.zenny);
                    }
                    UpgradeRow::Derive {
                        derivation,
                        unlocked: false,
                        ..
                    } => {
                        let locked_zenny = derivation_zenny(derivation.target);
                        put(rec, 0x210u16);
                        put(rec + 2, derivation.target);
                        put(rec + 12, 2u16);
                        put(rec + 16, locked_zenny);
                        if let Some(entry) = inventory::definition(derivation.target) {
                            put(rw, icon::equipment_color(entry));
                            put(rw + 4, u16::from(entry.kind.icon));
                        }
                        let label =
                            write_locked_label(owner, locked_slot, derivation.min_upgrade + 1);
                        locked_slot += 1;
                        put(rw + 6, 2u8);
                        put(rw + 8, locked_zenny);
                        put(rw + 16, label);
                        put(rw + 20, label);
                    }
                }
            }
            (rows.len() - start).min(8)
        };
        PREVIEW.with(|p| {
            *p = Some(Preview {
                owner,
                item,
                rows,
                start,
            })
        });
        put(owner + 100, count as u16);
        if init != 0 {
            gu!(0x54edec, owner + 8036, 8, 1, 0);
            gu!(0x54ee34, owner + 8036, total as u32, 3);
            gu!(0x54edec, owner + 8072, 2, 2, 0);
            gu!(0x54ecc0, owner + 8072, 0);
            gu!(0x54edec, owner + 8108, 10, 1, 0);
            gu!(0x54edec, owner + 8144, 1, 3, 0);
        }
        // 6FFD40 also seeds the rank used by 6FA3D8 before any cursor movement.
        let selected = u32::from(read::<u8>(owner + 8049));
        put(owner + 75, read::<u8>(record + 48 * selected.min(7) + 8));
        details(owner, item)
    }
}

// GU normally writes a retail equipment record at 70301C. Use its same
// 6FBCFC debit and apply the level or derivation only to the selected SDK instance.
#[forge::hook(offset = 0x702d9c)]
unsafe fn finish(owner: u32) -> u32 {
    let preview = PREVIEW.with(Option::take);
    let Some(item) = selection(owner) else {
        if grid::smith_instance(owner, None).is_some() {
            return original!(owner);
        }
        if preview.is_some_and(|p| p.owner == owner) {
            unsafe {
                gu!(0x703990, owner);
                gu!(0x54f260, 0, 3);
            }
            return 0;
        }
        return original!(owner);
    };
    unsafe {
        let row_idx = usize::from(read::<u8>(owner + 68));
        let start = usize::from(read::<u16>(owner + 8052)) * 8;
        let checked = preview
            .filter(|p| p.owner == owner && p.item == item && p.start == start && row_idx < 8)
            .and_then(|p| p.rows.get(start + row_idx).copied())
            .filter(|row| upgrade_rows(item).get(start + row_idx) == Some(row));
        let debit = || {
            gu!(0x6fbcfc, owner);
        };
        let completed = match checked {
            Some(UpgradeRow::LevelUp(offer)) => offer.complete_at(owner, debit).ok().map(|id| (id, false)),
            Some(UpgradeRow::Derive { offer, unlocked: true, .. }) => {
                offer.complete_at(owner, debit).ok().map(|id| (id, true))
            }
            Some(UpgradeRow::GunPart(part)) if read::<u32>(owner + 10468 + 48 * row_idx as u32) == part.price => {
                part.apply(item).map(|id| (id, true))
            }
            Some(UpgradeRow::Custom(part)) if read::<u32>(owner + 10468 + 48 * row_idx as u32) == part.zenny => {
                part.apply(item, debit).map(|id| (id, true))
            }
            _ => None,
        };
        if let Some((id, is_derive)) = completed {
            if let Some((updated, _)) = inventory::owned_equipment(id) {
                grid::upgraded(updated);
            }
            gu!(0x54f260, 1, if is_derive { 117 } else { 118 });
            gu!(0x65cbc4, owner, 13);
            let funds = gu!(0x65cb3c, owner, 3);
            if funds != 0 {
                gu!(0x5d0d44, funds, balance());
            }
            if inventory::selected_item().is_some_and(|(item, _)| item.id == id) {
                put(owner + 6, 12u8);
            } else {
                gu!(0x70361c, owner);
                put(owner + 57, 0u8);
                gu!(0x65cbc4, owner, 6);
                gu!(0x65cbc4, owner, 2);
            }
        } else {
            gu!(0x703990, owner);
            gu!(0x54f260, 0, 3);
        }
    }
    0
}

fn point_offer(owner: u32) -> Option<(Offer, u16)> {
    let index = usize::from(unsafe { read::<u8>(owner + 68) });
    let (item, offer) = PREVIEW.with(|p| {
        let preview = p.as_ref().filter(|p| p.owner == owner)?;
        let UpgradeRow::LevelUp(offer) = *preview.rows.get(preview.start + index)? else {
            return None;
        };
        Some((preview.item, offer))
    })?;
    let [_, required] = offer.points?;
    (selection(owner) == Some(item)).then_some((offer, required))
}

// GU narrows stock to i16 before reserving fixed costs. Correct the freshly
// built list before GU draws it, without restoring stock on later input frames.
#[forge::hook(offset = 0x6fcbcc)]
unsafe fn point_candidates(owner: u32) -> u32 {
    let result = original!(owner);
    if let Some((offer, _)) = point_offer(owner) {
        unsafe {
            for i in 0..read::<u32>(owner + 136).min(MAX_CANDIDATES) {
                let entry = owner + CANDIDATES + 4 * i;
                put(entry + 2, offer.selectable(read::<u16>(entry)) as i16);
            }
        }
    }
    result
}

// Selecting an SDK instance uses the same yes/no widget and messages as
// 7045DC state 10, without passing an expansion slot to the retail save.
#[forge::hook(offset = 0x7045dc)]
unsafe fn upgrade_input(owner: u32) -> u32 {
    let state = unsafe { read::<u8>(owner + 6) };
    // 6FD448 appends a new item without checking the end of the selected
    // list. At capacity still allow another unit of a selected item, B, or OK.
    if state == 2
        && unsafe { read::<u32>(owner + 108) } & (ACCEPT | BACK) == ACCEPT
        && unsafe { read::<u32>(owner + 132) } >= MAX_CONTRIBUTIONS
        && let Some((_, required)) = point_offer(owner)
        && unsafe { read::<u32>(owner + 140) } < u32::from(required)
    {
        unsafe {
            let pos = u32::from(read::<u8>(owner + 8193))
                + u32::from(read::<u8>(owner + 8194)) * u32::from(read::<u16>(owner + 8196));
            if pos >= read::<u32>(owner + 136).min(MAX_CANDIDATES) {
                return 0;
            }
            let item = read::<u16>(owner + CANDIDATES + 4 * pos);
            if !(0..MAX_CONTRIBUTIONS).any(|i| read::<u16>(owner + CONTRIBUTIONS + 4 * i) == item) {
                gu!(0x54f260, 0, 3);
                return 0;
            }
        }
    }
    if state != 10 {
        return original!(owner);
    }
    let Some(item) = selection(owner) else {
        return original!(owner);
    };
    unsafe {
        let cursor = owner + 67;
        let previous = read::<u8>(cursor);
        match gu!(0x54fd94, cursor, read::<u32>(owner + 108), 128, 32) {
            1 => {
                inventory::select(Some(item.id));
                put(owner + 6, 12u8);
                gu!(0x54f260, 1, 101);
            }
            2 => {
                put(owner + 6, 12u8);
                gu!(0x54f260, 0, 31);
            }
            _ if read::<u8>(cursor) != previous => {
                gu!(0x65e5bc, 20, 1, 14, 69, u32::from(read::<u8>(cursor)), 0, 0);
            }
            _ => {}
        }
    }
    0
}

pub(super) fn install(base: u32) {
    forge::install_hook!(base, box_details);
    forge::install_hook!(base, recipes);
    forge::install_hook!(base, finish);
    forge::install_hook!(base, point_candidates);
    forge::install_hook!(base, upgrade_input);
}
