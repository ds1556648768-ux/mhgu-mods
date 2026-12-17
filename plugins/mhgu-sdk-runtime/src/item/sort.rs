//! Prepare the item box's sorted preview. GU commits it separately at 199D6C.
use alloc::{collections::BTreeMap, vec::Vec};
use core::{cmp::Reverse, slice};
use mhgu_sdk::item::NATIVE_ITEM_COUNT;

#[forge::hook(offset = 0x199ae4)]
unsafe fn prepare(item_box: u32) -> u32 {
    if crate::item::expanded::prepare(item_box) {
        return 0;
    }
    let base = forge::mem::text_addr();
    let capacity: unsafe extern "C" fn() -> usize =
        unsafe { core::mem::transmute(base + 0x198f04) };
    let capacity = unsafe { capacity() };
    let slots = unsafe { slice::from_raw_parts((item_box + 26) as *const [u16; 2], capacity) };
    if slots.iter().all(|slot| slot[0] < NATIVE_ITEM_COUNT) {
        return original!(item_box);
    }

    let stacks = sorted(slots, 99);
    let preview =
        unsafe { slice::from_raw_parts_mut((item_box + 9226) as *mut [u16; 2], capacity) };
    if stacks.len() > capacity {
        preview.copy_from_slice(slots);
    } else {
        preview.fill([0, 0]);
        preview[..stacks.len()].copy_from_slice(&stacks);
    }
    unsafe { slice::from_raw_parts_mut((item_box + 18426) as *mut u16, capacity) }.fill(u16::MAX);
    0
}

pub(super) fn install(base: u32) {
    forge::install_hook!(base, prepare);
}

pub(super) fn sorted(slots: &[[u16; 2]], limit: u16) -> Vec<[u16; 2]> {
    let base = forge::mem::text_addr();
    let mut totals = BTreeMap::<u16, u32>::new();
    for &[id, count] in slots {
        if id != 0 && count != 0 {
            *totals.entry(id).or_default() += u32::from(count);
        }
    }
    let lookup: unsafe extern "C" fn(u32, u32) -> u32 =
        unsafe { core::mem::transmute(base + 0x194228) };
    let manager = unsafe { *((base + 0x18583a8) as *const u32) };
    let mut stacks = Vec::new();
    for (id, mut total) in totals {
        let missing = super::runtime::placeholder(id);
        let row = if missing {
            0
        } else {
            unsafe { lookup(manager, u32::from(id)) }
        };
        let key = if row == 0 {
            id
        } else {
            unsafe { *((row + 16) as *const u16) }
        };
        while total > 0 {
            let count = total.min(u32::from(limit)) as u16;
            stacks.push((missing, key, Reverse(count), id));
            total -= u32::from(count);
        }
    }
    stacks.sort_unstable();
    stacks
        .into_iter()
        .map(|(_, _, Reverse(count), id)| [id, count])
        .collect()
}
