//! GU's item-ID operations must see all pages, including nonresident materials.
use super::*;

impl Session {
    pub(super) fn quantity(&self, id: u16) -> u32 {
        self.pages
            .slots
            .iter()
            .filter(|s| s[0] == id)
            .map(|s| u32::from(s[1]))
            .sum()
    }

    fn room(&self, id: u16, allow_empty: bool) -> u32 {
        if id == 0 || id == u16::MAX || placeholder(id) {
            return 0;
        }
        let mut n = 0;
        let mut free = 0;
        for &[item, count] in &self.pages.slots {
            if item == id {
                n += u32::from(STACK.saturating_sub(count));
            } else if item == 0 {
                free += 1usize;
            }
        }
        if allow_empty {
            n += free.saturating_sub(self.deferred.len()) as u32 * u32::from(STACK);
        }
        n
    }

    fn physical_index(&mut self, slot: usize) -> u32 {
        // Combination recipes can request two indices before using either one.
        let bank = self.reveal(slot / PAGE);
        self.ui.last_lookup = bank;
        (bank * PAGE + slot % PAGE) as u32
    }

    fn find(&mut self, id: u16, mode: Lookup) -> u32 {
        let mut iter = self
            .pages
            .slots
            .iter()
            .enumerate()
            .filter(|(_, s)| s[0] == id);
        let found = match mode {
            Lookup::First => iter.next(),
            Lookup::Last => iter.next_back(),
            Lookup::Smallest => iter.rev().min_by_key(|(_, s)| s[1]),
        };
        match found {
            Some((index, _)) => self.physical_index(index),
            None => 0xffff,
        }
    }
}

enum Lookup {
    First,
    Last,
    Smallest,
}

#[forge::hook(offset = 0x198f90)]
unsafe fn first(p: u32, id: u32) -> u32 {
    with_box(p, |s| s.find(id as u16, Lookup::First)).unwrap_or_else(|| original!(p, id))
}

#[forge::hook(offset = 0x198f44)]
unsafe fn last(p: u32, id: u32) -> u32 {
    with_box(p, |s| s.find(id as u16, Lookup::Last)).unwrap_or_else(|| original!(p, id))
}

#[forge::hook(offset = 0x198fe8)]
unsafe fn smallest(p: u32, id: u32) -> u32 {
    with_box(p, |s| s.find(id as u16, Lookup::Smallest)).unwrap_or_else(|| original!(p, id))
}

#[forge::hook(offset = 0x199048)]
unsafe fn quantity(p: u32, id: u32) -> u32 {
    with_box(p, |s| s.quantity(id as u16)).unwrap_or_else(|| original!(p, id))
}

#[forge::hook(offset = 0x1996d4)]
unsafe fn contains(p: u32, id: u32) -> u32 {
    with_box(p, |s| {
        u32::from(s.pages.slots.iter().any(|slot| u32::from(slot[0]) == id))
    })
    .unwrap_or_else(|| original!(p, id))
}

#[forge::hook(offset = 0x199390)]
unsafe fn space(p: u32, id: u32) -> u32 {
    with_box(p, |s| s.room(id as u16, true).min(u32::from(STACK)))
        .unwrap_or_else(|| original!(p, id))
}

#[forge::hook(offset = 0x199934)]
unsafe fn empty(p: u32) -> u32 {
    with_box(p, |s| {
        s.pages
            .slots
            .iter()
            .filter(|slot| slot[0] == 0)
            .count()
            .saturating_sub(s.deferred.len()) as u32
    })
    .unwrap_or_else(|| original!(p))
}

#[forge::hook(offset = 0x1999b4)]
unsafe fn needs_slot(p: u32, id: u32, n: u32) -> u32 {
    with_box(p, |s| u32::from(n > s.room(id as u16, false))).unwrap_or_else(|| original!(p, id, n))
}

