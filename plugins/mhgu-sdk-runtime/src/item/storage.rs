//! Preserve full item IDs alongside GU's 12-bit box and pouch streams.
use super::runtime::{mark_acquired, registered, visible_in_box};
use crate::save::{CHARACTER, CharacterData, SavedCustomItem};
use alloc::vec::Vec;
use core::{
    slice,
    sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed},
};
use mhgu_sdk::{item::is_valid_custom_item_id, sync::Shared};

// With expansion off, GU may have filled every base slot while a custom item
// definition was absent. Preserve bases that could not be presented this load.
static UNPLACED_BOX: Shared<Vec<SavedCustomItem>> = Shared::new(Vec::new());

#[derive(Clone, Copy)]
enum Store {
    Box,
    Pouch,
}

impl Store {
    fn visible(self, id: u16) -> bool {
        match self {
            Self::Box => visible_in_box(id),
            Self::Pouch => registered(id),
        }
    }

    fn len(self) -> usize {
        match self {
            Self::Box => 2300,
            Self::Pouch => 32,
        }
    }
    fn records(self, data: &mut CharacterData) -> &mut Vec<SavedCustomItem> {
        match self {
            Self::Box => &mut data.custom_items,
            Self::Pouch => &mut data.custom_pouch,
        }
    }
    fn pending(self) -> &'static AtomicU32 {
        match self {
            Self::Box => &PENDING_BOX,
            Self::Pouch => &PENDING_POUCH,
        }
    }

    unsafe fn save(self, owner: u32, serialize: impl FnOnce() -> u32) -> u32 {
        let ptr = (owner + 26) as *mut [u16; 2];
        let mut stripped = Vec::new();
        for (slot, stack) in unsafe { slice::from_raw_parts_mut(ptr, self.len()) }
            .iter_mut()
            .enumerate()
        {
            let [item_id, count] = *stack;
            if is_valid_custom_item_id(item_id) && count > 0 {
                stripped.push(SavedCustomItem {
                    slot: slot as u16,
                    item_id,
                    count,
                });
                *stack = [0; 2];
            }
        }
        CHARACTER.with(|data| {
            let saved = self.records(data);
            saved.retain(|e| {
                !self.visible(e.item_id)
                    && !stripped
                        .binary_search_by_key(&e.slot, |s| s.slot)
                        .is_ok_and(|i| stripped[i].item_id == e.item_id)
            });
            if matches!(self, Self::Box) {
                UNPLACED_BOX.with(|items| saved.extend_from_slice(items));
            }
            saved.extend(stripped.iter().map(|s| SavedCustomItem {
                count: s.count.min(99),
                ..*s
            }));
        });
        let result = serialize();
        for item in stripped {
            unsafe {
                ptr.add(usize::from(item.slot))
                    .write([item.item_id, item.count])
            };
        }
        result
    }

    fn restore(self, owner: u32) {
        if matches!(self, Self::Box) {
            UNPLACED_BOX.with(Vec::clear);
            if super::expanded::restore(owner) {
                return;
            }
        }
        let slots = unsafe { slice::from_raw_parts_mut((owner + 26) as *mut [u16; 2], self.len()) };
        CHARACTER.with(|data| {
            for item in self
                .records(data)
                .iter()
                .filter(|e| self.visible(e.item_id))
            {
                let index = usize::from(item.slot);
                let target = match slots.get(index) {
                    Some([0, _]) => index,
                    _ => match slots.iter().position(|s| s[0] == 0) {
                        Some(index) => index,
                        None => {
                            if matches!(self, Self::Box) {
                                UNPLACED_BOX.with(|items| items.push(*item));
                            }
                            continue;
                        }
                    },
                };
                slots[target] = [item.item_id, item.count];
                if registered(item.item_id) {
                    mark_acquired(item.item_id);
                }
            }
        });
    }

    fn loaded(self, owner: u32) {
        if SELECTING.load(Relaxed) {
            self.pending().store(owner, Relaxed);
        } else {
            self.restore(owner);
        }
    }
}

// During a character switch GU can deserialize both containers before the SDK
// has selected the new sidecar. Only restore the containers just read by GU.
static SELECTING: AtomicBool = AtomicBool::new(false);
static PENDING_BOX: AtomicU32 = AtomicU32::new(0);
static PENDING_POUCH: AtomicU32 = AtomicU32::new(0);

pub(crate) fn during_character_load(f: impl FnOnce() -> u32) -> u32 {
    UNPLACED_BOX.with(Vec::clear);
    super::expanded::clear();
    let previous = SELECTING.swap(true, Relaxed);
    let result = f();
    SELECTING.store(previous, Relaxed);
    result
}

pub(crate) fn finish_character_load() {
    super::runtime::prepare_box();
    for store in [Store::Box, Store::Pouch] {
        let owner = store.pending().swap(0, Relaxed);
        if owner != 0 {
            store.restore(owner);
        }
    }
}

#[forge::hook(offset = 0x19a55c)]
unsafe fn box_save(owner: u32, stream: u32) -> u32 {
    let projected = crate::item::expanded::project(owner);
    let result = unsafe { Store::Box.save(owner, || original!(owner, stream)) };
    if projected {
        crate::item::expanded::resume(owner);
    }
    result
}
#[forge::hook(offset = 0x19a4ec)]
unsafe fn box_load(owner: u32, stream: u32) -> u32 {
    let result = original!(owner, stream);
    Store::Box.loaded(owner);
    result
}
#[forge::hook(offset = 0x19e180)]
unsafe fn pouch_save(owner: u32, stream: u32) -> u32 {
    unsafe { Store::Pouch.save(owner, || original!(owner, stream)) }
}
#[forge::hook(offset = 0x19e0ac)]
unsafe fn pouch_load(owner: u32, stream: u32) -> u32 {
    let result = original!(owner, stream);
    Store::Pouch.loaded(owner);
    result
}

pub(super) fn install_box(base: u32) {
    forge::install_hook!(base, box_save);
    forge::install_hook!(base, box_load);
}

pub(super) fn install(base: u32) {
    forge::install_hook!(base, pouch_save);
    forge::install_hook!(base, pouch_load);
}
