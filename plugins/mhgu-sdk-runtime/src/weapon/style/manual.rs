//! GU 1.4 Hunter's Notes style rows and pause manual reader.
use super::{Entry, entries, registered_entries, registered_entry};
use crate::weapon::{Information, NATIVE_MENU_ORDER};
use alloc::{boxed::Box, ffi::CString, vec::Vec};
use core::{
    ffi::CStr,
    sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed},
};
use mhgu_sdk::weapon::style::manual;

pub(super) struct Page {
    body: CString,
    heading: CString,
    rows: Vec<(CString, CString)>,
}

impl Page {
    fn parse(block: &str) -> Option<Self> {
        let mut text = alloc::string::String::from(block);
        for (key, icon) in [
            ("{X}", "PAD_X"),
            ("{A}", "PAD_A"),
            ("{B}", "PAD_B"),
            ("{R}", "PAD_R"),
            ("{Y}", "PAD_Y"),
            ("{ZL}", "PAD_ZL"),
            ("{ZR}", "PAD_ZR"),
            ("{ANALOG}", "ANALOG"),
            ("{ANALOG_U}", "ANALOG_U"),
            ("{ANALOG_D}", "ANALOG_D"),
            ("{ANALOG_L}", "ANALOG_L"),
            ("{ANALOG_R}", "ANALOG_R"),
        ] {
            if text.contains(key) {
                text = text.replace(
                    key,
                    &alloc::format!("<SIZE 28><COL E6E6E6FF><ICON {icon}></COL></SIZE>"),
                );
            }
        }
        let mut lines = text.lines();
        let heading = CString::new(lines.next()?).ok()?;
        let mut rows = Vec::new();
        if text.contains('\t') {
            for line in lines {
                let (input, action) = line.split_once('\t')?;
                if input.is_empty() || action.is_empty() || action.contains('\t') || rows.len() == 9
                {
                    return None;
                }
                rows.push((CString::new(input).ok()?, CString::new(action).ok()?));
            }
        }
        let body = CString::new(text.replace('\t', "　").replace('\n', "\r\n")).ok()?;
        Some(Self {
            body,
            heading,
            rows,
        })
    }
}

unsafe extern "C" fn bind(id: u32, data: *const u8, len: usize) -> bool {
    let Some(entry) = registered_entry(id) else {
        return false;
    };
    if data.is_null() || len == 0 || len > isize::MAX as usize {
        return false;
    }
    let Ok(text) = core::str::from_utf8(unsafe { core::slice::from_raw_parts(data, len) }) else {
        return false;
    };
    let normalized = text.replace("\r\n", "\n");
    let Some(pages) = normalized
        .trim()
        .split("\n\n")
        .map(Page::parse)
        .collect::<Option<Vec<_>>>()
    else {
        return false;
    };
    if pages.len() > 255 {
        return false;
    }
    entry.manual.with(|slot| {
        if slot.is_some() {
            return false;
        }
        *slot = Some(Box::leak(pages.into_boxed_slice()));
        true
    })
}

type Book = (&'static Entry, &'static [Page]);
fn book(e: &'static Entry) -> Option<Book> {
    e.manual.with(|pages| pages.map(|p| (e, p)))
}

const ROWS: [u32; 8] = [9, 10, 11, 12, 13, 16, 15, 14];
const FIRST_EXTENSION: u8 = 15; // Row 14 is the Palico manual.
fn extension_books() -> impl Iterator<Item = Book> {
    registered_entries()
        .filter(|entry| entry.kind.is_some())
        .filter_map(book)
}
fn stock_styles(index: u8) -> usize {
    match index {
        0..=13 => 6,
        14 => 2,
        _ => 0,
    }
}
fn books(index: u8) -> impl Iterator<Item = Book> {
    NATIVE_MENU_ORDER
        .get(usize::from(index))
        .into_iter()
        .flat_map(|&w| entries(w))
        .filter_map(book)
        .chain(
            index
                .checked_sub(FIRST_EXTENSION)
                .and_then(|i| extension_books().nth(usize::from(i))),
        )
}

unsafe fn get<T: Copy>(p: u32, offset: u32) -> T {
    unsafe { ((p + offset) as *const T).read_unaligned() }
}
unsafe fn put<T>(p: u32, offset: u32, value: T) {
    unsafe { ((p + offset) as *mut T).write_unaligned(value) };
}
macro_rules! gu {
    ($offset:expr $(, $arg:expr)*) => {{
        let f: unsafe extern "C" fn($(gu!(@word $arg)),*) -> u32 =
            core::mem::transmute(forge::mem::text_addr() + $offset);
        f($($arg),*)
    }};
    (@word $arg:expr) => { u32 };
}
unsafe fn cursor_value(cursor: u32, method: u32) -> usize {
    unsafe {
        let f: unsafe extern "C" fn(u32) -> u32 =
            core::mem::transmute(get::<u32>(get(cursor, 0), method));
        f(cursor) as usize
    }
}

