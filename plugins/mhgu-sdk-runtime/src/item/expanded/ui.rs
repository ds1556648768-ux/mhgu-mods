//! Only the bound 10x10 item cursor is virtual. GU interprets the keys, then
//! we restore physical indices before its caller touches the fixed slot arrays.
use super::*;

#[derive(Default)]
pub(super) struct Grid {
    cursor: u32,
    bank: usize,
    held: [usize; 2],
    pub(super) last_lookup: usize,
    filter: Option<(u32, u32)>,
    pub(super) dirty: bool,
}

fn unlocked() -> usize {
    let capacity: unsafe extern "C" fn() -> usize =
        unsafe { core::mem::transmute(forge::mem::text_addr() + 0x198f04) };
    (unsafe { capacity() } / PAGE).clamp(10, RETAIL_SLOTS / PAGE)
}

impl Session {
    pub(super) fn reveal(&mut self, page: usize) -> usize {
        let [a, b] = self.ui.held;
        let filter_page = match self.ui.filter {
            Some((3 | 6, index)) => index as usize / PAGE,
            _ => 0,
        };
        let pinned = [self.ui.bank, a, b, filter_page, self.ui.last_lookup];
        let map = self.pages.map;
        let bank = self.pages.reveal(page, unlocked(), &pinned);
        if map != self.pages.map {
            self.display();
            self.write_preview();
            self.ui.dirty = true;
        }
        bank
    }

    fn page_count(&self) -> u16 {
        pages::page_count(&self.pages.slots, unlocked() as u16)
    }

    fn select(&mut self, logical: usize, count: u16) {
        self.ui.bank = self.reveal(logical.min(usize::from(count - 1)));
        write_cursor(self.ui.cursor, self.ui.bank as u16, unlocked() as u16);
    }
}

fn write_cursor(cursor: u32, page: u16, count: u16) {
    unsafe {
        set(cursor, 24, page);
        set(cursor, 26, count);
        set(cursor, 28, count * PAGE as u16);
    }
}

#[forge::hook(offset = 0x199e98)]
unsafe fn filter(p: u32, mode: u32, arg: u32) -> u32 {
    let result = original!(p, mode, arg);
    if p == owner() {
        ACTIVE.with(|active| {
            if let Some(s) = active {
                s.ui.filter = Some((mode, arg));
                s.ui.dirty = false;
            }
        });
    }
    result
}

// Re-evaluate GU's own selection mask (including recipes and pouch checks)
// after a bank changes. Never call back into the hooked function under ACTIVE.
fn refresh_filter() {
    let request = ACTIVE.with(|active| {
        let s = active.as_ref()?;
        s.ui.filter.filter(|_| s.ui.dirty)
    });
    if let Some((mode, arg)) = request {
        unsafe { gu!(0x199e98, owner(), mode, arg) };
    }
}

#[forge::hook(offset = 0x5b9d88)]
unsafe fn bind(panel: u32, cursor: u32, other: u32, mode: u32, selection: u32) -> u32 {
    let result = original!(panel, cursor, other, mode, selection);
    with_box(owner(), |s| {
        if mode > 5 || cursor == 0 || unsafe { read::<u16>(cursor, 22) } != 0x0a0a {
            s.ui.cursor = 0;
            return;
        }
        let pos = unsafe { read::<u16>(cursor, 24) } as usize;
        if s.ui.cursor != cursor {
            s.ui.cursor = cursor;
            s.ui.held = [0; 2];
            if s.pages.map != IDENTITY {
                s.pages.map = IDENTITY;
                s.display();
                s.ui.dirty = true;
            }
        }
        s.select(s.pages.map.get(pos).copied().unwrap_or(0), s.page_count());
    });
    refresh_filter();
    result
}

#[forge::hook(offset = 0x5530b8)]
unsafe fn input(cursor: u32, keys: u32) -> u32 {
    let bound = ACTIVE.with(|active| active.as_ref().is_some_and(|s| s.ui.cursor == cursor));
    if !bound || cursor == 0 || unsafe { read::<u16>(cursor, 22) } != 0x0a0a {
        return original!(cursor, keys);
    }
    let count = with_box(owner(), |s| {
        let count = s.page_count();
        let pos = unsafe { read::<u16>(cursor, 24) } as usize;
        let logical = s.pages.map.get(pos).copied().unwrap_or(0);
        write_cursor(cursor, (logical as u16).min(count - 1), count);
        count
    });
    let result = original!(cursor, keys);
    if let Some(count) = count {
        let page = unsafe { read::<u16>(cursor, 24) };
        with_box(owner(), |s| s.select(usize::from(page), count));
        refresh_filter();
    }
    result
}

