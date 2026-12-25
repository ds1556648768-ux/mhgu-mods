//! GU equipment-box inventory, status and equipment-set panels.
use super::{customization, gu, icon, inventory, profile, read, set};
use crate::equipment::sets;
use crate::weapon::records;
use alloc::{collections::BTreeMap, vec::Vec};
use core::ffi::{CStr, c_char};
use mhgu_sdk::sync::Shared;

static DETAIL_TEXT: Shared<BTreeMap<u32, Vec<u8>>> = Shared::new(BTreeMap::new());

unsafe fn cstr_eq(a: *const c_char, b: *const c_char) -> bool {
    match (a.is_null(), b.is_null()) {
        (true, true) => true,
        (false, false) => unsafe { CStr::from_ptr(a).to_bytes() == CStr::from_ptr(b).to_bytes() },
        _ => false,
    }
}

/// Native weapons use GU's own page builder. Independent classes have
/// no corresponding GU pages and supply their own layout below.
pub(crate) unsafe fn details(panel: u32, shown: Option<records::DisplayEquipment>, equipment: u32) {
    if panel == 0 {
        return;
    }
    unsafe {
        if let Some(w) = shown
            && let Some(header) = w.native_header()
        {
            let mut scratch = [0u32; 11];
            let ptr = scratch.as_mut_ptr() as u32;
            gu!(0xdaba4, ptr);
            w.write_payload(ptr, header);
            records::with_record(ptr, w, || {
                let flags = if equipment == 0 { 0x10048 } else { 0x18048 };
                let cursor = read::<u32>(panel, 76);
                if cursor != 0 {
                    gu!(0x552988, ptr, 0, cursor, flags, read::<u32>(cursor, 24), 0);
                }
                gu!(0x57f468, panel, ptr, 0, equipment, 0, flags, 0, 0);
            });
            gu!(0xdad24, ptr);
            return;
        }
        gu!(0x57f468, panel, 0, 0, 0, 0, 0, 0, 0);
        set(panel, 80, 0u32);
        if let Some(w) = shown {
            details_with_stats(
                panel,
                w,
                DetailStats {
                    equipment,
                    ..DetailStats::default()
                },
            );
        }
    }
}

#[derive(Clone, Copy, Default)]
struct DetailStats {
    equipment: u32,
    compared_record: u32,
    compared_equipment: u32,
}

unsafe fn details_with_stats(panel: u32, weapon: records::DisplayEquipment, stats: DetailStats) {
    if panel == 0 {
        return;
    }
    unsafe {
        let entry = weapon.definition;
        gu!(0x56e528, panel, 17, 1);
        gu!(0x56ea08, panel, 17, 3, entry.name.as_ptr() as u32);
        icon::equipment(panel, 17, 2, entry);
        let messages = read::<u32>(forge::mem::text_addr(), 0x1899220);
        if messages != 0 {
            gu!(0x56ea08, panel, 17, 4, gu!(0x55bc4c, messages, 1, 30));
        }
        gu!(0x56fe88, panel, 17, 7, u32::from(weapon.upgrade) + 1, 0, 0);
        clear_level_badge(panel);
        if read::<u32>(panel, 248) == 5 {
            gu!(0x56e528, panel, 6, 1);
            let suffix = customization::panel_info(weapon)
                .map(|info| info.details_suffix)
                .filter(|p| !p.is_null());
            let text_ptr = if let Some(suffix) = suffix {
                let base = entry.details.to_bytes();
                let extra = CStr::from_ptr(suffix).to_bytes();
                let mut combined = Vec::with_capacity(base.len() + extra.len() + 2);
                combined.extend_from_slice(base);
                if !base.is_empty() && !extra.is_empty() {
                    combined.push(b'\n');
                }
                combined.extend_from_slice(extra);
                combined.push(0);
                DETAIL_TEXT.with(|map| {
                    let entry = map.entry(panel).or_default();
                    *entry = combined;
                    entry.as_ptr() as u32
                })
            } else {
                entry.details.as_ptr() as u32
            };
            gu!(0x56e808, panel, 6, 1, text_ptr);
            gu!(0x56e530, panel, 6, 5, 0);
        } else {
            stat_page(panel, weapon, stats);
        }
    }
}

