//! A missing item still owns its physical slot (or SDK instance). Only the
//! hunter's cEquip receives a usable GU part. Never copy the item's effects,
//! jewels, transmog or weapon-specific bytes into that part.
use super::{
    grid::{self, native_missing, reserve},
    inventory::{Bank, NATIVE_SLOTS, Record},
};
use crate::{
    gu::{gu, read, set},
    save::CHARACTER,
    weapon::inventory,
};

// GU w00 row 1 is a playable Lv.1 Great Sword. Row 0 of each armor
// part and of the charm table is GU's own unequipped record.
const fn part_record(tag: u32) -> [u32; 11] {
    let mut r = [0; 11];
    r[1] = tag;
    r
}
static PARTS: [[u32; 11]; 7] = [
    part_record(7 | (1 << 16)),
    part_record(1),
    part_record(2),
    part_record(3),
    part_record(4),
    part_record(5),
    part_record(6),
];

pub(super) fn record(part: u32) -> u32 {
    PARTS[part as usize].as_ptr() as u32
}

pub(crate) fn missing_instance(id: u32) -> bool {
    CHARACTER
        .with(|p| p.equipment_box.weapon(id).map(|w| w.equipment))
        .is_some_and(|id| !inventory::is_equipment_registered(id))
}

pub(super) fn selected_missing() -> bool {
    inventory::selection().is_some_and(missing_instance)
}

// Normalize only a confirmed missing item of the expected type. A missing
// independent weapon also masks its otherwise valid physical carrier.
pub(super) fn replacement(data: Record, missing_sdk: bool) -> Option<u32> {
    match data[0] & 31 {
        tag @ 1..=6 if native_missing(data) => Some(tag),
        7..=21 if missing_sdk || native_missing(data) => Some(0),
        _ => None,
    }
}

// 2755F0 loads the seven physical indices and copies their contents
// before the SDK selects a character. The title screen instead loads a
// separate snapshot via 3E1208. Normalize both before hunter creation.
pub(crate) fn load(equipment: u32, missing_sdk: bool) {
    if equipment == 0 || unsafe { read::<u8>(equipment, 1236) } == 15 {
        return;
    }
    for part in 0..7 {
        let dest = equipment + 24 + 44 * part;
        let data = unsafe { read::<Record>(dest, 4) };
        if replacement(data, missing_sdk) != Some(part) {
            continue;
        }
        unsafe {
            set(dest, 4, read::<Record>(record(part), 4));
            if part == 0 {
                set(equipment, 1236, 0u8);
            }
        }
    }
}

pub(crate) fn load_character() {
    let manager = unsafe { read::<u32>(forge::mem::text_addr(), 0x1885b58) };
    if manager != 0 && reserve::save() != 0 {
        load(manager + 124, selected_missing());
    }
}

// 3E0EA4 writes both the title snapshot and the hunter's weapon category
// (275798). Serialize the original identity so a reinstalled mod receives
// its own weapon class and appearance even before the next village load.
#[forge::hook(offset = 0x3e0ea4)]
unsafe fn write_character(manager: u32, stream: u32, flag: u32) -> u32 {
    let hunters = unsafe { read::<u32>(forge::mem::text_addr(), 0x1885b58) };
    let save = reserve::save();
    if hunters == 0 || save == 0 || !crate::save::character_loaded() {
        return original!(manager, stream, flag);
    }
    let eq = hunters + 124;
    let kind = unsafe { read::<u8>(eq, 1236) };
    let bank = unsafe { Bank::new(save as *const u8) };
    let missing_sdk = selected_missing();
    let mut changed = [None; 7];
    for part in 0..7 {
        let slot = unsafe { read::<u16>(eq, 8 + 2 * part) };
        let Some(data) = bank.item(slot) else {
            continue;
        };
        if replacement(data, missing_sdk) != Some(part) {
            continue;
        }
        let addr = eq + 28 + 44 * part;
        unsafe {
            let current = read::<Record>(addr, 0);
            // DADF0 retains bit 15 in the destination.
            if current[0] & !0x8000 != PARTS[part as usize][1] {
                continue;
            }
            changed[part as usize] = Some(current);
            set(addr, 0, data);
            if part == 0 {
                set(eq, 1236, gu!(0xdaea4, data[0] & 31) as u8);
            }
        }
    }
    let result = original!(manager, stream, flag);
    for (part, data) in changed.into_iter().enumerate() {
        if let Some(data) = data {
            unsafe {
                set(eq, 28 + 44 * part as u32, data);
                if part == 0 {
                    set(eq, 1236, kind);
                }
            }
        }
    }
    result
}

// 26EAA8 syncs a *physical* slot on equip, reordering and jewel changes.
// Pass the same slot to GU's record setter, bypassing validation of the
// missing row which would otherwise either lose the slot or accept a hole.
#[forge::hook(offset = 0x26eaa8)]
unsafe fn apply_slot(eq: u32, slot: u32, refresh: u32) -> u32 {
    if let Some(result) = grid::kinsect::reapply(slot, |i| original!(eq, i, refresh)) {
        return result;
    }
    if eq != 0
        && slot < u32::from(NATIVE_SLOTS)
        && unsafe { read::<u8>(eq, 1236) } != 15
        && let Some(data) = reserve::item(reserve::save(), slot as u16)
        && let Some(part) = replacement(
            data,
            (7..=21).contains(&(data[0] & 31))
                && inventory::hunter_equipment() == Some(eq)
                && unsafe { gu!(0xe100c, eq + 4, 0) } == slot
                && selected_missing(),
        )
    {
        unsafe {
            gu!(0x26ea88, eq, 0);
            return gu!(0x26e964, eq, record(part), slot, refresh);
        }
    }
    original!(eq, slot, refresh)
}

pub(crate) fn equip_sdk(eq: u32) {
    unsafe {
        let backing = gu!(0xe100c, eq + 4, 0);
        gu!(0x26e964, eq, record(0), backing, 1);
        gu!(0x26e580, eq, 1);
        gu!(0x26fc24, eq);
    }
}

// When switching straight from a missing SDK weapon to a registered one,
// GU won't reinstall the physical carrier as it would on a native change.
pub(crate) fn restore_carrier(eq: u32) {
    unsafe {
        let slot = gu!(0xe100c, eq + 4, 0);
        if slot < u32::from(NATIVE_SLOTS) && read::<u32>(eq, 28) & !0x8000 == PARTS[0][1] {
            gu!(0x26eaa8, eq, slot, 1);
        }
    }
}

pub(super) fn install(base: u32) {
    forge::install_hook!(base, apply_slot);
    forge::install_hook!(base, write_character);
}
