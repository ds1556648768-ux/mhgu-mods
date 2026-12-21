//! GU's hunter My Sets. Resolve instance IDs before entering fixed-size GU readers.
use super::{
    fallback, grid,
    inventory::{
        Bank, EquipmentSet, NATIVE_SLOTS, RETAIL_SETS, Record, SETS, SetRecord, SetStyle, parts,
        set_fingerprint,
    },
};
use crate::{
    gu::{read, set},
    save::{CHARACTER, WEAPONS, custom_id},
    weapon::{
        inventory, local_hunter, profile, records,
        style::{Entry, active, arts, choose_style, registered_entry},
    },
};

mod pages;

// GU 146408: 40 hunter records of 136 bytes starting at save manager +254028.
const HUNTER_SET_BASE: u32 = 254028;
const HUNTER_SET_STRIDE: u32 = 136;

unsafe fn record(save: u32, slot: u32) -> Option<u32> {
    if save == 0 || slot >= SETS {
        return None;
    }
    if slot < RETAIL_SETS {
        Some(save + HUNTER_SET_BASE + HUNTER_SET_STRIDE * slot)
    } else {
        pages::pointer(slot)
    }
}

pub(super) unsafe fn stock_set_index(save: u32, kind: u32, slot: u32) -> u32 {
    // GU 148340 returns the last set that references the physical box slot.
    let (first, stride, count, parts) = if kind == 0 {
        (HUNTER_SET_BASE + 42, HUNTER_SET_STRIDE, RETAIL_SETS, 7)
    } else {
        (0x3f5b6, 68, 24, 3)
    };
    if kind == 0
        && let Some(index) = pages::reference(slot)
    {
        return index;
    }
    (0..count)
        .rev()
        .find(|&index| {
            (0..parts).any(|part| {
                let entry = unsafe { read::<u16>(save, first + stride * index + 2 * part) };
                u32::from(entry) == slot
            })
        })
        .unwrap_or(255)
}

// GU also invalidates all linked sets when a part is consumed by fusion
// or charm processing outside the normal sale controller.
#[forge::hook(offset = 0x1436c0)]
unsafe fn invalidate(save: u32, kind: u32, index: u32) -> u32 {
    let out = original!(save, kind, index);
    if kind == 0
        && index < 2000
        && save != 0
        && save == unsafe { read::<u32>(forge::mem::text_addr(), 0x1856fe8) }
    {
        forget_native(index as u16);
    }
    out
}

fn forget_native(index: u16) {
    CHARACTER.with(|p| {
        if let Some(id) = p.equipment_box.native_id(index) {
            p.equipment_sets
                .retain(|_, record| !record.ids().contains(&id));
            p.equipment_box.forget(id);
        }
    });
}

// 1424EC consumes and clears the native permutation. IDs do not change.
pub(super) fn retail_sort(save: u32, size: u16, apply: impl FnOnce() -> u32) -> u32 {
    if CHARACTER.with(|p| p.equipment_box.by_slot.is_empty() && p.equipment_sets.is_empty()) {
        return apply();
    }
    let mut dest = alloc::vec![u16::MAX;usize::from(size)];
    for i in 0..size {
        let src = unsafe { read::<u32>(save, 220032 + 8 * u32::from(i)) };
        if let Some(entry) = dest.get_mut(src as usize) {
            *entry = i;
        }
    }
    if dest.iter().all(|&i| i == u16::MAX) {
        return apply();
    }
    let bank = unsafe { Bank::new(save as *const u8) };
    let old = core::array::from_fn::<_, { RETAIL_SETS as usize }, _>(|i| {
        set_fingerprint(&bank.preset(i as u8).unwrap())
    });
    let out = apply();
    CHARACTER.with(|p| {
        p.equipment_box.sort_native(&dest);
        for (&slot, link) in &mut p.equipment_sets {
            if u32::from(slot) < RETAIL_SETS && link.fingerprint == Some(old[usize::from(slot)]) {
                link.fingerprint = bank.preset(slot).map(|r| set_fingerprint(&r));
            }
        }
    });
    out
}

fn saved(slot: u32, record: u32) -> (u32, Option<SetStyle>) {
    CHARACTER.with(|p| {
        let Some(entry) = p.equipment_sets.get(&(slot as u8)) else {
            return (0, None);
        };
        if !entry.matches(&p.equipment_box, &unsafe { read::<SetRecord>(record, 0) }) {
            return (0, None);
        }
        (entry.weapon, entry.style)
    })
}

fn saved_style(style: Option<SetStyle>, weapon: u32) -> Option<&'static Entry> {
    let style = style?;
    if u32::from(style.weapon) != weapon {
        return None;
    }
    registered_entry(u32::from(style.id))
        .filter(|entry| entry.style.weapon == weapon && entry.kind.is_none())
}