unsafe fn clear_level_badge(panel: u32) {
    if unsafe { read::<u32>(panel, 36) } == 0 {
        return;
    }
    unsafe {
        gu!(0x56edb0, panel, 17, 1, 0, 0);
        let color = gu!(0x550534, 0);
        gu!(0x56e6fc, panel, 17, 7, color);
    }
}

pub(crate) fn owned_count(equipment: u16) -> (u32, bool) {
    crate::save::CHARACTER.with(|save| {
        let count = save
            .equipment_box
            .weapons()
            .filter(|(_,i)| i.equipment == equipment)
            .count() as u32;
        (count, inventory::next_id(&save.equipment_box).is_some())
    })
}

fn affinity(base: i32, equipment: u32) -> (i32, bool) {
    unsafe {
        // DEE34 stores base affinity at cEquip+338. Only use GU's skill
        // result when the aggregate was calculated from the displayed base.
        if equipment != 0
            && i32::from(read::<i16>(equipment, 338)) == base
            && gu!(0xe1bb0, equipment + 4, 16) != 0
        {
            return ((gu!(0xe173c, equipment + 4, 16) as i32).min(100), true);
        }
    }
    (base, false)
}

pub(crate) unsafe fn stat_color(panel: u32, group: u32, part: u32, color: u32) {
    unsafe {
        let palette = read::<u32>(forge::mem::text_addr(), 0x1899458);
        gu!(0x56e6fc, panel, group, part, gu!(0x560e90, palette, color));
    }
}

pub(crate) fn comparison_color(value: i32, compared: Option<i32>, default: u32) -> u32 {
    match compared.map(|other| value.cmp(&other)) {
        Some(core::cmp::Ordering::Less) => 3,
        Some(core::cmp::Ordering::Greater) => 10,
        _ => default,
    }
}

