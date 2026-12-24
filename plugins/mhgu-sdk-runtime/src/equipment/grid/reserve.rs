//! Only the equipment UI sees logical indices. GU keeps a bank of 1,000–2,000
//! physical records, including every equipped piece and every My Set reference.
use super::{CHARACTER, Cell, GRID, Grid, SCOPE, gu, physical_capacity, read, set};
use crate::equipment::inventory::{NATIVE_SLOTS, RETAIL_SETS};
use crate::weapon::NATIVE_MENU_ORDER;
use core::cmp::Reverse;

// GU 14B1C4 serializes bytes 4..40. The other two words are runtime state.
use crate::equipment::inventory::Record;
const PAGE: u32 = 100;
const MASK: u32 = 236028;

pub(crate) fn save() -> u32 {
    unsafe { read(forge::mem::text_addr(), 0x1856fe8) }
}
pub(super) fn capacity() -> u16 {
    physical_capacity(0).min(u32::from(NATIVE_SLOTS)) as u16
}
fn address(p: u32, index: u16) -> u32 {
    p + 28 + 44 * u32::from(index)
}
pub(in crate::equipment) fn item(p: u32, index: u16) -> Option<Record> {
    used(p, index).then(|| unsafe { read(address(p, index), 4) })
}
pub(super) fn used(p: u32, index: u16) -> bool {
    p != 0 && unsafe { read::<u8>(address(p, index), 4) } & 31 != 0
}

pub(crate) fn occupied() -> usize {
    let p = save();
    if p == 0 {
        return 0;
    }
    (0..capacity()).filter(|&i| used(p, i)).count()
}

fn remaining(used: usize) -> usize {
    CHARACTER.with(|p| p.equipment_box.remaining(used))
}

fn victim(p: u32, size: u16, page: Option<u32>) -> Option<u16> {
    // 120 sets, the current loadout and the visible page can reference at most
    // 947 distinct records. Never move a backing record with a live reference.
    let mut fixed = [false; NATIVE_SLOTS as usize];
    let mut pin = |i: u16| {
        if let Some(flag) = fixed.get_mut(usize::from(i)) {
            *flag = true
        }
    };
    let manager = unsafe { read::<u32>(forge::mem::text_addr(), 0x1885b58) };
    let current = if manager == 0 {
        0
    } else {
        unsafe { gu!(0x277454, manager) }
    };
    if current != 0 {
        for part in 0..7 {
            pin(unsafe { gu!(0xe100c, current + 4, part) } as u16);
        }
    }
    for slot in 0..RETAIL_SETS {
        for part in 0..7 {
            pin(unsafe { read(p, 254028 + 136 * slot + 42 + 2 * part) });
        }
    }
    CHARACTER.with(|c| {
        for set in c.equipment_sets.values() {
            for id in set.ids() {
                if let Some(i) = c.equipment_box.native_slot(id) {
                    pin(i);
                }
            }
        }
    });
    if let Some(page) = page {
        GRID.with(|g| {
            if let Some(g) = g {
                for cell in g
                    .slots
                    .iter()
                    .skip((page * PAGE) as usize)
                    .take(PAGE as usize)
                {
                    if let Cell::Native(i) = cell {
                        pin(*i);
                    }
                }
            }
        });
    }
    (0..size).rev().find(|&i| !fixed[usize::from(i)])
}