#[forge::hook(offset = 0x5b1294)]
unsafe fn notes_count(panel: u32) -> u32 {
    let result = original!(panel);
    unsafe {
        let count = match get::<u8>(panel, 88) {
            1 => usize::from(FIRST_EXTENSION) + extension_books().count(),
            2 => {
                let index = get(get(panel, 92), 1);
                stock_styles(index) + books(index).count()
            }
            _ => return result,
        };
        put(panel, 80, count.min(255) as u8);
    }
    result
}

#[forge::hook(offset = 0x5b0f70)]
unsafe fn notes_list(panel: u32) -> u32 {
    unsafe {
        let total = get::<u8>(panel, 80);
        let phase = get::<u8>(panel, 88);
        let index = get(get(panel, 92), 1);
        let stock = match phase {
            1 => usize::from(FIRST_EXTENSION),
            2 => stock_styles(index),
            _ => return original!(panel),
        };
        if usize::from(total) <= stock {
            return original!(panel);
        }
        let first = 8 * cursor_value(get(panel, 76), 36);
        // GU subtracts first from the count with unsigned arithmetic.
        put(panel, 80, stock.max(first) as u8);
        let result = original!(panel);
        put(panel, 80, total);
        let layout = get(panel, 36);
        for (offset, row) in ROWS.iter().enumerate() {
            let Some(extra) = (first + offset).checked_sub(stock) else {
                continue;
            };
            let Some((entry, _)) = (if phase == 1 {
                extension_books().nth(extra)
            } else {
                books(index).nth(extra)
            }) else {
                break;
            };
            gu!(0x54533c, layout, *row, 1);
            gu!(0x56e530, panel, *row, 1, 1);
            let color = gu!(0x550354, 1, 0, 0, 0);
            gu!(0x56e6fc, panel, *row, 1, color);
            let label = if phase == 1 {
                gu!(0x56e538, panel, *row, 1_000_052);
                gu!(
                    0x56e6a8,
                    panel,
                    *row,
                    2,
                    0,
                    u32::from(entry.kind.unwrap().icon)
                );
                entry.weapon_name.unwrap()
            } else {
                gu!(0x56e538, panel, *row, 1_000_051);
                entry.name.as_c_str()
            };
            gu!(0x56e808, panel, *row, 1, label.as_ptr() as u32);
        }
        result
    }
}

unsafe fn detail_book(panel: u32) -> Option<Book> {
    unsafe {
        if get::<u8>(panel, 83) != 255 {
            return None;
        }
        let index = get(panel, 81);
        let row = usize::from(get::<u8>(panel, 82)).checked_sub(stock_styles(index))?;
        books(index).nth(row)
    }
}

#[forge::hook(offset = 0x646a3c)]
unsafe fn notes_pages(panel: u32, cursor: u32) -> u32 {
    unsafe {
        let Some((_, pages)) = detail_book(panel) else {
            return original!(panel, cursor);
        };
        put(panel, 76, cursor);
        put(panel, 80, pages.len() as u8);
        gu!(0x54edec, cursor, 1, 0, 0);
        gu!(0x54ee34, cursor, pages.len() as u32, 10);
        let arrows: u32 = get(panel, 84);
        put(arrows, 124, cursor);
        gu!(0x600de4, arrows, 1)
    }
}