/// Populate GU's weapon stat groups from the displayed instance on either
/// side of the comparison. The scratch record supplies identity to native widgets.
unsafe fn stat_page(panel: u32, weapon: records::DisplayEquipment, stats: DetailStats) {
    unsafe {
        let e = weapon.definition;
        let level = weapon.level();
        let jewels = weapon.jewels;
        let scratch = [0u32; 11];
        let record = scratch.as_ptr() as u32;
        let compared = stats.compared_record;
        let flags = (read::<u32>(panel, 80) & !0xc000)
            | (u32::from(compared != 0) * 0x4000)
            | (u32::from(stats.equipment != 0) * 0x8000);
        set(panel, 80, flags);
        set(panel, 184, stats.equipment);
        set(panel, 188, stats.compared_equipment);
        let ranged = e.kind.ranged;
        let group = if ranged { 4 } else { 2 };
        let layout = read::<u32>(panel, 36);
        if layout != 0 {
            gu!(0x54533c, layout, if ranged { 2 } else { 4 }, 0);
        }
        gu!(0x56e528, panel, group, 1);
        let messages = read::<u32>(forge::mem::text_addr(), 0x1899220);
        if messages == 0 {
            return;
        }
        let hidden: &[u32] = if ranged {
            &[20, 28]
        } else {
            &[3, 4, 5, 6, 7, 33, 34, 35, 38, 39, 41, 42, 43, 44, 45, 50]
        };
        for &part in hidden {
            gu!(0x56e530, panel, group, part, 0);
        }
        let compared_level = records::for_record(compared).map(|other| other.level());
        let other_attack = (compared != 0).then(|| {
            compared_level.map_or_else(|| gu!(0xdb7e0, compared) as i32, |l| i32::from(l.attack))
        });
        let other_affinity = (compared != 0).then(|| {
            let base = compared_level
                .map_or_else(|| gu!(0xdb88c, compared) as i32, |l| i32::from(l.affinity));
            affinity(base, stats.compared_equipment).0
        });
        let attack = i32::from(level.attack);
        gu!(0x56e808, panel, group, 1, gu!(0x55bc4c, messages, 1, 54));
        gu!(0x56fde0, panel, group, 2, attack as u32, 0, 0);
        stat_color(panel, group, 2, comparison_color(attack, other_attack, 0));

        let (affinity_value, enhanced) = affinity(i32::from(level.affinity), stats.equipment);
        let (label, penalty, number, penalty_label, percent) =
            if ranged { (7, 8, 10, 9, 11) } else { (25, 26, 28, 27, 29) };
        gu!(0x56e530, panel, group, penalty, 0);
        gu!(0x56e530, panel, group, penalty_label, 0);
        gu!(0x56e808, panel, group, label, gu!(0x55bc4c, messages, 9, 261));
        gu!(0x56fde0, panel, group, number, affinity_value as u32, 0, 0);
        stat_color(panel, group, label, if enhanced { 6 } else { 5 });
        let color = comparison_color(affinity_value, other_affinity, u32::from(enhanced) * 6);
        stat_color(panel, group, number, color);
        stat_color(panel, group, percent, color);

        records::with_record(record, weapon, || {
            if ranged {
                gu!(0x586398, panel, record, compared, 4, 12, 14, 13);
            } else {
                gu!(0x586398, panel, record, compared, 2, 30, 32, 31);
                if e.equipment.elements.iter().any(|element| element.id() != 0) {
                    let first = [2u32, 38 | (5 << 16), 6];
                    let second = [2u32, 42 | (43 << 16), 44];
                    gu!(
                        0x586574,
                        panel,
                        record,
                        compared,
                        first.as_ptr() as u32,
                        second.as_ptr() as u32
                    );
                }
            }
        });
        let slot_label = if ranged { 3 } else { 21 };
        gu!(
            0x56e808,
            panel,
            group,
            slot_label,
            gu!(0x55bc4c, messages, 9, 260)
        );
        crate::weapon::decorations::draw(panel, group, slot_label + 1, level.slots, jewels);
        if ranged {
            return;
        }
        sharpness_bar(panel, weapon, stats.equipment, stats.compared_equipment);
        if let Some(info) = customization::panel_info(weapon) {
            let compared_info = (compared != 0)
                .then(|| records::for_record(compared).and_then(customization::panel_info))
                .flatten();
            if !info.primary.is_null() {
                gu!(0x56e530, panel, 2, 39, 1);
                gu!(0x56e808, panel, 2, 40, info.primary as u32);
                let changed = compared != 0
                    && compared_info.is_none_or(|other| !cstr_eq(info.primary, other.primary));
                stat_color(panel, 2, 40, if changed { 6 } else { 0 });
            }
            if !info.secondary_label.is_null() {
                gu!(0x56e530, panel, 2, 50, 1);
                gu!(0x56ea08, panel, 2, 51, info.secondary_label as u32);
                let label_changed = compared != 0
                    && compared_info.is_none_or(|other| {
                        !cstr_eq(info.secondary_label, other.secondary_label)
                    });
                stat_color(panel, 2, 51, if label_changed { 6 } else { 0 });
                if info.secondary_value >= 0 {
                    gu!(0x56e530, panel, 2, 52, 1);
                    gu!(0x56fe88, panel, 2, 52, info.secondary_value as u32, 0, 0);
                    let other_val = compared_info
                        .map(|o| o.secondary_value)
                        .filter(|&v| v >= 0);
                    stat_color(
                        panel,
                        2,
                        52,
                        comparison_color(info.secondary_value, other_val, 0),
                    );
                } else {
                    gu!(0x56e530, panel, 2, 52, 0);
                }
            }
        }
    }
}

fn handicraft(equipment: u32) -> u32 {
    if equipment == 0 {
        return 0;
    }
    let has_skill = |skill| unsafe { gu!(0x26fe08, equipment, skill) != 0 };
    if [83, 277, 295].into_iter().any(has_skill) {
        2
    } else {
        u32::from([84, 281, 299, 309].into_iter().any(has_skill))
    }
}

