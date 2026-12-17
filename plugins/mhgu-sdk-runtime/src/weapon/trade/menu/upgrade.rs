//! Project SDK-owned instances into GU's phase 7 equipment upgrade controller.
use super::super::{
    Blocked, Derivation, Offer, balance, decoration_overflow, derivation_offer, derivation_zenny,
    derivations, upgrade_offer,
};
use super::{global, inventory, native, put, read};
use crate::save::CHARACTER;
use crate::equipment::grid;
use crate::weapon::{
    decorations::installed,
    icon,
    menu::details as display,
    model,
};
use alloc::{format, vec::Vec};
use core::ffi::CStr;
use mhgu_sdk::weapon::WeaponInstance;

pub(super) use grid::{smith_active as active, smith_open as opened};

pub(super) unsafe fn open(owner: u32, original: impl FnOnce() -> u32) -> u32 {
    unsafe {
        // The previous forge page may have belonged to an SDK category.
        // GU rebuilds that retail page on leaving the upgrade controller.
        put(owner + 98, 0u16);
        grid::open_smith(owner);
        tick(owner, original)
    }
}

pub(super) unsafe fn tick(owner: u32, original: impl FnOnce() -> u32) -> u32 {
    let result = grid::with_smith(owner, original);
    unsafe {
        if read::<u8>(owner + 4) != 7 {
            grid::close();
            model::preview(0);
            if read::<u8>(owner + 4) == 1 {
                gu!(0x557d90, owner + 8036, 2);
                super::smith_home::extend(owner + 8036);
                gu!(0x557d90, owner + 8036, 3);
            }
        }
    }
    result
}

unsafe fn selection(owner: u32) -> Option<WeaponInstance> {
    unsafe {
        let width = u32::from(read::<u8>(owner + 8382));
        let height = u32::from(read::<u8>(owner + 8383));
        let page = u32::from(read::<u16>(owner + 8384));
        let x = u32::from(read::<u8>(owner + 8380));
        let y = u32::from(read::<u8>(owner + 8381));
        grid::smith_instance(x + width * (y + height * page))
    }
}

#[derive(Clone, Copy)]
enum UpgradeRow {
    LevelUp(Offer),
    Derive {
        derivation: Derivation,
        offer: Offer,
        unlocked: bool,
    },
}

fn upgrade_rows(item: WeaponInstance) -> Vec<UpgradeRow> {
    let mut rows = Vec::new();
    if let Some(offer) = upgrade_offer(item) {
        rows.push(UpgradeRow::LevelUp(offer));
    }
    let valid: Vec<Derivation> = derivations(item.equipment.get())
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
    let lv_text = format!("{req_lv}");
    let mut out = Vec::with_capacity(64);
    if let Some(pos) = fmt.windows(2).position(|w| w == b"%d" || w == b"%u") {
        out.extend_from_slice(&fmt[..pos]);
        out.extend_from_slice(lv_text.as_bytes());
        out.extend_from_slice(&fmt[pos + 2..]);
    } else {
        out.extend_from_slice(b"Lv.");
        out.extend_from_slice(lv_text.as_bytes());
    }
    let len = out.len().min(63);
    unsafe {
        core::ptr::copy_nonoverlapping(out.as_ptr(), buf, len);
        *buf.add(len) = 0;
    }
    buf as u32
}

unsafe fn show(
    owner: u32,
    panel: u32,
    target: Option<(u16, u32, crate::weapon::decorations::Jewels)>,
) {
    let entry = target.and_then(|(id, _, _)| inventory::definition(id).map(|(_, e)| e));
    let (level, jewels) = target.map_or((0, [0; 3]), |(_, lvl, j)| (lvl, j));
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
        display(view, entry, level, jewels);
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
    if !active(owner) {
        return original!(
            owner, page, slot, init, mode, compare, other_page, other_slot
        );
    }
    let item = grid::smith_instance(page * 100 + slot);
    let mut flags = 0u32;
    if let Some(offer) = item.and_then(upgrade_offer) {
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
        if let Some(item) = item {
            let mut written = 0usize;
            for d in derivations(item.equipment.get()).into_iter().take(5) {
                let Some((_, target_entry)) = inventory::definition(d.target) else {
                    continue;
                };
                let Some(offer) = derivation_offer(item, d) else {
                    continue;
                };
                let unlocked = item.upgrade >= d.min_upgrade;
                let craftable = unlocked && CHARACTER.with(|data| offer.check(&data.equipment_box).is_ok());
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
                    target_entry.name.as_ptr() as u32
                } else {
                    write_locked_label(owner, written, d.min_upgrade + 1)
                };
                put(branch + 20, label);
                written += 1;
                flags |= 2;
            }
        }
        if flags == 0 {
            flags = 0x400;
        }
        put(owner + 11808, flags);
        if init != 0 {
            gu!(0x54edec, owner + 8072, 2, 2, 0);
        }
        show(
            owner,
            5,
            item.map(|i| (i.equipment.get(), 1 + u32::from(i.upgrade), installed(i.id))),
        );
    }
    0
}

