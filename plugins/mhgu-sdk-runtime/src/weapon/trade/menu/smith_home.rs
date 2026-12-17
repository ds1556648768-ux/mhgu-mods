//! Extra smithy home row between retail equipment upgrades and decorations.
use super::super::{Kind, RECIPES};
use super::{ACCEPT, BACK, Place, global, put, read, upgrade};
use crate::save::{CHARACTER, character_loaded};
use alloc::vec::Vec;
use mhgu_sdk::sync::Shared;

const ROW: u8 = 3;
const TITLE: &core::ffi::CStr = c"扩展装备强化";

static STOCK_ROWS: Shared<Option<(u32, u8)>> = Shared::new(None);

fn availability() -> Option<bool> {
    character_loaded()
        .then(|| {
            CHARACTER.with(|data| {
                RECIPES.with(|recipes| {
                    (recipes
                        .keys()
                        .any(|(_, kind)| matches!(kind, Kind::Upgrade(_)))
                        || super::super::has_any_derivations())
                    .then(|| {
                        data.equipment_box.weapons().any(|(_, i)| {
                            recipes.contains_key(&(i.equipment, Kind::Upgrade(i.upgrade)))
                                || super::super::has_unlocked_derivation(i.equipment, i.upgrade)
                        })
                    })
                })
            })
        })
        .flatten()
}

fn stock_rows(cursor: u32) -> Option<u8> {
    unsafe {
        let count = read::<u8>(cursor + 14);
        let total = read::<u16>(cursor + 20);
        let cached = STOCK_ROWS.with(|s| *s);
        if let Some((saved_cursor, saved_count)) = cached
            && saved_cursor == cursor
            && count == saved_count + 1
            && total == u16::from(saved_count + 1)
        {
            return Some(saved_count);
        }
        if count >= ROW && total == u16::from(count) {
            STOCK_ROWS.with(|s| *s = Some((cursor, count)));
            return Some(count);
        }
        None
    }
}

pub(super) unsafe fn extend(cursor: u32) {
    unsafe {
        let Some(stock) = stock_rows(cursor) else {
            return;
        };
        if read::<u8>(cursor + 14) == stock {
            let row = read::<u8>(cursor + 13);
            put(cursor + 14, stock + 1);
            put(cursor + 20, u16::from(stock + 1));
            put(cursor + 13, row + u8::from(row >= ROW));
        }
    }
}

pub(super) unsafe fn draw(owner: u32, panel: u32, original: impl FnOnce() -> u32) -> u32 {
    let Some(enabled) = availability() else {
        return original();
    };
    unsafe {
        let cursor = owner + Place::Smith.cursor();
        extend(cursor);
        let Some(stock) = stock_rows(cursor) else {
            return original();
        };
        let desc = owner + Place::Smith.category_rows();
        let stock_words = 1 + 2 * usize::from(stock);
        let insert_at = 1 + 2 * usize::from(ROW);
        let mut rows = Vec::with_capacity(stock_words + 2);
        rows.extend((0..insert_at).map(|i| read::<u32>(desc + 4 * i as u32)));
        rows.push(if enabled { 1 } else { 2 });
        rows.push(TITLE.as_ptr() as u32);
        rows.extend((insert_at..stock_words).map(|i| read::<u32>(desc + 4 * i as u32)));
        put(panel + 84, rows.as_ptr() as u32);
        let result = original();
        put(panel + 84, desc);
        result
    }
}

pub(super) unsafe fn update(owner: u32, original: impl FnOnce() -> u32) -> Option<u32> {
    let enabled = availability()?;
    unsafe {
        let cursor = owner + Place::Smith.cursor();
        extend(cursor);
        let pad = global(0x188c670);
        if pad == 0 || gu!(0x65d9e8,) != 0 {
            return None;
        }
        let row = read::<u8>(cursor + 13);
        let buttons = read::<u32>(pad + 27644);
        if buttons & (ACCEPT | BACK) == ACCEPT && read::<f32>(owner + 168) <= 0. {
            if row == ROW {
                if !enabled {
                    return Some(gu!(0x54f260, 0, 3));
                }
                put(cursor + 13, ROW - 1);
                return Some(upgrade::open(owner, original));
            }
            // Shift rows after our inserted entry back to their stock indices.
            if row > ROW {
                put(cursor + 13, row - 1);
            }
        }
        let result = original();
        if read::<u8>(owner + 4) == 1 {
            let next = read::<u8>(cursor + 13);
            if next != row && next >= ROW {
                // GU's native help strings for upgrading and decorations.
                gu!(
                    0x65e5bc,
                    4,
                    1,
                    14,
                    if next == ROW { 80 } else { 112 },
                    0,
                    0,
                    0
                );
            }
        }
        Some(result)
    }
}