unsafe fn sharpness_bar(panel: u32, shown: records::DisplayEquipment, aggregate: u32, compared: u32) {
    unsafe {
        let messages = read::<u32>(forge::mem::text_addr(), 0x1899220);
        if messages == 0 { return; }
        let layout = read::<u32>(panel, 36);
        let level = shown.level();
        let Some(curve) = shown.sharpness() else {
            return;
        };
        if layout == 0 {
            return;
        }
        gu!(0x56e808, panel, 2, 8, gu!(0x55bc4c, messages, 9, 259));
        let base_rank = u32::from(level.sharpness_level);
        let bonus = if base_rank < 12 { handicraft(aggregate) } else { 0 };
        let limit = 150 + 25 * (base_rank + bonus).min(12);
        let scale = read::<f32>(panel, 192) / 450.;
        let width_at = |boundary| (scale * u32::from(boundary).min(limit) as f32) as u32 as f32;
        let set_part = |offset: u32, part: u32, value: f32| {
            core::arch::asm!("blx {draw}", draw = in(reg) forge::mem::text_addr() + offset,
                in("r0") layout, in("r1") 2u32, in("r2") part, in("s0") value, clobber_abi("C"));
        };
        for (i, boundary) in curve.into_iter().enumerate() {
            let part = read::<u32>(forge::mem::text_addr(), 0x163010c + 4 * i as u32);
            gu!(0x56e530, panel, 2, part, 1);
            set_part(0x546afc, part, width_at(boundary));
        }
        gu!(0x56e530, panel, 2, 9, u32::from(bonus == 2));
        gu!(0x56e530, panel, 2, 10, u32::from(bonus == 1));
        gu!(0x56e530, panel, 2, 20, u32::from(bonus != 0));
        if bonus != 0 {
            // 5859F4 anchors the selected marker at the end of the coloured bar.
            let start = gu!(0x545ce8, layout, 2, 12);
            let x = read::<f32>(start, 0) + width_at(curve[6]) + 1.;
            set_part(0x545c78, 11 - bonus, x);
            let color = if compared == 0 { 6 } else {
                match bonus.cmp(&handicraft(compared)) {
                    core::cmp::Ordering::Less => 3,
                    core::cmp::Ordering::Equal => 6,
                    core::cmp::Ordering::Greater => 10,
                }
            };
            let palette = read::<u32>(forge::mem::text_addr(), 0x1899458);
            gu!(0x56e6fc, panel, 2, 20, gu!(0x560e90, palette, color));
            gu!(0x56ffac, panel, 2, 20, gu!(0x55bc4c, messages, 1, 5), bonus);
        }
    }
}
#[forge::hook(offset = 0x5859f4)]
unsafe fn sharpness_detail(panel: u32, record: u32) -> u32 {
    if let Some(w) = unsafe { records::for_record(record) } && w.definition.native.is_none() {
        unsafe {
            let flags = read::<u32>(panel, 80);
            let aggregate = if flags & 0x8000 != 0 { read(panel, 184) } else { 0 };
            let compared = if flags & 0x4000 != 0 { read(panel, 188) } else { 0 };
            sharpness_bar(panel, w, aggregate, compared);
        }
        return 0;
    }
    original!(panel, record)
}

#[forge::hook(offset = 0x56e810)]
unsafe fn equipment_name(panel: u32, group: u32, part: u32, record: u32, a: u32, b: u32, c: u32, flags: u32) -> u32 {
    let out = original!(panel, group, part, record, a, b, c, flags);
    if let Some(w) = unsafe { records::for_record(record) } {
        unsafe { gu!(0x56ea08, panel, group, part, w.definition.name.as_ptr() as u32); }
    }
    out
}
pub(crate) fn ranged(kind: u32) -> bool {
    if kind < mhgu_sdk::weapon::WeaponKind::COUNT as u32 {
        // GU's ranged types are heavy bowgun, light bowgun and bow.
        return matches!(kind, 4 | 6 | 10);
    }
    inventory::weapon_type(kind as u16).is_some_and(|(_, weapon)| weapon.ranged)
}


