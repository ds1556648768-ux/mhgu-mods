//! GU's set list has an eight-row cursor. The fixed readers at 146424,
//! 1474FC, 146560 and 146CB8 also index the original 40 records directly.
use super::{
    CHARACTER, HUNTER_SET_BASE, HUNTER_SET_STRIDE, RETAIL_SETS, SETS, read, set, with_loadout,
};
use crate::{
    equipment::{
        inventory::{Name, SetRecord, parts},
        layout,
    },
    gu::gu,
};
use mhgu_sdk::sync::Shared;

const WORDS: usize = HUNTER_SET_STRIDE as usize / 4;
type Record = SetRecord;
// The preview pane keeps its pointer after the call. Never expose a movable
// BTreeMap value or leave a borrowed record in a native slot across frames.
static CACHE: Shared<[Record; (SETS - RETAIL_SETS) as usize]> =
    Shared::new([[0; WORDS]; (SETS - RETAIL_SETS) as usize]);

pub(super) fn available(slot: u32) -> bool {
    (RETAIL_SETS..SETS).contains(&slot) && crate::save::character_loaded()
}

fn message(id: u32) -> u32 {
    let messages = unsafe { read::<u32>(forge::mem::text_addr(), 0x1899220) };
    if messages == 0 {
        0
    } else {
        unsafe { gu!(0x55bc4c, messages, 1, id) }
    }
}

fn set_name(data: &mut Record, name: u32) {
    let bytes = unsafe { core::slice::from_raw_parts_mut(data.as_mut_ptr().cast::<u8>(), 42) };
    bytes.fill(0);
    if name == 0 {
        return;
    }
    for (i, byte) in bytes[..41].iter_mut().enumerate() {
        *byte = unsafe { read(name, i as u32) };
        if *byte == 0 {
            break;
        }
    }
}

fn empty() -> Record {
    let mut data = [0; WORDS];
    set_name(&mut data, message(148));
    data[10] |= 0xffff0000;
    data[11..14].fill(u32::MAX);
    data[31] = 0x01010100;
    data[32] = 0x00060101;
    data
}

pub(super) fn blocked(slot: u32) -> bool {
    slot >= RETAIL_SETS
        && (!available(slot)
            || CHARACTER.with(|p| {
                p.equipment_sets
                    .get(&(slot as u8))
                    .is_some_and(|v| v.resolved(&p.equipment_box).is_none())
            }))
}

fn get(slot: u32) -> Record {
    let mut blank = empty();
    CHARACTER.with(|p| {
        let Some(saved) = p.equipment_sets.get(&(slot as u8)) else {
            return blank;
        };
        // A suspended set keeps its name and payload on disk. No stale
        // physical indices enter GU's preview or application paths.
        saved.record(&p.equipment_box).unwrap_or_else(|| {
            blank[..10].fill(0);
            blank[10] = 0xffff0000;
            saved.write_name(&mut blank);
            blank
        })
    })
}

pub(super) fn pointer(slot: u32) -> Option<u32> {
    if !available(slot) {
        return None;
    }
    let value = get(slot);
    Some(CACHE.with(|cache| {
        let entry = &mut cache[(slot - RETAIL_SETS) as usize];
        *entry = value;
        entry.as_ptr() as u32
    }))
}

pub(super) fn reference(index: u32) -> Option<u32> {
    if index >= 2000 {
        return None;
    }
    CHARACTER.with(|p| {
        let id = p.equipment_box.native_id(index as u16)?;
        p.equipment_sets.iter().rev().find_map(|(&slot, set)| {
            (u32::from(slot) >= RETAIL_SETS
                && set.ids().contains(&id)
                && set.resolved(&p.equipment_box).is_some())
            .then_some(u32::from(slot))
        })
    })
}

// Native slot 39 is borrowed only for synchronous calls that reject larger
// indices. The original record, including name and padding, is restored first.
pub(super) fn with_native(save: u32, slot: u32, write: bool, call: impl FnOnce(u32) -> u32) -> u32 {
    if slot < RETAIL_SETS {
        return call(slot);
    }
    if save == 0 || !available(slot) || (!write && blocked(slot)) {
        return 0;
    }
    let temp = RETAIL_SETS - 1;
    let offset = HUNTER_SET_BASE + temp * HUNTER_SET_STRIDE;
    let backup = unsafe { read::<Record>(save, offset) };
    let mut data = get(slot);
    // The retail formatter would call every new page entry "Set 40".
    if write && parts(&data) == [u16::MAX; 7] && data[..10] == empty()[..10] {
        let format = message(133);
        if format != 0 {
            unsafe {
                gu!(0x54fa40, data.as_mut_ptr() as u32, 42, format, slot + 1);
            }
        }
    }
    unsafe { set(save, offset, data) };
    let out = call(temp);
    unsafe { set(save, offset, backup) };
    out
}

