//! GU directly reads and edits an array of 23 pages. Only the cursor's page
//! number is virtual; indices handed back to the engine always stay physical.
use alloc::vec::Vec;

pub(super) const PAGE: usize = 100;
pub(super) const RETAIL_SLOTS: usize = 2300;
pub(super) const RETAIL_STACK: u16 = 99;
pub(super) const SLOTS: usize = 10_000;
pub(super) const STACK: u16 = 9999;
pub(super) type Stack = [u16; 2];
// Preferred logical slot, item ID, quantity not represented by the base.
pub(crate) type Extra = [u16; 3];

pub(crate) fn valid_extra(&[index, id, n]: &Extra) -> bool {
    usize::from(index) < SLOTS && id != 0 && id != u16::MAX && (1..=STACK).contains(&n)
}

const BANKS: usize = RETAIL_SLOTS / PAGE;
pub(super) const IDENTITY: [usize; BANKS] = {
    let mut map = [0; BANKS];
    let mut i = 0;
    while i < BANKS {
        map[i] = i;
        i += 1;
    }
    map
};

#[derive(Clone)]
pub(super) struct Pages {
    pub slots: Vec<Stack>,
    pub map: [usize; BANKS],
}

impl Pages {
    /// On a save-only copy, reserve the part of a displayed stack that
    /// belongs to the pouch. Prefer unplaced quantities over visible slots.
    pub fn reserve_pouch(&mut self, deferred: &mut [Extra], id: u16, count: u16) -> u16 {
        let mut left = count;
        for [_, item, n] in deferred.iter_mut().rev() {
            if *item == id {
                let taken = left.min(*n);
                *n -= taken;
                left -= taken;
            }
        }
        for slot in self.slots.iter_mut().rev() {
            if left == 0 {
                break;
            }
            if slot[0] == id {
                let taken = left.min(slot[1]);
                slot[1] -= taken;
                left -= taken;
                if slot[1] == 0 {
                    slot[0] = 0;
                }
            }
        }
        count - left
    }

    pub fn capture(&mut self, native: &[Stack]) {
        for (&page, source) in self.map.iter().zip(native.chunks_exact(PAGE)) {
            self.slots[page * PAGE..][..PAGE].copy_from_slice(source);
        }
    }

    pub fn display(&self, native: &mut [Stack]) {
        for (&page, target) in self.map.iter().zip(native.chunks_exact_mut(PAGE)) {
            target.copy_from_slice(&self.slots[page * PAGE..][..PAGE]);
        }
    }

    /// Keep page 0, the cursor and the pending move/combination sources resident.
    /// If an unlocked bank needs a page from a locked bank, swap the two;
    /// otherwise capture() would read the same logical page twice.
    pub fn reveal(&mut self, page: usize, unlocked: usize, pinned: &[usize]) -> usize {
        let resident = self.map.iter().position(|&i| i == page);
        if let Some(i) = resident
            && i < unlocked
        {
            return i;
        }
        let bank = (1..unlocked).rev().find(|i| !pinned.contains(i)).unwrap();
        if let Some(other) = resident {
            self.map.swap(bank, other);
        } else {
            self.map[bank] = page;
        }
        bank
    }

    /// Write the base in logical order even when the last bank shows an extra page.
    /// The regular custom-item serializer handles its part of this base afterwards.
    pub fn split(&self, native: &mut [Stack], extra: &mut Vec<Extra>) {
        for (index, &[id, n]) in self.slots.iter().enumerate() {
            let mut saved = 0;
            if let Some(target) = native.get_mut(index) {
                saved = n.min(RETAIL_STACK);
                *target = [id, saved];
            }
            if n > saved {
                extra.push([index as u16, id, n - saved]);
            }
        }
    }
}

/// Fill matching stacks before empty slots. Record the destination for GU's cursor.
fn fill(slots: &mut [Stack], id: u16, left: &mut u32) -> (u16, bool) {
    for target in [id, 0] {
        for (index, slot) in slots.iter_mut().enumerate() {
            if slot[0] != target || slot[1] >= STACK {
                continue;
            }
            let n = (*left).min(u32::from(STACK - slot[1]));
            *slot = [id, slot[1] + n as u16];
            *left -= n;
            if *left == 0 {
                return (index as u16, target != 0);
            }
        }
    }
    (u16::MAX, false)
}

pub(super) fn restore(slots: &mut [Stack], extra: &mut [Extra]) {
    // Reserve every still-valid original position before relocating conflicts.
    // Otherwise a displaced stack could steal another stack's empty home.
    for [index, id, count] in &mut *extra {
        if let Some(slot) = slots.get_mut(*index as usize)
            && (slot[0] == 0 || slot[0] == *id)
        {
            let n = (*count).min(STACK.saturating_sub(slot[1]));
            *slot = [*id, slot[1] + n];
            *count -= n;
        }
    }
    for [_, id, count] in extra {
        if *count != 0 {
            let mut left = u32::from(*count);
            fill(slots, *id, &mut left);
            *count = left as u16;
        }
    }
}

pub(super) fn deposit(slots: &mut [Stack], id: u16, mut amount: u32) -> (u16, bool) {
    fill(slots, id, &mut amount)
}

