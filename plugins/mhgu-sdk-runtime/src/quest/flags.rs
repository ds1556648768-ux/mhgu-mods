//! Per-character quest flag persistence for custom quests (`>= 10_000_000`).
//!
//! Retail GU stores three 256-byte (2048-bit) quest bitsets at `sSaveData + 1068`
//! (`+0` cleared, `+256` viewed / NEW dismissed, `+512` milestone flag), indexed
//! directly by `rQuestGroup` row number without a `< 2048` bounds check. Routing
//! custom quest IDs into `CharacterData::quest_flags` prevents out-of-bounds
//! save corruption once `rQuestGroup` grows past 2048 rows and keeps custom quest
//! state stable across plugin load-order changes.

use crate::save::CHARACTER;
use core::sync::atomic::{AtomicBool, Ordering};
use mhgu_sdk::quest::is_valid_custom_quest_id;

const FLAG_CLEARED: u8 = 1 << 0;
const FLAG_VIEWED: u8 = 1 << 1;
const FLAG_EXTRA: u8 = 1 << 2;
const NATIVE_BITSET_BITS: u32 = 2048;

static INSTALLED: AtomicBool = AtomicBool::new(false);

#[inline]
unsafe fn is_active_save_bits(base: u32, save_bits: u32) -> bool {
    let save_mgr = unsafe { *((base + 0x1897f78) as *const u32) };
    save_mgr == 0 || save_bits == save_mgr.wrapping_add(1068)
}

unsafe fn quest_group_row_oob(base: u32, quest_id: u32) -> bool {
    let s_quest = unsafe { *((base + 0x188ad90) as *const u32) };
    if s_quest == 0 {
        return false;
    }
    let qgroup = unsafe { *((s_quest + 180) as *const u32) };
    if qgroup == 0 {
        return false;
    }
    let count = unsafe { *((qgroup + 100) as *const u32) };
    if count <= NATIVE_BITSET_BITS {
        return false;
    }
    let get_entry: unsafe extern "C" fn(u32, u32) -> u32 =
        unsafe { core::mem::transmute(base + 0x39bd1c) };
    for idx in 1..count {
        let entry = unsafe { get_entry(qgroup, idx) };
        if entry != 0 && unsafe { *((entry + 4) as *const u32) } == quest_id {
            return idx >= NATIVE_BITSET_BITS;
        }
    }
    false
}

fn get_flag(quest_id: u32, mask: u8) -> u32 {
    CHARACTER.with(|save| {
        let bits = save.quest_flags.get(&quest_id).copied().unwrap_or(0);
        u32::from((bits & mask) != 0)
    })
}

fn set_flag(quest_id: u32, mask: u8, value: u32) {
    CHARACTER.with(|save| {
        let cur = save.quest_flags.get(&quest_id).copied().unwrap_or(0);
        let next = if value == 1 { cur | mask } else { cur & !mask };
        if next == 0 {
            save.quest_flags.remove(&quest_id);
        } else {
            save.quest_flags.insert(quest_id, next);
        }
    });
}

#[forge::hook(offset = 0x526a38)]
unsafe fn find_quest_group_row_and_pair(save_bits: u32, quest_id: u32, out_pair: u32) -> u32 {
    let row = original!(save_bits, quest_id, out_pair);
    if out_pair != 0 {
        let paired = unsafe { *(out_pair as *const u32) };
        if paired != 0
            && (is_valid_custom_quest_id(paired)
                || unsafe { quest_group_row_oob(forge::mem::text_addr(), paired) })
        {
            unsafe { *(out_pair as *mut u32) = 0 };
        }
    }
    row
}

#[forge::hook(offset = 0x523da4)]
unsafe fn is_quest_cleared(save_bits: u32, quest_id: u32) -> u32 {
    let base = forge::mem::text_addr();
    if is_valid_custom_quest_id(quest_id) {
        return if unsafe { is_active_save_bits(base, save_bits) } {
            get_flag(quest_id, FLAG_CLEARED)
        } else {
            0
        };
    }
    if unsafe { quest_group_row_oob(base, quest_id) } {
        return 0;
    }
    original!(save_bits, quest_id)
}

#[forge::hook(offset = 0x523f30)]
unsafe fn set_quest_cleared(save_bits: u32, quest_id: u32, value: u32) -> u32 {
    let base = forge::mem::text_addr();
    if is_valid_custom_quest_id(quest_id) {
        if unsafe { is_active_save_bits(base, save_bits) } {
            set_flag(quest_id, FLAG_CLEARED, value);
        }
        return 0;
    }
    if unsafe { quest_group_row_oob(base, quest_id) } {
        return 0;
    }
    original!(save_bits, quest_id, value)
}

#[forge::hook(offset = 0x523d00)]
unsafe fn is_quest_viewed(save_bits: u32, quest_id: u32) -> u32 {
    let base = forge::mem::text_addr();
    if is_valid_custom_quest_id(quest_id) {
        return if unsafe { is_active_save_bits(base, save_bits) } {
            get_flag(quest_id, FLAG_VIEWED)
        } else {
            0
        };
    }
    if unsafe { quest_group_row_oob(base, quest_id) } {
        return 0;
    }
    original!(save_bits, quest_id)
}

#[forge::hook(offset = 0x523e44)]
unsafe fn set_quest_viewed(save_bits: u32, quest_id: u32, value: u32) -> u32 {
    let base = forge::mem::text_addr();
    if is_valid_custom_quest_id(quest_id) {
        if unsafe { is_active_save_bits(base, save_bits) } {
            set_flag(quest_id, FLAG_VIEWED, value);
        }
        return 0;
    }
    if unsafe { quest_group_row_oob(base, quest_id) } {
        return 0;
    }
    original!(save_bits, quest_id, value)
}

#[forge::hook(offset = 0x526c84)]
unsafe fn is_quest_extra(save_bits: u32, quest_id: u32) -> u32 {
    let base = forge::mem::text_addr();
    if is_valid_custom_quest_id(quest_id) {
        return if unsafe { is_active_save_bits(base, save_bits) } {
            get_flag(quest_id, FLAG_EXTRA)
        } else {
            0
        };
    }
    if unsafe { quest_group_row_oob(base, quest_id) } {
        return 0;
    }
    original!(save_bits, quest_id)
}

#[forge::hook(offset = 0x526b98)]
unsafe fn set_quest_extra(save_bits: u32, quest_id: u32, value: u32) -> u32 {
    let base = forge::mem::text_addr();
    if is_valid_custom_quest_id(quest_id) {
        if unsafe { is_active_save_bits(base, save_bits) } {
            set_flag(quest_id, FLAG_EXTRA, value);
        }
        return 0;
    }
    if unsafe { quest_group_row_oob(base, quest_id) } {
        return 0;
    }
    original!(save_bits, quest_id, value)
}

pub(super) fn ensure_hooks() {
    if !INSTALLED.swap(true, Ordering::AcqRel) {
        let base = forge::mem::text_addr();
        forge::install_hook!(base, find_quest_group_row_and_pair);
        forge::install_hook!(base, is_quest_cleared);
        forge::install_hook!(base, set_quest_cleared);
        forge::install_hook!(base, is_quest_viewed);
        forge::install_hook!(base, set_quest_viewed);
        forge::install_hook!(base, is_quest_extra);
        forge::install_hook!(base, set_quest_extra);
    }
}
