//! Inventory operations called by GU's sale, arrange and decoration controllers.
use super::{
    Cell, missing, native, panel_owner, physical_call, read, reserve, save_grid, scope, source,
};
use super::{GRID, box_size, for_save, gu, inventory, projected, row, set};
use super::{View, panel_slot, smith_slot, view_of};
use crate::equipment::{fallback, sets};
use crate::weapon::menu::{comparison_color, stat_color};
use crate::{
    save::CHARACTER,
    weapon::{decorations, icon, records, trade},
};
use mhgu_sdk::weapon::WeaponInstance;

fn item(slot: u32) -> Option<WeaponInstance> {
    row(slot, |r| r.instance)
}

#[forge::hook(offset = 0x1437e0)]
unsafe fn price(save: u32, kind: u32, slot: u32) -> u32 {
    if kind == 0
        && let Some(i) = native(save, slot)
    {
        return physical_call(|| original!(save, kind, i));
    }
    if kind == 0 && for_save(save).is_some() {
        if let Some((_, info)) = missing::at(slot) {
            return info.price().unwrap_or(u32::MAX);
        }
        return item(slot).and_then(trade::sale_price).unwrap_or(u32::MAX);
    }
    original!(save, kind, slot)
}

#[forge::hook(offset = 0x143390)]
unsafe fn sell(save: u32, kind: u32, slot: u32) -> u32 {
    if kind != 0 || for_save(save).is_none() {
        return original!(save, kind, slot);
    }
    let cell = source(slot);
    let price = if let Some((_, info)) = missing::at(slot) {
        // Check the live definition again at confirmation. A late registration
        // must not turn a stale placeholder quote into a sale of a real item.
        if info.eligibility(save, cell) != 0 {
            return 0;
        }
        let Some(price) = info.price() else { return 0 };
        match cell {
            Cell::Native(i) => physical_call(|| unsafe {
                // 143390 without the catalogue-based appraisal of the absent row.
                gu!(0x14360c, save, 0, u32::from(i));
                gu!(0x1436c0, save, 0, u32::from(i));
            }),
            Cell::Archived(id) | Cell::Sdk(id) => CHARACTER.with(|p| {
                p.equipment_box.overflow.remove(&id);
                p.equipment_box.forget(id);
                p.equipment_sets.retain(|_, set| !set.ids().contains(&id));
            }),
            Cell::Empty => return 0,
        }
        price
    } else if let Some(i) = native(save, slot) {
        let result = physical_call(|| original!(save, kind, i));
        if reserve::used(save, i as u16) {
            return result;
        }
        result
    } else {
        let Some(item) = item(slot) else { return 0 };
        let Some(price) = trade::sale_price(item) else {
            return 0;
        };
        if !trade::sell(item, price) {
            return 0;
        }
        price
    };
    GRID.with(|g| {
        if let Some(grid) = g {
            grid.preview = None;
            grid.slots[slot as usize] = Cell::Empty;
            grid.missing.remove(&cell);
            if let Cell::Sdk(id) = cell {
                grid.rows.retain(|r| r.instance.id != id);
            }
            save_grid(grid);
        }
    });
    price
}

#[forge::hook(offset = 0x14426c)]
unsafe fn eligibility(save: u32, kind: u32, slot: u32) -> u32 {
    if kind == 0
        && let Some(i) = native(save, slot)
    {
        return physical_call(|| unsafe { gu!(0x14426c, save, kind, i) });
    }
    if kind == 0 && for_save(save).is_some() {
        if let Some((cell, info)) = missing::at(slot) {
            return info.eligibility(save, cell);
        }
        let Some(item) = item(slot) else { return 3 };
        if inventory::selection() == Some(item.id) {
            return 1;
        }
        return if trade::sale_price(item).is_some() {
            0
        } else {
            2
        };
    }
    // 14426C has a PC-relative prologue. Use the complete GU entry for the
    // equipped check and the physical record in the global save for the rest.
    unsafe {
        if slot == 0xffff || slot >= box_size(save, kind) {
            return 3;
        }
        if gu!(0x1444b4, save, kind, slot) != 0 {
            return 1;
        }
        let native_save = read::<u32>(forge::mem::text_addr(), 0x1856fe8);
        let first = if kind == 0 { 28 } else { 88028 };
        let record = native_save + first + 44 * slot;
        if read::<u8>(record, 4) & 31 == 0 {
            return 3;
        }
        2 * gu!(0xdb070, record)
    }
}