pub(super) unsafe fn details(owner: u32) -> u32 {
    unsafe {
        let item = selection(owner);
        let comparing = read::<u8>(owner + 57) != 0;
        let row_idx = usize::from(if comparing {
            read::<u8>(owner + 68)
        } else {
            read::<u8>(owner + 8049)
        });
        let src = item.map(|i| (i.equipment.get(), 1 + u32::from(i.upgrade), installed(i.id)));
        let dst = item
            .and_then(|i| match upgrade_rows(i).get(row_idx).copied() {
                Some(UpgradeRow::LevelUp(_)) => Some((
                    i.equipment.get(),
                    2 + u32::from(i.upgrade),
                    installed(i.id),
                )),
                Some(UpgradeRow::Derive {
                    derivation,
                    unlocked: true,
                    ..
                }) => Some((
                    derivation.target,
                    1,
                    if decoration_overflow(i, derivation.target).is_some() {
                        [0; 3]
                    } else {
                        installed(i.id)
                    },
                )),
                _ => src,
            });
        if !comparing {
            show(owner, 5, dst);
        } else {
            show(owner, 5, src);
            show(owner, 6, dst);
        }
    }
    0
}

pub(super) unsafe fn preview(owner: u32) -> u32 {
    let Some(item) = (unsafe { selection(owner) }) else {
        return 0;
    };
    let viewer = unsafe { read::<u32>(owner + 12816) };
    if viewer == 0 {
        return 0;
    }
    let preview_eq = if unsafe { read::<u8>(owner + 5) } == 25 {
        let comparing = unsafe { read::<u8>(owner + 57) } != 0;
        let row_idx = usize::from(unsafe {
            if comparing {
                read::<u8>(owner + 68)
            } else {
                read::<u8>(owner + 8049)
            }
        });
        match upgrade_rows(item).get(row_idx).copied() {
            Some(UpgradeRow::Derive { unlocked: false, .. }) => {
                unsafe {
                    put(owner + 59, 0u8);
                    gu!(0x4af894, viewer);
                    gu!(0x65cbc4, owner, 24);
                }
                return 0;
            }
            Some(UpgradeRow::Derive {
                derivation,
                unlocked: true,
                ..
            }) => derivation.target,
            _ => item.equipment.get(),
        }
    } else {
        item.equipment.get()
    };
    let (category, id) = native::preview_pose(preview_eq);
    unsafe {
        let changed = model::select_trade_preview(viewer, preview_eq);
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
    if !active(owner) {
        return original!(owner, page, init);
    }
    unsafe {
        let item = selection(owner);
        let record = owner + 10452;
        let row = owner + 11616;
        core::ptr::write_bytes(record as *mut u8, 0, 48 * 8);
        core::ptr::write_bytes(row as *mut u8, 0, 24 * 8);
        core::ptr::write_bytes((owner + 9810) as *mut u8, 0, 0x280);

        let rows = if page == 0 {
            item.map(upgrade_rows).unwrap_or_default()
        } else {
            Vec::new()
        };
        let messages = global(0x1899220);

        let count = if rows.is_empty() {
            put(record, 0x200u16);
            put(row + 6, 2u8);
            if let Some(item) = item
                && let Some((_, entry)) = inventory::definition(item.equipment.get())
            {
                put(row, icon::equipment_color(entry));
                put(row + 4, u16::from(entry.kind.icon));
                put(row + 20, entry.name.as_ptr() as u32);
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
            for (idx, upgrade_row) in rows.iter().take(8).enumerate() {
                let rec = record + idx as u32 * 48;
                let rw = row + idx as u32 * 24;
                match *upgrade_row {
                    UpgradeRow::LevelUp(offer) => {
                        let status = CHARACTER.with(|d| match offer.check(&d.equipment_box) {
                            Ok(()) => 0u16,
                            Err(Blocked::Money) => 4,
                            Err(Blocked::Material) => 8,
                            Err(_) => 0x200,
                        });
                        put(rec, status);
                        put(rec + 2, offer.equipment);
                        put(rec + 12, 1u16);
                        put(rec + 16, offer.zenny);
                        for (i, mat) in offer.materials.iter().enumerate() {
                            put(rec + 20 + i as u32 * 4, mat.item);
                            put(rec + 22 + i as u32 * 4, mat.quantity as u8);
                        }
                        if let Some((_, entry)) = inventory::definition(offer.equipment) {
                            put(rw, icon::equipment_color(entry));
                            put(rw + 4, u16::from(entry.kind.icon));
                            put(rw + 20, entry.name.as_ptr() as u32);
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
                        if let Some((_, entry)) = inventory::definition(derivation.target) {
                            put(rw, icon::equipment_color(entry));
                            put(rw + 4, u16::from(entry.kind.icon));
                            let name_ptr = entry.name.as_ptr() as u32;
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
                        if let Some((_, entry)) = inventory::definition(derivation.target) {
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
            rows.len().min(8)
        };
        put(owner + 100, count as u16);
        if init != 0 {
            gu!(0x54edec, owner + 8036, 8, 1, 0);
            gu!(0x54ee34, owner + 8036, count.max(1) as u32, 3);
            gu!(0x54edec, owner + 8072, 2, 2, 0);
            gu!(0x54ecc0, owner + 8072, 0);
            gu!(0x54edec, owner + 8108, 10, 1, 0);
            gu!(0x54edec, owner + 8144, 1, 3, 0);
        }
        details(owner)
    }
}

// GU normally writes a retail equipment record at 70301C. Use its same
// 6FBCFC debit and apply the level or derivation only to the selected SDK instance.
#[forge::hook(offset = 0x702d9c)]
unsafe fn finish(owner: u32) -> u32 {
    if !active(owner) {
        return original!(owner);
    }
    unsafe {
        let item = selection(owner);
        let row_idx = usize::from(read::<u8>(owner + 68));
        let chosen = item.and_then(|i| match upgrade_rows(i).get(row_idx).copied()? {
            UpgradeRow::LevelUp(offer) => Some((offer, false)),
            UpgradeRow::Derive {
                offer,
                unlocked: true,
                ..
            } => Some((offer, true)),
            UpgradeRow::Derive {
                unlocked: false, ..
            } => None,
        });
        if let Some((offer, is_derive)) = chosen
            && let Ok(id) = offer.complete(|| {
                gu!(0x6fbcfc, owner);
            })
        {
            if let Some((updated, _)) = inventory::owned_equipment(id) {
                grid::upgraded(updated);
            }
            gu!(0x54f260, 1, if is_derive { 117 } else { 118 });
            gu!(0x65cbc4, owner, 13);
            let funds = gu!(0x65cb3c, owner, 3);
            if funds != 0 {
                gu!(0x5d0d44, funds, balance());
            }
            if inventory::selected().is_some_and(|(item, _)| item.id == id) {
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

// Selecting an SDK instance uses the same yes/no widget and messages as
// 7045DC state 10, without passing an expansion slot to the retail save.
#[forge::hook(offset = 0x7045dc)]
unsafe fn upgrade_input(owner: u32) -> u32 {
    if !active(owner) || unsafe { read::<u8>(owner + 6) } != 10 {
        return original!(owner);
    }
    unsafe {
        let cursor = owner + 67;
        let previous = read::<u8>(cursor);
        match gu!(0x54fd94, cursor, read::<u32>(owner + 108), 128, 32) {
            1 => {
                if let Some(item) = selection(owner) {
                    inventory::select(Some(item.id));
                }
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
    forge::install_hook!(base, upgrade_input);
}