pub(super) fn page_count(slots: &[Stack], unlocked: u16) -> u16 {
    // Keep native pages, and make the next page available for manual moves.
    let used = slots.iter().rposition(|s| s[0] != 0).map_or(0, |i| i + 1);
    ((used / PAGE + 1).min(slots.len() / PAGE) as u16).max(unlocked)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pouch_projection_reserves_overflow_before_debiting_box_slots() {
        let mut pages = Pages {
            slots: vec![[5000, 9999], [2, 50], [5000, 9999]],
            map: IDENTITY,
        };
        let mut extra = [[0, 5000, 5], [1, 2, 7]];
        assert_eq!(pages.reserve_pouch(&mut extra, 5000, 12), 12);
        assert_eq!(extra, [[0, 5000, 0], [1, 2, 7]]);
        assert_eq!(pages.slots, [[5000, 9999], [2, 50], [5000, 9992]]);
        pages.slots[0] = [0, 0];
        pages.slots[2][1] = 4;
        assert_eq!(pages.reserve_pouch(&mut extra, 5000, 12), 4);
        assert_eq!(pages.slots[2], [0, 0]);
    }

    #[test]
    fn pending_move_and_native_writes_survive_page_eviction_and_serialization() {
        let mut pages = Pages {
            slots: vec![[0, 0]; 10000],
            map: IDENTITY,
        };
        let mut native = vec![[0, 0]; RETAIL_SLOTS];
        pages.slots[4] = [100, 3000];
        pages.slots[2200] = [77, 7];
        pages.slots[2302] = [1, 9999];
        pages.slots[9999] = [3001, 24];
        let held = pages.reveal(23, 23, &[]);
        let target = pages.reveal(99, 23, &[held, 20]);
        assert_eq!((held, target), (22, 21));
        pages.display(&mut native);
        native.swap(held * PAGE + 2, target * PAGE + 99);
        pages.capture(&native);
        let mut extra = vec![];
        pages.split(&mut native, &mut extra);
        assert_eq!(native[4], [100, 99]);
        assert_eq!(native[2200], [77, 7]);
        assert_eq!(extra, [[4, 100, 2901], [2302, 3001, 24], [9999, 1, 9999]]);
        pages.display(&mut native);
        assert_eq!(native[held * PAGE + 2], [3001, 24]);
        assert_eq!(native[target * PAGE + 99], [1, 9999]);
    }

    #[test]
    fn locked_banks_do_not_clobber_revealed_pages() {
        let mut pages = Pages {
            slots: vec![[0, 0]; 10000],
            map: IDENTITY,
        };
        let mut native = vec![[0, 0]; RETAIL_SLOTS];
        let bank = pages.reveal(10, 10, &[]);
        pages.display(&mut native);
        native[bank * PAGE] = [42, 1];
        pages.capture(&native);
        assert_eq!(pages.slots[1000], [42, 1]);
        assert_eq!(pages.slots[900], [0, 0]);
    }

    #[test]
    fn reenable_after_consumption_and_replacement() {
        let mut slots = [[7, 1], [2, 50], [0, 0]];
        let mut extra = [[0, 1, 2901]];
        restore(&mut slots, &mut extra);
        assert_eq!(slots, [[7, 1], [2, 50], [1, 2901]]);
        assert_eq!(extra[0][2], 0);
    }

    #[test]
    fn restore_reserves_positions_then_fills_remaining_stacks_before_holes() {
        let mut slots = [[7, 1], [0, 0], [1, 9800], [0, 0], [1, 99]];
        let mut extra = [[0, 1, 300], [1, 2, 500], [4, 1, 9900]];
        restore(&mut slots, &mut extra);
        assert_eq!(slots, [[7, 1], [2, 500], [1, 9999], [1, 101], [1, 9999]]);
        assert!(extra.iter().all(|e| e[2] == 0));
    }

    #[test]
    fn repeated_saves_keep_position_and_total_across_all_pages() {
        let mut slots = vec![[0, 0]; SLOTS];
        for (i, slot) in slots.iter_mut().enumerate() {
            if i % 7 != 5 {
                *slot = [1 + (i % 2990) as u16, 1 + (i * 17 % 9999) as u16];
            }
        }
        let original = Pages {
            slots,
            map: IDENTITY,
        };
        let mut base = vec![[0, 0]; RETAIL_SLOTS];
        let mut extra = vec![];
        original.split(&mut base, &mut extra);
        assert!(base.iter().all(|s| s[1] <= RETAIL_STACK));
        assert!(extra.iter().all(valid_extra));
        base.resize(SLOTS, [0, 0]);
        restore(&mut base, &mut extra);
        assert_eq!(base, original.slots);
        assert!(extra.iter().all(|s| s[2] == 0));
    }

    #[test]
    fn full_box_preserves_unplaced_amount() {
        let mut slots = [[2, 99], [1, 9997]];
        let mut extra = [[0, 1, 10]];
        restore(&mut slots, &mut extra);
        assert_eq!(extra, [[0, 1, 8]]);
        assert_eq!(slots, [[2, 99], [1, 9999]]);
    }

    #[test]
    fn add_crosses_native_boundary_and_grows_pages() {
        let mut slots = vec![[1, 9999]; SLOTS];
        slots[2299] = [2, 9998];
        slots[2300..].fill([0, 0]);
        assert_eq!(page_count(&slots, 23), 24);
        assert_eq!(deposit(&mut slots, 2, 8), (2300, false));
        assert_eq!(slots[2299..2301], [[2, 9999], [2, 7]]);
        assert_eq!(deposit(&mut slots, 2, 3), (2300, true));
        slots[9999] = [3, 1];
        assert_eq!(page_count(&slots, 23), 100);
    }
}