#[forge::hook(offset = 0x646ad0)]
unsafe fn notes_draw(panel: u32) -> u32 {
    unsafe {
        let Some((entry, pages)) = detail_book(panel) else {
            return original!(panel);
        };
        let layout = get(panel, 36);
        let cursor = get(panel, 76);
        let page = cursor_value(cursor, 36).min(pages.len() - 1);
        let index = u32::from(get::<u8>(panel, 81));
        gu!(0x65eb68, 0);
        gu!(0x54533c, layout, 0x27, 1);
        gu!(0x56e538, panel, 0x27, 1_000_006);
        let (weapon, icon) = if let (Some(name), Some(kind)) = (entry.weapon_name, entry.kind) {
            (name.as_ptr() as u32, u32::from(kind.icon))
        } else {
            let id = get(forge::mem::text_addr() + 0x163b05c, index * 4);
            (
                gu!(0x55bc4c, get(forge::mem::text_addr(), 0x1899220), 1, id),
                get(forge::mem::text_addr() + 0x163b094, index * 4),
            )
        };
        gu!(0x56e808, panel, 0x27, 2, weapon);
        gu!(0x56e6a8, panel, 0x27, 3, 0, icon);
        let page = &pages[page];
        let table = !page.rows.is_empty();
        let title = if table { &page.heading } else { &entry.name };
        gu!(0x56e808, panel, 3, 2, title.as_ptr() as u32);
        gu!(0x54533c, layout, 0, u32::from(table));
        gu!(0x54533c, layout, 0x10, u32::from(!table));
        gu!(0x54533c, layout, 0x13, 0);
        if !table {
            return gu!(0x56e808, panel, 0x11, 1, page.body.as_ptr() as u32);
        }
        for i in 0..9 {
            let row = get::<u8>(forge::mem::text_addr() + 0x163b0d4, i) as u32;
            let (input, action) = page
                .rows
                .get(i as usize)
                .map_or((c"", c""), |(k, a)| (k.as_c_str(), a.as_c_str()));
            gu!(0x56e808, panel, row, 2, input.as_ptr() as u32);
            gu!(0x56e808, panel, row, 3, action.as_ptr() as u32);
        }
        0
    }
}

// The pause manual uses six streamed texture tiles, without text-page slots.
// Offer the same books in GU's resident information dialog from that screen.
static READER: AtomicU32 = AtomicU32::new(0);
static HINT: AtomicBool = AtomicBool::new(false);
const HINT_TEXT: &CStr = c"<ICON PAD_A> 武器操作指南";
fn all_pages() -> impl Iterator<Item = (&'static Entry, usize, &'static CStr)> {
    NATIVE_MENU_ORDER
        .into_iter()
        .flat_map(entries)
        .chain(registered_entries().filter(|entry| entry.kind.is_some()))
        .filter_map(book)
        .flat_map(|(e, pages)| {
            pages
                .iter()
                .enumerate()
                .map(move |(i, p)| (e, i, p.body.as_c_str()))
        })
}

// Both retail hint writers index their child without checking the table length.
unsafe fn hint_ready(hint: u32) -> bool {
    unsafe {
        let layout: u32 = get(hint, 36);
        let vt: u32 = get(hint, 0);
        if layout == 0 || vt == 0 {
            return false;
        }
        let base = forge::mem::text_addr();
        let (group, part) = match get::<u32>(vt, 100).wrapping_sub(base) {
            0x642b6c => (1, 13),
            0x6431bc => (9, 1),
            _ => return false,
        };
        // These resident groups are in the main layout, not its appended groups.
        if group >= get::<u32>(layout, 664) {
            return false;
        }
        let table: u32 = get(layout, 248);
        if table == 0 {
            return false;
        }
        let node: u32 = get(table, 4 * group);
        if node == 0 || gu!(0xa38ffc, node) <= part {
            return false;
        }
        let children: u32 = get(node, 216);
        children != 0 && get::<u32>(children, 4 * part) != 0
    }
}