#[forge::hook(offset = 0x148340)]
unsafe fn set_index(save: u32, kind: u32, slot: u32) -> u32 {
    if kind == 0
        && let Some(i) = native(save, slot)
    {
        return physical_call(|| unsafe { sets::stock_set_index(save, kind, i) });
    }
    if kind == 0 && for_save(save).is_some() {
        return match source(slot) {
            Cell::Native(i) => unsafe { sets::stock_set_index(save, kind, u32::from(i)) },
            Cell::Sdk(id) => CHARACTER.with(|p| {
                p.equipment_sets
                    .iter()
                    .rev()
                    .find_map(|(&s, link)| (link.weapon == id).then_some(u32::from(s)))
                    .unwrap_or(255)
            }),
            _ => 255,
        };
    }
    // The native prologue branches PC-relatively and Recomp needs full entry points.
    unsafe { sets::stock_set_index(save, kind, slot) }
}

#[forge::hook(offset = 0x143a14)]
unsafe fn swap(save: u32, kind: u32, src: u32, dst: u32) -> u32 {
    if kind != 0 || for_save(save).is_none() {
        return original!(save, kind, src, dst);
    }
    GRID.with(|g| {
        let Some(grid) = g else { return 0 };
        if src.max(dst) as usize >= grid.slots.len() {
            return 0;
        }
        grid.preview = None;
        grid.slots.swap(src as usize, dst as usize);
        save_grid(grid);
        1
    })
}

fn fits(slot: u32, replace: Option<usize>, jewel: u32) -> bool {
    let Some(w) = item(slot).and_then(records::DisplayEquipment::owned) else {
        return false;
    };
    let Ok(jewel) = u16::try_from(jewel) else {
        return false;
    };
    let Some(cost) = decorations::cost(jewel) else {
        return false;
    };
    let used: u16 = w
        .jewels
        .iter()
        .enumerate()
        .filter(|(i, id)| Some(*i) != replace && **id != 0)
        .map(|(_, id)| u16::from(decorations::cost(*id).unwrap_or(3)))
        .sum();
    u16::from(cost) + used <= u16::from(w.level().slots)
}

// The smithy's jewel editor indexes the physical bank directly here.
#[forge::hook(offset = 0x144e6c)]
unsafe fn socket_count(save: u32, slot: u32) -> u32 {
    if let Some(i) = native(save, slot) {
        return physical_call(|| original!(save, i));
    }
    if for_save(save).is_some() {
        return row(slot, |r| {
            u32::from(r.equipment.levels[usize::from(r.instance.upgrade)].slots)
        })
        .unwrap_or(0);
    }
    original!(save, slot)
}

// Keep GU's own jewel rows and cursor, replacing only the equipment
// header which 6FE2DC otherwise reads from the temporary carrier.
#[forge::hook(offset = 0x6fe2dc)]
unsafe fn smith_sockets(owner: u32) -> u32 {
    if view_of(owner) != Some(View::Decorations) {
        return original!(owner);
    }
    let slot = smith_slot(owner);
    let Some((record, entry, level)) = row(slot, |r| {
        (r.record.as_ptr() as u32, r.equipment, r.instance.upgrade)
    }) else {
        return original!(owner);
    };
    unsafe {
        let slots = entry.levels[usize::from(level)].slots;
        set(owner, 12480, u16::from(entry.equipment.rarity) - 1);
        set(owner, 12482, u16::from(entry.kind.icon));
        set(owner, 12484, icon::equipment_color(entry));
        set(owner, 12488, entry.name.as_ptr() as u32);
        set(owner, 12477, 0u8);
        gu!(0xdadf0, owner + 12492, record);
        gu!(0x6ff5a4, owner, record, u32::from(slots))
    }
}