#[forge::hook(offset = 0x62fb78)]
unsafe fn status_style(ui: u32, equipment: u32, details: u32) -> u32 {
    let out = original!(ui, equipment, details);
    unsafe {
        if let Some(entry) = profile::status_entry(equipment) {
            gu!(0x56e808, ui, 0x5c, 1, entry.name.as_ptr() as u32);
            let cursor: u32 = read(ui, 80);
            if details != 0 && cursor != 0 && read::<u8>(cursor, 13) == 0 {
                gu!(0x56e808, ui, 0x14, 1, entry.name.as_ptr() as u32);
                gu!(0x56e808, ui, 0x14, 2, entry.details.as_ptr() as u32);
            }
        }
    }
    out
}

#[forge::hook(offset = 0x633450)]
unsafe fn status_style_small(ui: u32) -> u32 {
    let out = original!(ui);
    unsafe {
        if let Some(entry) = profile::status_entry(read(ui, 76)) {
            gu!(0x56e808, ui, 0x69, 2, entry.name.as_ptr() as u32);
        }
    }
    out
}

// The My Set overview stores only the native style in its label widget.
// Keep the preview weapon with that widget until the next refresh or initialization.
static SET_PREVIEW: Shared<Option<(u32, u32, u32)>> = Shared::new(None);
static DETAIL_SET: Shared<Option<u32>> = Shared::new(None);

pub(crate) fn preview_missing_weapon() -> bool {
    DETAIL_SET.with(|current| *current).is_some_and(sets::preview_missing)
}

#[forge::hook(offset = 0x62e258)]
unsafe fn status_weapon(ui: u32) -> u32 {
    let out = original!(ui);
    unsafe {
        if let Some(weapon) = records::display(read(ui, 76)) {
            gu!(
                0x56e808,
                ui,
                0x27,
                2,
                weapon.definition.name.as_ptr() as u32
            );
            gu!(0x56fe88, ui, 0x27, 8, u32::from(weapon.upgrade) + 1, 0, 0);
        }
    }
    out
}

// cUIOStatusEquipWindow is also used for the equipment rows in My Set.
#[forge::hook(offset = 0x630268)]
unsafe fn equipment_overview(ui: u32) -> u32 {
    let out = original!(ui);
    unsafe {
        let equipment: u32 = read(ui, 76);
        if equipment != 0 {
            let weapon = match DETAIL_SET.with(|current| *current) {
                Some(slot) => sets::equipment_display(slot),
                None => records::display(equipment),
            };
            if let Some(weapon) = weapon {
                let entry = weapon.definition;
                gu!(0x56e808, ui, 5, 3, entry.name.as_ptr() as u32);
                icon::equipment(ui, 5, 1, entry);
                let slots = entry.levels[usize::from(weapon.upgrade)].slots;
                crate::weapon::decorations::draw(ui, 5, 4, slots, weapon.jewels);
            }
        }
    }
    out
}

#[forge::hook(offset = 0x57edac)]
unsafe fn detail_page_count(record: u32, compared: u32, flags: u32) -> u32 {
    unsafe { records::with_display_pair(record, compared, |a, b| original!(a, b, flags)) }
}

// 674880 (pause menu) and 72AB38 (change equipment) pass a weapon record
// and separate cEquip copies for skill-adjusted values.
#[forge::hook(offset = 0x57f468)]
unsafe fn status_weapon_details(
    panel: u32,
    record: u32,
    compared: u32,
    equipment: u32,
    other: u32,
    flags: u32,
    player: u32,
    other_player: u32,
) -> u32 {
    let weapon = unsafe { records::for_record(record) };
    let out = unsafe {
        records::with_display_pair(record, compared, |a, b| {
            original!(panel, a, b, equipment, other, flags, player, other_player)
        })
    };
    unsafe {
        let page = read::<u32>(panel, 248);
        if let Some(weapon) = weapon && weapon.definition.native.is_none() && matches!(page, 0..=2 | 5) {
            let compare = flags & 0x4000 != 0 && other != 0;
            details_with_stats(
                panel,
                weapon,
                DetailStats {
                    equipment: if flags & 0x8000 != 0 { equipment } else { 0 },
                    compared_record: if compare { compared } else { 0 },
                    compared_equipment: if compare { other } else { 0 },
                },
            );
        }
    }
    out
}