// The page label reads its own cursor reference and can outlive this frame.
static LABEL: Shared<[u32; 10]> = Shared::new([0; 10]);

fn refresh(panel: u32, cursor: u32, preview: bool) -> Option<usize> {
    if cursor == 0 || unsafe { read::<u16>(cursor, 22) } != 0x0a0a {
        return None;
    }
    with_box(owner(), |s| {
        if s.ui.cursor != cursor {
            return None;
        }
        s.ui.held = [100, 104].map(|offset| unsafe {
            let ptr = read::<u32>(panel, offset);
            if ptr == 0 {
                0
            } else {
                usize::from(read::<u16>(ptr, 0)) / PAGE
            }
        });
        let pos = unsafe { read::<u16>(cursor, 24) } as usize;
        let count = s.page_count();
        s.select(s.pages.map.get(pos).copied().unwrap_or(0), count);
        if preview && s.preview.is_none() {
            s.preview();
        }
        if !preview {
            s.preview = None;
        }
        let view = unsafe { read::<u32>(panel, 92) };
        if view != 0 {
            LABEL.with(|label| unsafe {
                *label = read(cursor, 0);
                write_cursor(
                    label.as_mut_ptr() as u32,
                    s.pages.map[s.ui.bank] as u16,
                    count,
                );
                set(view, 124, label.as_ptr() as u32);
            });
        }
        let (x, y) = unsafe { (read::<u8>(cursor, 20), read::<u8>(cursor, 21)) };
        Some(s.ui.bank * PAGE + usize::from(y) * 10 + usize::from(x))
    })
    .flatten()
}

#[forge::hook(offset = 0x5b8014)]
unsafe fn draw(panel: u32, preview: u32) -> u32 {
    let cursor = unsafe { read::<u32>(panel, 88) };
    let index = refresh(panel, cursor, preview != 0);
    refresh_filter();
    let result = original!(panel, preview);
    if let Some(i) = index
        && preview == 0
        && unsafe { read::<u32>(panel, 84) } == 1
    {
        counts(panel, i, 6, 2, 4, 16.);
    }
    result
}

#[forge::hook(offset = 0x5b87fc)]
unsafe fn detail(panel: u32, row: u32, slot: u32) -> u32 {
    let result = original!(panel, row, slot);
    if row != 0 && unsafe { read::<u32>(panel, 84) } == 2 {
        counts(panel, slot as usize, 11, 11, 15, 24.);
    }
    result
}

fn counts(panel: u32, index: usize, group: u32, part: u32, mark: u32, width: f32) {
    if index >= RETAIL_SLOTS {
        return;
    }
    let Some((n, total)) = with_box(owner(), |s| {
        let [id, n] = s.pages.slots[s.pages.map[index / PAGE] * PAGE + index % PAGE];
        (u32::from(n), s.quantity(id))
    }) else {
        return;
    };
    if n == 0 {
        return;
    }
    unsafe {
        let palette = read::<u32>(forge::mem::text_addr(), 0x1899458);
        for (field, value, red) in [
            (part, n, n == u32::from(STACK)),
            (
                part + 1,
                total.min(u32::from(STACK)),
                total > u32::from(STACK),
            ),
        ] {
            gu!(0x56fde0, panel, group, field, value, 0, 0);
            let tint = gu!(0x560e90, palette, if red { 3 } else { 0 });
            gu!(0x56e6fc, panel, group, field, tint);
        }
        // Move the separate multiplication sign with the right-aligned digits.
        let layout = read::<u32>(panel, 36);
        if layout == 0 {
            return;
        }
        let number = gu!(0x545ce8, layout, group, part);
        let sign = gu!(0x545ce8, layout, group, mark);
        if number > 128 && sign > 128 {
            let x = read::<f32>(number, 0) - width - 2. - 11. * (n.ilog10() + 1) as f32;
            let xy = [x, read::<f32>(sign, 4)];
            gu!(0x545d60, layout, group, mark, xy.as_ptr() as u32);
        }
    }
}

pub(super) fn install(base: u32) {
    forge::install_hook!(base, filter);
    forge::install_hook!(base, bind);
    forge::install_hook!(base, input);
    forge::install_hook!(base, draw);
    forge::install_hook!(base, detail);
}