#[forge::hook(offset = 0x144dac)]
unsafe fn sockets(save: u32, slot: u32) -> bool {
    if let Some(i) = native(save, slot) {
        return physical_call(|| original!(save, i));
    }
    if for_save(save).is_some() {
        return item(slot)
            .and_then(records::DisplayEquipment::owned)
            .is_some_and(|w| w.level().slots != 0);
    }
    original!(save, slot)
}
#[forge::hook(offset = 0x144f94)]
unsafe fn fits_empty(save: u32, slot: u32, jewel: u32) -> bool {
    if let Some(i) = native(save, slot) {
        return physical_call(|| original!(save, i, jewel));
    }
    if for_save(save).is_some() {
        return fits(slot, None, jewel);
    }
    original!(save, slot, jewel)
}
#[forge::hook(offset = 0x1450f0)]
unsafe fn fits_replacing(save: u32, slot: u32, index: u32, jewel: u32) -> bool {
    if let Some(i) = native(save, slot) {
        return physical_call(|| original!(save, i, index, jewel));
    }
    if for_save(save).is_some() {
        return fits(slot, Some(index as usize), jewel);
    }
    original!(save, slot, index, jewel)
}

fn write(item: WeaponInstance, jewels: decorations::Jewels) {
    CHARACTER.with(|p| {
        if let Some(weapon) = p.equipment_box.weapon_mut(item.id) {
            weapon.decorations = jewels;
        }
    });
    GRID.with(|g| {
        if let Some(r) = g
            .as_mut()
            .and_then(|g| g.rows.iter_mut().find(|r| r.instance.id == item.id))
        {
            r.record[2] = u32::from(jewels[0]) << 16;
            r.record[3] = u32::from(jewels[1]) | u32::from(jewels[2]) << 16;
        }
    });
    if inventory::selected_item().is_some_and(|(w, _)| w.id == item.id) {
        decorations::refresh();
        crate::weapon::profile::selection_changed();
    }
}

#[forge::hook(offset = 0x14526c)]
unsafe fn insert(save: u32, slot: u32, index: u32, jewel: u32) -> u32 {
    if let Some(i) = native(save, slot) {
        return physical_call(|| original!(save, i, index, jewel));
    }
    if for_save(save).is_none() {
        return original!(save, slot, index, jewel);
    }
    if index < 3
        && fits(slot, Some(index as usize), jewel)
        && let Some(item) = item(slot)
    {
        let mut jewels = decorations::installed(item.id);
        jewels[index as usize] = jewel as u16;
        write(item, jewels);
    }
    0
}

#[forge::hook(offset = 0x1454a8)]
unsafe fn remove(save: u32, slot: u32, index: u32, compact: u32) -> u32 {
    if let Some(i) = native(save, slot) {
        return physical_call(|| original!(save, i, index, compact));
    }
    if for_save(save).is_none() {
        return original!(save, slot, index, compact);
    }
    let Some(item) = item(slot) else { return 0 };
    let mut jewels = decorations::installed(item.id);
    let Some(target) = jewels.get_mut(index as usize) else {
        return 0;
    };
    let removed = core::mem::take(target);
    if compact == 1 {
        jewels[index as usize..].rotate_left(1);
    }
    write(item, jewels);
    u32::from(removed)
}