fn deposit(p: u32, id: u32, n: u32, cursor: u32, remainder: Option<u32>) -> Option<u32> {
    let code = with_box(p, |s| {
        let valid = id > 0
            && id < u32::from(u16::MAX)
            && (id < u32::from(NATIVE_ITEM_COUNT) || registered(id as u16));
        let accepted = if valid {
            n.min(s.room(id as u16, true))
        } else {
            0
        };
        if let Some(out) = remainder {
            if out != 0 {
                unsafe { set(out, 0, n - accepted) };
            }
            if accepted == 0 {
                return 8;
            }
        } else if !valid || n == 0 {
            return 7;
        } else if accepted < n {
            return 5;
        }
        let (index, merged) = pages::deposit(&mut s.pages.slots, id as u16, accepted);
        let index = usize::from(index);
        if index >= s.pages.slots.len() {
            return 5;
        }
        if cursor != 0 {
            let physical = s.physical_index(index);
            unsafe { set(cursor, 0, physical) };
        }
        s.display();
        u32::from(merged)
    })?;
    if code <= 1 {
        unsafe { gu!(0x1943d4, item_data(), id) };
    }
    Some(code)
}

#[forge::hook(offset = 0x1990dc)]
unsafe fn put(p: u32, id: u32, n: u32, out: u32) -> u32 {
    deposit(p, id, n, out, None).unwrap_or_else(|| original!(p, id, n, out))
}

#[forge::hook(offset = 0x19945c)]
unsafe fn partial(p: u32, id: u32, n: u32, out: u32, rest: u32) -> u32 {
    deposit(p, id, n, out, Some(rest)).unwrap_or_else(|| original!(p, id, n, out, rest))
}

#[forge::hook(offset = 0x1995b4)]
unsafe fn take(p: u32, id: u32, n: u32) -> u32 {
    with_box(p, |s| {
        let mut left = n;
        let mut result = RETAIL_SLOTS as u32;
        for slot in &mut s.pages.slots {
            if u32::from(slot[0]) != id {
                continue;
            }
            let count = u32::from(slot[1]);
            if count > left {
                result = count - left;
                slot[1] = result as u16;
                break;
            }
            left -= count;
            *slot = [0, 0];
            if left == 0 {
                result = count;
                break;
            }
        }
        s.display();
        result
    })
    .unwrap_or_else(|| original!(p, id, n))
}

// GU 550110 also counts all items of type 3 across the pouch and box.
#[forge::hook(offset = 0x199a58)]
unsafe fn type_three_count(p: u32) -> u32 {
    with_box(p, |s| {
        s.pages
            .slots
            .iter()
            .filter(|slot| slot[0] != 0 && unsafe { gu!(0x550148, u32::from(slot[0])) } != 0)
            .map(|slot| u32::from(slot[1]))
            .sum()
    })
    .unwrap_or_else(|| original!(p))
}

// Preserve GU's shop limits, special item 93 and infinite-stock flag.
fn shop_value(s: &Session, id: u16, buying: bool) -> u32 {
    if id == 0 || (buying && id == 93) {
        return 0;
    }
    let row = item_row(id);
    if row == 0 {
        return 0;
    }
    let held = s.quantity(id);
    if held > 0 && unsafe { read::<u8>(row, 23) } != 0 {
        return if buying { 0 } else { 999 };
    }
    if buying { s.room(id, true) } else { held }.min(999)
}

#[forge::hook(offset = 0x19974c)]
unsafe fn stock(p: u32, id: u32) -> u32 {
    with_box(p, |s| shop_value(s, id as u16, false)).unwrap_or_else(|| original!(p, id))
}

#[forge::hook(offset = 0x199830)]
unsafe fn shop(p: u32, id: u32) -> u32 {
    with_box(p, |s| shop_value(s, id as u16, true)).unwrap_or_else(|| original!(p, id))
}

pub(super) fn install(base: u32) {
    forge::install_hook!(base, type_three_count);
    forge::install_hook!(base, first);
    forge::install_hook!(base, last);
    forge::install_hook!(base, smallest);
    forge::install_hook!(base, quantity);
    forge::install_hook!(base, contains);
    forge::install_hook!(base, space);
    forge::install_hook!(base, empty);
    forge::install_hook!(base, needs_slot);
    forge::install_hook!(base, put);
    forge::install_hook!(base, partial);
    forge::install_hook!(base, take);
    forge::install_hook!(base, stock);
    forge::install_hook!(base, shop);
}