pub(super) fn resident(p: u32, id: u32, slot: u32) -> Option<u32> {
    let size = capacity();
    let index = (0..size)
        .find(|&i| !used(p, i))
        .or_else(|| victim(p, size, Some(slot / PAGE)))?;
    let ptr = address(p, index);
    let outgoing = item(p, index);
    let (incoming, displaced) = CHARACTER.with(|c| {
        let inv = &mut c.equipment_box;
        if !inv.overflow.contains_key(&id) {
            return None;
        }
        let displaced = if let Some(old) = outgoing {
            let archived = inv.archive(index, old)?;
            Some((archived, inv.positions[&archived]))
        } else {
            None
        };
        Some((inv.restore(id, index, slot as u16)?, displaced))
    })?;
    unsafe {
        set(ptr, 4, incoming);
        gu!(0xddd48, ptr);
    }
    GRID.with(|g| {
        if let Some(g) = g {
            if let Some((old, pos)) = displaced {
                if let Some(missing) = g.missing.remove(&Cell::Native(index)) {
                    g.missing.insert(Cell::Archived(old), missing);
                }
                g.slots[usize::from(pos)] = Cell::Archived(old);
            }
            if let Some(missing) = g.missing.remove(&Cell::Archived(id)) {
                g.missing.insert(Cell::Native(index), missing);
            }
            g.slots[slot as usize] = Cell::Native(index);
        }
    });
    Some(u32::from(index))
}

#[unsafe(naked)]
unsafe extern "C" fn first_free(_p: u32, _kind: u32) -> u32 {
    core::arch::naked_asm!("mov r2, lr", "b {query}",query=sym first_free_at);
}

unsafe extern "C" fn first_free_at(p: u32, kind: u32, caller: u32) -> u32 {
    const FULL: u32 = 0xffff;
    if p == 0 || kind > 1 {
        return FULL;
    }
    let size = physical_capacity(kind) as u16;
    let start = if kind == 0 { p } else { p + 88000 };
    let free = (0..size).find(|&i| !used(start, i));
    if kind != 0 || p != save() || !crate::save::character_loaded() {
        return free.map_or(FULL, u32::from);
    }
    if remaining(if free.is_none() {
        usize::from(size)
    } else {
        occupied()
    }) == 0
    {
        return FULL;
    }
    if let Some(index) = free {
        return u32::from(index);
    }
    let Some(index) = victim(p, size, None) else {
        return FULL;
    };
    // Only 1421B4, 143160 and 1491E4 actually insert. Shop availability
    // probes must leave both the JSON and the native equipment untouched.
    if matches!(
        caller.wrapping_sub(forge::mem::text_addr()),
        0x1421e4 | 0x143194 | 0x1492d0
    ) {
        let ptr = address(p, index);
        if CHARACTER
            .with(|c| c.equipment_box.archive(index, unsafe { read(ptr, 4) }))
            .is_none()
        {
            return FULL;
        }
        unsafe {
            gu!(0xdac14, ptr);
        }
    }
    u32::from(index)
}

#[unsafe(naked)]
unsafe extern "C" fn free_count(_p: u32, _kind: u32) -> u32 {
    core::arch::naked_asm!("mov r2, lr","b {query}",query=sym free_count_at);
}

unsafe extern "C" fn free_count_at(p: u32, kind: u32, caller: u32) -> u32 {
    if p == 0 || kind > 1 {
        return 0;
    }
    let size = physical_capacity(kind) as u16;
    let start = if kind == 0 { p } else { p + 88000 };
    let n = (0..size).filter(|&i| !used(start, i)).count();
    // 248Dxx subtracts the result from physical capacity for progression.
    // 14A278 also uses it as a physical array bound.
    let physical = matches!(
        caller.wrapping_sub(forge::mem::text_addr()),
        0x14a278 | 0x248d6c | 0x248da8 | 0x248de0 | 0x248e24
    );
    if kind == 0 && !physical && p == save() && crate::save::character_loaded() {
        return remaining(usize::from(size) - n) as u32;
    }
    n as u32
}

// GU 142268 ranks the 14 weapon classes first, followed by head through legs
// and charms. Independent weapons (kind 0 here) follow the last GU weapon.
fn category(kind: u8) -> u8 {
    match kind {
        0..=6 => NATIVE_MENU_ORDER.len() as u8 + kind,
        _ => NATIVE_MENU_ORDER
            .iter()
            .position(|&weapon| weapon + 7 == u32::from(kind))
            .map_or(u8::MAX, |i| i as u8),
    }
}