pub(crate) unsafe fn preview(slot: u32, equipment: u32) -> Option<&'static Entry> {
    if equipment == 0 {
        return None;
    }
    let save = unsafe { read(forge::mem::text_addr(), 0x1856fe8) };
    let (id, style) = saved(slot, unsafe { record(save, slot) }?);
    inventory::owned_equipment(id)
        .and_then(|(_, def)| def.entry.or_else(|| saved_style(style, u32::from(def.equipment.weapon.get()))))
        .or_else(|| saved_style(style, unsafe { profile::equipment_weapon(equipment) }))
}

pub(crate) unsafe fn equipment_display(slot: u32) -> Option<records::DisplayEquipment> {
    let save = unsafe { read(forge::mem::text_addr(), 0x1856fe8) };
    let (id, _) = saved(slot, unsafe { record(save, slot) }?);
    records::DisplayEquipment::owned(inventory::owned_equipment(id)?.0)
}

fn capture(save: u32, slot: u32, data: &SetRecord, weapon: u32, style: Option<SetStyle>) -> bool {
    let bank = unsafe { Bank::new(save as *const u8) };
    CHARACTER.with(|p| {
        let key = slot as u8;
        if slot < RETAIL_SETS && weapon == 0 && style.is_none() {
            p.equipment_sets.remove(&key);
            return true;
        }
        let Some(entry) = EquipmentSet::capture(
            &mut p.equipment_box,
            data,
            slot >= RETAIL_SETS,
            weapon,
            style,
            |i| bank.item(i),
        ) else {
            return false;
        };
        p.equipment_sets.insert(key, entry);
        true
    })
}

#[forge::hook(offset = 0x146cb8)]
unsafe fn store_set(save: u32, slot: u32) -> u32 {
    let actor = unsafe { local_hunter() };
    let mut result = None;
    let out = pages::with_native(save, slot, true, |index| {
        let out = original!(save, index);
        if out == 1 && save != 0 {
            result = Some(unsafe {
                read::<SetRecord>(save, HUNTER_SET_BASE + index * HUNTER_SET_STRIDE)
            });
        }
        out
    });
    if let Some(data) = result {
        let equipment = unsafe { inventory::actor_equipment(actor) };
        let weapon = inventory::selection().unwrap_or(0);
        let style = (equipment != 0)
            .then(|| active(unsafe { profile::equipment_weapon(equipment) }))
            .flatten()
            .and_then(|entry| {
                Some(SetStyle {
                    weapon: entry.style.weapon as u8,
                    id: custom_id(entry.style.id)?,
                })
            });
        if !capture(save, slot, &data, weapon, style) {
            return 0;
        }
    }
    out
}

#[forge::hook(offset = 0x147250)]
unsafe fn delete_set(save: u32, slot: u32) -> u32 {
    let out = if slot < RETAIL_SETS {
        original!(save, slot)
    } else if pages::available(slot) {
        0
    } else {
        return save;
    };
    CHARACTER.with(|p| {
        p.equipment_sets.remove(&(slot as u8));
    });
    out
}

#[forge::hook(offset = 0x1480b4)]
unsafe fn swap_sets(save: u32, prowler: u32, first: u32, second: u32) -> u32 {
    if prowler == 0 && first.max(second) >= RETAIL_SETS {
        pages::exchange(save, first, second);
        return save;
    }
    let out = original!(save, prowler, first, second);
    if prowler == 0 && first != second {
        CHARACTER.with(|p| swap(&mut p.equipment_sets, first as u8, second as u8));
    }
    out
}

// 146424 / 1474FC / 146560 read box and set bytes directly, including
// removing and moving jewels before applying any part. Give those synchronous
// calls the same bare parts used in the live loadout and no jewel requests.
fn with_loadout(save: u32, slot: u32, call: impl FnOnce(u32) -> u32) -> u32 {
    pages::with_native(save, slot, false, |index| {
        if save == 0 || index >= RETAIL_SETS || !crate::save::character_loaded() {
            return call(index);
        }
        let ptr = save + HUNTER_SET_BASE + index * HUNTER_SET_STRIDE;
        let (id, _) = saved(slot, ptr);
        let data = unsafe { read::<SetRecord>(ptr, 0) };
        let bank = unsafe { Bank::new(save as *const u8) };
        let mut hidden = [None; 7];
        for (part, i) in parts(&data).into_iter().enumerate() {
            let Some(item) = bank.item(i) else { continue };
            if fallback::replacement(item, part == 0 && fallback::missing_instance(id))
                != Some(part as u32)
            {
                continue;
            }
            let dst = save + 32 + 44 * u32::from(i);
            let gems = ptr + 56 + 6 * part as u32;
            unsafe {
                hidden[part] = Some((dst, item, gems, read::<[u16; 3]>(gems, 0)));
                set(dst, 0, read::<Record>(fallback::record(part as u32), 4));
                set(gems, 0, [0u16; 3]);
            }
        }
        let out = call(index);
        for (dst, item, gems, requests) in hidden.into_iter().flatten() {
            unsafe {
                set(dst, 0, item);
                set(gems, 0, requests);
            }
        }
        out
    })
}