pub(super) fn exchange(save: u32, a: u32, b: u32) {
    let (first, second) = (a.min(b), a.max(b));
    if save == 0 || a == b || !available(second) {
        return;
    }
    if first >= RETAIL_SETS {
        CHARACTER.with(|p| super::swap(&mut p.equipment_sets, first as u8, second as u8));
        return;
    }
    if blocked(second) {
        return;
    }
    let ptr = save + HUNTER_SET_BASE + first * HUNTER_SET_STRIDE;
    let native = unsafe { read::<Record>(ptr, 0) };
    let extra = get(second);
    let (native_id, native_style) = super::saved(first, ptr);
    let (extra_id, extra_style) = CHARACTER.with(|p| {
        p.equipment_sets
            .get(&(second as u8))
            .map_or((0, None), |s| (s.weapon, s.style))
    });
    let sdk_only = |id| {
        CHARACTER.with(|p| {
            if p.equipment_box.weapon(id).is_some() {
                id
            } else {
                0
            }
        })
    };
    let blank = empty();
    if native == blank
        || (parts(&native) == [u16::MAX; 7]
            && Name::from_record(&native).is_none()
            && (native[14..] == blank[14..] || native[14..] == [0; 20]))
    {
        CHARACTER.with(|p| {
            p.equipment_sets.remove(&(second as u8));
        });
    } else if !super::capture(save, second, &native, sdk_only(native_id), native_style) {
        return;
    }
    super::capture(save, first, &extra, sdk_only(extra_id), extra_style);
    unsafe {
        set(ptr, 0, extra);
    }
}

#[forge::hook(offset = 0x146408)]
unsafe fn lookup(save: u32, slot: u32) -> u32 {
    if save != 0
        && let Some(p) = pointer(slot)
    {
        return p;
    }
    original!(save, slot)
}

#[forge::hook(offset = 0x146ba0)]
unsafe fn present(save: u32, kind: u32, slot: u32) -> u32 {
    if kind == 0 && available(slot) {
        return u32::from(parts(&get(slot)) != [u16::MAX; 7]);
    }
    original!(save, kind, slot)
}

#[forge::hook(offset = 0x147e10)]
unsafe fn any_set(save: u32, kind: u32) -> u32 {
    if kind == 0
        && CHARACTER.with(|p| {
            p.equipment_sets.values().any(|set| {
                set.details.is_some()
                    && set
                        .resolved(&p.equipment_box)
                        .is_some_and(|parts| parts != [u16::MAX; 7])
            })
        })
    {
        return 1;
    }
    original!(save, kind)
}

#[forge::hook(offset = 0x147ed8)]
unsafe fn any_name(save: u32, kind: u32) -> u32 {
    let blank = Name::from_record(&empty());
    if kind == 0
        && CHARACTER.with(|p| {
            p.equipment_sets
                .values()
                .any(|v| v.details.is_some() && v.name.is_some() && v.name != blank)
        })
    {
        return 1;
    }
    original!(save, kind)
}

#[forge::hook(offset = 0x147f94)]
unsafe fn named(save: u32, kind: u32, slot: u32) -> u32 {
    if kind == 0 && available(slot) {
        if get(slot)[0] == 0 {
            return 0;
        }
        return with_native(save, slot, false, |i| original!(save, kind, i));
    }
    original!(save, kind, slot)
}

#[forge::hook(offset = 0x148044)]
unsafe fn rename(save: u32, kind: u32, slot: u32, name: u32) -> u32 {
    if kind == 0 && available(slot) && name != 0 {
        let mut data = get(slot);
        set_name(&mut data, name);
        let changed = CHARACTER.with(|p| {
            if let Some(v) = p.equipment_sets.get_mut(&(slot as u8)) {
                v.name = Name::from_record(&data);
                true
            } else {
                false
            }
        });
        if !changed {
            crate::equipment::sets::capture(save, slot, &data, 0, None);
        }
        return save;
    }
    original!(save, kind, slot, name)
}

#[forge::hook(offset = 0x146424)]
unsafe fn can_apply(save: u32, slot: u32) -> u32 {
    with_loadout(save, slot, |i| original!(save, i))
}
#[forge::hook(offset = 0x1474fc)]
unsafe fn compare(save: u32, slot: u32) -> u32 {
    with_loadout(save, slot, |i| original!(save, i))
}

#[forge::hook(offset = 0x7182f4)]
unsafe fn controller(owner: u32) -> u32 {
    // Unlike item sets and prowler sets, hunter sets use owner +720.
    if crate::save::character_loaded() && unsafe { read::<u16>(owner, 742) } == 0x0801 {
        let count = CHARACTER.with(|p| layout::set_count(p)) as u16;
        // Keep the current page until the player backs out after a deletion.
        let current = unsafe { read::<u16>(owner, 744) }.min((SETS / 8 - 1) as u16);
        let pages = (count / 8).max(current + 1);
        unsafe {
            set(owner, 746, pages);
            set(owner, 748, pages * 8);
        }
    }
    original!(owner)
}

pub(super) fn install(base: u32) {
    forge::install_hook!(base, lookup);
    forge::install_hook!(base, present);
    forge::install_hook!(base, any_set);
    forge::install_hook!(base, any_name);
    forge::install_hook!(base, named);
    forge::install_hook!(base, rename);
    forge::install_hook!(base, can_apply);
    forge::install_hook!(base, compare);
    forge::install_hook!(base, controller);
}