#[forge::hook(offset = 0x1456bc)]
unsafe fn clear_all(save: u32) -> u32 {
    if for_save(save).is_none() {
        return original!(save);
    }
    // 19A8D8 already transferred the visible inventory's jewels to the box.
    physical_call(|| original!(save));
    GRID.with(|g| {
        if let Some(grid) = g {
            CHARACTER.with(|p| {
                for (&cell, missing) in &mut grid.missing {
                    missing.clear_jewels();
                    if let Cell::Sdk(id) = cell
                        && let Some(w) = p.equipment_box.weapon_mut(id)
                    {
                        w.decorations = [0; 3];
                    }
                }
            });
        }
    });
    let items: alloc::vec::Vec<_> = GRID.with(|g| {
        g.iter()
            .flat_map(|g| g.rows.iter().map(|r| r.instance))
            .collect()
    });
    for item in items {
        if decorations::installed(item.id) != [0; 3] {
            write(item, [0; 3]);
        }
    }
    CHARACTER.with(|p| {
        for record in p.equipment_box.overflow.values_mut() {
            record[1] &= 0xffff;
            record[2] = 0;
        }
    });
    0
}

#[forge::hook(offset = 0x72c7e0)]
unsafe fn socket_panel(owner: u32, record: u32, page: u32) -> u32 {
    if let Some(w) = unsafe { projected(record) } {
        unsafe {
            set(owner, 890, w.level().slots);
            set(owner, 892, u16::from(w.definition.equipment.rarity) - 1);
            set(owner, 894, u16::from(w.definition.kind.icon));
            set(
                owner,
                896,
                crate::weapon::icon::equipment_color(w.definition),
            );
            set(owner, 900, w.definition.name.as_ptr() as u32);
            gu!(0xdadf0, owner + 904, record);
        }
    }
    original!(owner, record, page)
}

#[forge::hook(offset = 0x72cec4)]
unsafe fn preview(owner: u32, record: u32, other: u32, flags: u32, widget: u32) -> u32 {
    if let Some(w) = unsafe { projected(record) } {
        unsafe {
            let panel = gu!(0x65cbe8, owner, widget);
            crate::weapon::menu::details(
                panel,
                Some(w.definition),
                u32::from(w.upgrade) + 1,
                w.jewels,
            );
        }
        return 0;
    }
    original!(owner, record, other, flags, widget)
}

#[forge::hook(offset = 0x26e964)]
unsafe fn preview_part(dest: u32, part: u32, slot: u32, flags: u32) -> u32 {
    if let Some(w) = unsafe { projected(part) } {
        records::remember(dest, Some(w));
        return dest;
    }
    if part != 0 && slot == 0xffff && flags == 0 {
        let data = unsafe { read::<crate::equipment::inventory::Record>(part, 4) };
        if let Some(weapon) = trade::catalogue_preview(dest, data[0]) {
            // Only the facility's candidate copy carries the selected SDK weapon.
            // GU builds a separate aggregate for the current equipment.
            let result = records::with_record(part, weapon, || original!(dest, part, slot, flags));
            records::remember(dest, Some(weapon));
            return result;
        }
        // My Set preview (72D0F8) copied the original jewels into its own
        // scratch record. Resolve the part before GU validates that copy.
        let sdk =
            (7..=21).contains(&(data[0] & 31)) && crate::weapon::menu::preview_missing_weapon();
        if let Some(index) = fallback::replacement(data, sdk) {
            return original!(dest, fallback::record(index), slot, flags);
        }
    }
    original!(dest, part, slot, flags)
}

const COMPARISON_RECORD: u32 = 168;

// GU copies one part into the window and frees the two preview aggregates.
// The part destructor and the next DADF0 copy clear this association.
#[forge::hook(offset = 0x62a7dc)]
unsafe fn prepare_skill_comparison(panel: u32, before: u32, after: u32, part: u32) -> u32 {
    let result = original!(panel, before, after, part);
    if part == 0 && before != 0 && after != 0 {
        records::assign(panel + COMPARISON_RECORD, unsafe {
            records::display(before)
        });
    }
    result
}