// When an ordinary part needs a jewel that is absent from the item box,
// 1457E0 also searches equipment outside the set. Keep those missing pieces
// out of that search without affecting explicit Remove All or sale.
fn apply_with_jewels(save: u32, index: u32, apply: impl FnOnce() -> u32) -> u32 {
    if save == 0 || index >= RETAIL_SETS || !crate::save::character_loaded() {
        return apply();
    }
    let requested =
        unsafe { read::<[u16; 21]>(save, HUNTER_SET_BASE + index * HUNTER_SET_STRIDE + 56) };
    if requested == [0; 21] {
        return apply();
    }
    let bank = unsafe { Bank::new(save as *const u8) };
    let mut hidden = alloc::vec::Vec::new();
    for i in 0..NATIVE_SLOTS {
        let ptr = save + 38 + 44 * u32::from(i);
        let jewels = unsafe { read::<[u16; 3]>(ptr, 0) };
        if jewels.iter().any(|&j| j != 0 && requested.contains(&j))
            && bank.item(i).is_some_and(grid::native_missing)
        {
            hidden.push((ptr, jewels));
            unsafe { set(ptr, 0, [0u16; 3]) };
        }
    }
    let out = apply();
    for (ptr, jewels) in hidden {
        unsafe { set(ptr, 0, jewels) };
    }
    out
}

pub(crate) fn preview_missing(slot: u32) -> bool {
    let save = unsafe { read::<u32>(forge::mem::text_addr(), 0x1856fe8) };
    unsafe { record(save, slot) }.is_some_and(|p| fallback::missing_instance(saved(slot, p).0))
}

#[forge::hook(offset = 0x146560)]
unsafe fn apply_set(save: u32, slot: u32) -> u32 {
    if pages::blocked(slot) {
        return 0;
    }
    let Some(record) = (unsafe { record(save, slot) }) else {
        return original!(save, slot);
    };
    let base = forge::mem::text_addr();
    let equipped_index: unsafe extern "C" fn(u32, u32) -> u32 =
        unsafe { core::mem::transmute(base + 0xe100c) };
    // A set with no weapon must not change the preference for the old weapon.
    let expected = unsafe { *((record + 42) as *const u16) };
    // GU's My Set uses 2772C4, which resolves the same local actor as the SDK.
    let can_apply = expected != u16::MAX && unsafe { local_hunter() } != 0;
    let previous = if can_apply { arts::capture() } else { None };
    let out = with_loadout(save, slot, |index| {
        apply_with_jewels(save, index, || original!(save, index))
    });
    if can_apply {
        let actor = unsafe { local_hunter() };
        if actor != 0 {
            let equipment = unsafe { *((actor + 5060) as *const u32) };
            if equipment != 0 && unsafe { equipped_index(equipment + 4, 0) } == u32::from(expected)
            {
                let (id, style) = saved(slot, record);
                let instance = CHARACTER.with(|p| p.equipment_box.weapon(id).map(|_| id));
                // The outgoing selection is still active until set_selection.
                let weapon = instance.and_then(inventory::owned_equipment)
                    .and_then(|(_, def)| def.native)
                    .map_or_else(|| u32::from(unsafe { read::<u8>(equipment, 1236) }), |n| u32::from(n.kind));
                if (weapon as usize) < WEAPONS {
                    choose_style(weapon, saved_style(style, weapon));
                    // 146560 has already installed this set's own slots and SP.
                    // Keep the outgoing preference without overriding the set.
                    if let Some(previous) = previous {
                        CHARACTER.with(|data| previous.remember(data));
                    }
                    inventory::set_selection(instance);
                }
            }
        }
    }
    out
}

fn store<T>(sets: &mut alloc::collections::BTreeMap<u8, T>, slot: u8, value: Option<T>) {
    if let Some(value) = value {
        sets.insert(slot, value);
    } else {
        sets.remove(&slot);
    }
}

fn swap<T>(sets: &mut alloc::collections::BTreeMap<u8, T>, first: u8, second: u8) {
    let a = sets.remove(&first);
    let b = sets.remove(&second);
    store(sets, first, b);
    store(sets, second, a);
}

pub(super) fn install(base: u32) {
    pages::install(base);
    forge::install_hook!(base, invalidate);
    forge::install_hook!(base, store_set);
    forge::install_hook!(base, delete_set);
    forge::install_hook!(base, swap_sets);
    forge::install_hook!(base, apply_set);
}