#[forge::hook(offset = 0x5cb780)]
unsafe fn pause_input(panel: u32) -> u32 {
    unsafe {
        if get::<u32>(panel, 76) != 0 || !registered_entries().any(|e| book(e).is_some()) {
            return original!(panel);
        }
        let pad: u32 = get(forge::mem::text_addr(), 0x188c670);
        if pad == 0
            || (0..6).any(|i| {
                get::<u32>(panel, 1332 + i * 36) != 0 || get::<u32>(panel, 1336 + i * 36) != 0
            })
        {
            return original!(panel);
        }
        if !HINT.load(Relaxed) {
            let hint = gu!(0x65e580);
            if hint != 0 && get::<u8>(hint, 156) == 0 && hint_ready(hint) {
                let vt = get(hint, 0);
                let select: unsafe extern "C" fn(u32, u32, u32) =
                    core::mem::transmute(get::<u32>(vt, 96));
                let label: unsafe extern "C" fn(u32, u32, u32) =
                    core::mem::transmute(get::<u32>(vt, 100));
                gu!(0x642c44, hint);
                select(hint, 4, 0);
                label(hint, HINT_TEXT.as_ptr() as u32, 0);
                HINT.store(true, Relaxed);
            }
        }
        let pressed: u32 = get(pad, 27644);
        let current = READER.load(Relaxed);
        let next = if current == 0 {
            if pressed & 0x2000 == 0 {
                return original!(panel);
            }
            crate::weapon::inventory::selected()
                .and_then(|(_, selected)| {
                    all_pages().position(|(entry, _, _)| core::ptr::eq(entry, selected))
                })
                .unwrap_or(0) as u32
        } else if pressed & 0x4000 != 0 {
            Information::close();
            READER.store(0, Relaxed);
            return 0;
        } else if pressed & (0x10 | 0x40) != 0 {
            let starts = || {
                all_pages()
                    .enumerate()
                    .filter_map(|(i, (_, p, _))| (p == 0).then_some(i as u32))
            };
            if pressed & 0x40 != 0 {
                starts().find(|&start| start >= current).unwrap_or(0)
            } else {
                let active = starts()
                    .take_while(|&start| start < current)
                    .last()
                    .unwrap_or(0);
                starts()
                    .take_while(|&start| start < active)
                    .last()
                    .or_else(|| starts().last())
                    .unwrap_or(0)
            }
        } else if pressed & (0x20 | 0x80) != 0 {
            let n = all_pages().count() as u32;
            if pressed & 0x20 != 0 {
                current % n
            } else {
                (current + n - 2) % n
            }
        } else {
            return 0;
        };
        if let Some((entry, page, body)) = all_pages().nth(next as usize) {
            let text = CString::new(alloc::format!(
                "{}　{}　左右翻页　上下换武器\r\n{}",
                entry.name.to_string_lossy(),
                page + 1,
                body.to_string_lossy()
            ))
            .unwrap();
            if current == 0 {
                if !Information::open(&text) {
                    return 0;
                }
            } else {
                Information::update(&text);
            }
            READER.store(next + 1, Relaxed);
        }
        0
    }
}

pub(super) fn style_guide(
    entry: &'static Entry,
    pressed: u32,
    current: &mut Option<usize>,
) -> bool {
    let Some((_, pages)) = book(entry) else {
        return false;
    };
    let page = if let Some(page) = *current {
        if pressed & 0x4000 != 0 {
            Information::close();
            *current = None;
            return true;
        }
        if pressed & 0x20 != 0 {
            (page + 1) % pages.len()
        } else if pressed & 0x80 != 0 {
            (page + pages.len() - 1) % pages.len()
        } else {
            return true;
        }
    } else if pressed & 0x1000 != 0 {
        0
    } else {
        return false;
    };
    let text = CString::new(alloc::format!(
        "{}　{}/{}　左右翻页　B 返回\r\n{}",
        entry.name.to_string_lossy(),
        page + 1,
        pages.len(),
        pages[page].body.to_string_lossy()
    ))
    .unwrap();
    if current.is_some() {
        Information::update(&text);
    } else if !Information::open(&text) {
        return false;
    }
    *current = Some(page);
    true
}
pub(super) fn has_book(entry: &'static Entry) -> bool {
    book(entry).is_some()
}

unsafe extern "C" fn close_manual() -> u32 {
    const UI_MANAGER: u32 = 0x1899458;
    const MANUAL_SLOT: u32 = 13;

    unsafe {
        if READER.swap(0, Relaxed) != 0 {
            Information::close();
        }
        if HINT.swap(false, Relaxed) {
            let hint = gu!(0x65e580);
            if hint != 0 {
                gu!(0x642d34, hint);
            }
        }

        // GU 65F7A4 loads a PC-relative literal in its second instruction.
        // Forge's ARM trampoline copies it without relocation. Preserve the
        // native close and removal sequence through its original callees.
        let base = forge::mem::text_addr();
        let container = gu!(0x55d2b4, get::<u32>(base, UI_MANAGER), 0);
        if container == 0 {
            return 0;
        }
        let dialog = gu!(0x65cb3c, container, MANUAL_SLOT);
        if dialog != 0 {
            gu!(0x56e04c, dialog);
        }
        gu!(0x65cb04, container, MANUAL_SLOT)
    }
}

pub(super) fn install(base: u32) {
    static SERVICE: manual::Service = manual::Service(bind);
    if unsafe { manual::publish(&SERVICE) } {
        forge::install_hook!(base, notes_count);
        forge::install_hook!(base, notes_list);
        forge::install_hook!(base, notes_pages);
        forge::install_hook!(base, notes_draw);
        forge::install_hook!(base, pause_input);
        unsafe {
            forge::sys::hook::forge_hook_create(
                (base + 0x65f7a4) as *const _,
                close_manual as *const _,
                core::ptr::null_mut(),
            );
        }
    }
}