#[forge::hook(offset = 0x62a408)]
unsafe fn draw_skill_comparison(panel: u32) -> u32 {
    let Some(weapon) = (unsafe { records::for_record(panel + COMPARISON_RECORD) }) else {
        return original!(panel);
    };

    // 62A408 gates its entire draw on a catalogue row. Use the same GU
    // widgets and the rows already calculated by 62A7DC for this weapon.
    unsafe {
        let base = forge::mem::text_addr();
        let messages = read(base, 0x1899220);
        let skills = read(base, 0x1896c20);
        let skill_table = read(skills, 316);
        let skill_names = read(base, 0x1896c28);
        gu!(
            0x56ea08,
            panel,
            21,
            1,
            weapon.definition.name.as_ptr() as u32
        );
        stat_color(panel, 21, 1, 0);
        gu!(0x56ea08, panel, 21, 5, gu!(0x55bc4c, messages, 1, 72));
        icon::equipment(panel, 21, 3, weapon.definition);
        icon::equipment(panel, 21, 4, weapon.definition);

        let count = u32::from(read::<u8>(panel, 212));
        for i in 0..12 {
            let group = read(base, 0x1638e54 + 4 * i);
            let row = 96 + 6 * i;
            let skill = u32::from(read::<u16>(panel, row));
            if i >= count || skill == 0 {
                for part in 1..=3 {
                    gu!(0x56e530, panel, group, part, 0);
                }
                continue;
            }
            let descriptor = gu!(0x4cf018, skill_table, skill);
            let name = gu!(0xb84114, skill_names, 2 * read::<u32>(descriptor, 4));
            gu!(0x56ea08, panel, group, 1, name);
            stat_color(panel, group, 1, 0);

            let before = i32::from(read::<i16>(panel, row + 2));
            let after = i32::from(read::<i16>(panel, row + 4));
            if skill == 203 {
                let label = gu!(0x55bc4c, messages, 1, 74);
                for (part, active) in [(2, before > 0), (3, after > 0)] {
                    if active {
                        gu!(0x56ea08, panel, group, part, label);
                        stat_color(panel, group, part, 4);
                    } else {
                        gu!(0x56e530, panel, group, part, 0);
                    }
                }
            } else {
                gu!(0x56fe88, panel, group, 2, before as u32, 0, 0);
                gu!(0x56fe88, panel, group, 3, after as u32, 0, 0);
                stat_color(panel, group, 2, 0);
                stat_color(panel, group, 3, comparison_color(after, Some(before), 0));
            }
        }
    }
    0
}

#[forge::hook(offset = 0x5b90a8)]
unsafe fn sale_label(panel: u32, name: u32, price: u32, color: u32) -> u32 {
    if let Some(owner) = panel_owner(panel)
        && scope().is_some_and(|s| s.owner == owner)
        && let Some(slot) = panel_slot(panel)
        && let Some((item, def)) = row(slot, |r| (r.instance, r.equipment))
    {
        return original!(
            panel,
            def.name.as_ptr() as u32,
            trade::sale_price(item).unwrap_or(u32::MAX),
            color
        );
    }
    original!(panel, name, price, color)
}

pub(super) fn install(base: u32) {
    forge::install_hook!(base, preview_part);
    forge::install_hook!(base, prepare_skill_comparison);
    forge::install_hook!(base, draw_skill_comparison);
    forge::install_hook!(base, sale_label);
    forge::install_hook!(base, price);
    forge::install_hook!(base, sell);
    forge::install_hook!(base, eligibility);
    forge::install_hook!(base, set_index);
    forge::install_hook!(base, swap);
    forge::install_hook!(base, sockets);
    forge::install_hook!(base, socket_count);
    forge::install_hook!(base, smith_sockets);
    forge::install_hook!(base, fits_empty);
    forge::install_hook!(base, fits_replacing);
    forge::install_hook!(base, insert);
    forge::install_hook!(base, remove);
    forge::install_hook!(base, clear_all);
    forge::install_hook!(base, socket_panel);
    forge::install_hook!(base, preview);
}