#[forge::hook(offset = 0x589bc4)]
unsafe fn init_status_list(ui: u32) -> u32 {
    records::assign(ui + 80, None);
    original!(ui)
}

#[forge::hook(offset = 0x589d50)]
unsafe fn load_status_list(ui: u32, equipment_data: u32) -> u32 {
    let out = original!(ui, equipment_data);
    unsafe {
        let weapon = equipment_data
            .checked_sub(4)
            .and_then(|equip| records::display(equip));
        // 589C74 redraws from the panel's copy after consuming the UI revision.
        records::assign(ui + 80, weapon);
        if let Some(weapon) = weapon {
            let group = read(forge::mem::text_addr(), 0x163053c);
            gu!(0x56e808, ui, group, 2, weapon.definition.name.as_ptr() as u32);
            icon::equipment(ui, group, 1, weapon.definition);
        }
    }
    out
}

#[forge::hook(offset = 0x72d3d8)]
unsafe fn load_set_preview(ui: u32, slot: u32) -> u32 {
    SET_PREVIEW.with(|preview| *preview = None);
    let previous = DETAIL_SET.with(|current| current.replace(slot));
    let out = original!(ui, slot);
    DETAIL_SET.with(|current| *current = previous);
    unsafe {
        let save: u32 = read(forge::mem::text_addr(), 0x1856fe8);
        if read::<u32>(ui, 840) == 0 && gu!(0x146ba0, save, 0, slot) == 1 {
            let pane = gu!(0x65cbe8, ui, 22);
            if pane != 0 {
                let equipment = ui + 3052;
                records::remember(equipment, sets::equipment_display(slot));
                SET_PREVIEW.with(|preview| *preview = Some((pane, slot, equipment)));
            }
        }
    }
    out
}

#[forge::hook(offset = 0x58a3dc)]
unsafe fn init_set_label(ui: u32) -> u32 {
    SET_PREVIEW.with(|preview| {
        if preview.is_some_and(|(pane, _, _)| pane == ui) {
            *preview = None;
        }
    });
    original!(ui)
}

#[forge::hook(offset = 0x58a44c)]
unsafe fn draw_set_label(ui: u32) -> u32 {
    let out = original!(ui);
    let preview = SET_PREVIEW.with(|preview| *preview);
    unsafe {
        if let Some((pane, slot, equipment)) = preview
            && ui == pane
            && read::<u32>(ui, 76) < 6
            && let Some(entry) = sets::preview(slot, equipment)
        {
            gu!(0x56ea08, ui, 0, 3, entry.name.as_ptr() as u32);
        }
    }
    out
}

#[forge::hook(offset = 0x5d96f8)]
unsafe fn draw_set_details(ui: u32, equipment: u32) -> u32 {
    let out = original!(ui, equipment);
    unsafe {
        if equipment != 0
            && let Some(slot) = DETAIL_SET.with(|current| *current)
            && let Some(entry) = sets::preview(slot, equipment)
        {
            let catalog: u32 = read(forge::mem::text_addr(), 0x1899220);
            let format = gu!(0x55bc4c, catalog, 1, 15);
            let title = gu!(0x55bc4c, catalog, 1, 63);
            gu!(
                0x56fd7c,
                ui,
                2,
                3,
                format,
                title,
                entry.name.as_ptr() as u32
            );
        }
    }
    out
}

pub(super) fn install(base: u32) {
    forge::install_hook!(base, status_style);
    forge::install_hook!(base, status_style_small);
    forge::install_hook!(base, status_weapon);
    forge::install_hook!(base, sharpness_detail);
    forge::install_hook!(base, equipment_name);
    forge::install_hook!(base, equipment_overview);
    forge::install_hook!(base, detail_page_count);
    forge::install_hook!(base, status_weapon_details);
    forge::install_hook!(base, init_status_list);
    forge::install_hook!(base, load_status_list);
    forge::install_hook!(base, load_set_preview);
    forge::install_hook!(base, init_set_label);
    forge::install_hook!(base, draw_set_label);
    forge::install_hook!(base, draw_set_details);
}