pub(super) fn order(p: u32, g: &Grid) -> alloc::vec::Vec<usize> {
    // GU 149560 orders equal categories by ascending sort ID, descending
    // upgrade (bits 5..9) and ascending source slot. Read each row only once.
    let native = |word: u32, slot: u16| {
        let kind = (word & 31) as u8;
        let sort = crate::equipment::tables::sort_id(kind, (word >> 16) as u16);
        let level = ((word >> 5) & 31) as u16;
        (0u8, category(kind), sort, Reverse(level), slot)
    };
    let mut indices: alloc::vec::Vec<_> = (0..g.slots.len()).collect();
    CHARACTER.with(|c| {
        let inv = &c.equipment_box;
        indices.sort_by_cached_key(|&i| match &g.slots[i] {
            Cell::Empty => (2, 0, 0, Reverse(0), 0),
            cell if let Some(missing) = g.missing.get(cell) => {
                let info = missing.info;
                (1, category(info.kind), info.id, Reverse(info.upgrade), i as u16)
            }
            &Cell::Native(slot) => native(unsafe { read(address(p, slot), 4) }, slot),
            &Cell::Archived(id) => native(inv.overflow[&id][0], NATIVE_SLOTS + i as u16),
            &Cell::Sdk(id) => {
                let w = inv.weapon(id).unwrap();
                let native = crate::weapon::inventory::definition(w.equipment).and_then(|d| d.native);
                let class = native.map_or(0, |n| n.kind + 7);
                let sort = native.map_or(w.equipment, |n| n.sort_id);
                (0, category(class), sort, Reverse(w.upgrade), i as u16)
            }
        });
    });
    indices
}

// GU 5B91E0 reads the highlight mask by raw page index. Present one bounded
// page for the draw, then restore both the mask and the real cursor.
pub(super) fn draw_page(owner: u32, sorted: bool, draw: impl FnOnce() -> u32) -> u32 {
    let p = save();
    if p == 0 {
        return draw();
    }
    let (mode, other) = GRID.with(|g| g.as_ref().map_or((1, 0), |g| g.filter));
    let offset = match super::view_of(owner) {
        Some(super::View::Smith) if matches!(mode, 8 | 9) => 8420,
        Some(super::View::Smith | super::View::Decorations) => 8384,
        Some(super::View::Sale) => 260,
        _ => 396,
    };
    let page = unsafe { read::<u16>(owner, offset) };
    let start = u32::from(page) * PAGE;
    SCOPE.with(|s| s.as_mut().unwrap().sorted = sorted);
    let old = unsafe { read::<[u8; 100]>(p, MASK) };
    let mut flags = [0u8; 100];
    for (i, f) in flags.iter_mut().enumerate() {
        let slot = super::draw_slot(start + i as u32);
        if super::source(slot) == Cell::Empty {
            continue;
        }
        *f = u8::from(match mode {
            0 => false,
            2 => slot != other,
            3 => unsafe { gu!(0x144c04, p, slot) != 0 },
            4 => unsafe { gu!(0x144dac, p, slot) != 0 },
            5 => unsafe { gu!(0x14426c, p, 0, slot) == 0 },
            6 => super::missing::at(slot).is_none() && unsafe { gu!(0x141944, p, 0, slot) != 6 },
            8 | 9 => super::kinsect::eligible(p, slot, other, mode),
            _ => true,
        });
    }
    unsafe {
        set(p, MASK, flags);
        set(owner, offset, 0u16);
    }
    SCOPE.with(|s| s.as_mut().unwrap().draw_start = start);
    let result = draw();
    unsafe {
        set(owner, offset, page);
        set(p, MASK, old);
    }
    result
}

pub(super) fn install(base: u32) {
    unsafe {
        forge::sys::hook::forge_hook_create(
            (base + 0x142938) as *const _,
            first_free as *const _,
            core::ptr::null_mut(),
        );
    }
    unsafe {
        forge::sys::hook::forge_hook_create(
            (base + 0x142a38) as *const _,
            free_count as *const _,
            core::ptr::null_mut(),
        );
    }
}
