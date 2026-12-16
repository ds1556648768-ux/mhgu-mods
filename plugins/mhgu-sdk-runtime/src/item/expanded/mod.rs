//! SDK item box expansion, selected at startup by the packaged RomFS configuration.
use super::{
    pages::{self, Extra, IDENTITY, PAGE, Pages, RETAIL_SLOTS, SLOTS, STACK, Stack},
    runtime::{mark_acquired, registered},
    sort,
};
use crate::{
    gu::{gu, read, set},
    save::{self, CHARACTER},
};
use alloc::{vec, vec::Vec};
use core::sync::atomic::{AtomicBool, Ordering};
use mhgu_sdk::{item::NATIVE_ITEM_COUNT, sync::Shared};

mod operations;
mod ui;

static ENABLED: AtomicBool = AtomicBool::new(false);
static ACTIVE: Shared<Option<Session>> = Shared::new(None);

struct Session {
    owner: u32,
    pages: Pages,
    // Missing custom definitions and overflow that could not be placed.
    deferred: Vec<Extra>,
    preview: Option<Vec<Stack>>,
    ui: ui::Grid,
}

fn owner() -> u32 {
    unsafe { read(forge::mem::text_addr(), 0x1858438) }
}

fn item_data() -> u32 {
    unsafe { read(forge::mem::text_addr(), 0x18583a8) }
}

fn item_row(id: u16) -> u32 {
    unsafe { gu!(0x194228, item_data(), u32::from(id)) }
}

// p is the live GU singleton. Never keep a slice across calls into GU.
fn native<T>(p: u32, f: impl FnOnce(&mut [Stack]) -> T) -> T {
    let slots = unsafe { core::slice::from_raw_parts_mut((p + 26) as *mut Stack, RETAIL_SLOTS) };
    f(slots)
}

impl Session {
    fn capture(&mut self) {
        native(self.owner, |slots| self.pages.capture(slots));
    }

    fn display(&self) {
        native(self.owner, |slots| self.pages.display(slots));
    }

    fn sorted(&self) -> Vec<Stack> {
        sort::sorted(&self.pages.slots, STACK)
    }

    fn preview(&mut self) {
        let sorted = self.sorted();
        self.preview = Some(sorted);
        self.write_preview();
    }

    fn write_preview(&self) {
        if let Some(sorted) = &self.preview {
            let buffer = unsafe {
                core::slice::from_raw_parts_mut((self.owner + 9226) as *mut Stack, RETAIL_SLOTS)
            };
            for (&page, target) in self.pages.map.iter().zip(buffer.chunks_exact_mut(PAGE)) {
                let start = page * PAGE;
                let n = sorted.len().saturating_sub(start).min(PAGE);
                target.fill([0, 0]);
                if n != 0 {
                    target[..n].copy_from_slice(&sorted[start..start + n]);
                }
            }
            unsafe { core::ptr::write_bytes((self.owner + 18426) as *mut u16, 0xff, RETAIL_SLOTS) };
        }
    }
}

fn with_box<T>(p: u32, f: impl FnOnce(&mut Session) -> T) -> Option<T> {
    if p == 0 || p != owner() {
        return None;
    }
    ACTIVE.with(|active| {
        let session = active.as_mut().filter(|s| s.owner == p)?;
        session.capture();
        Some(f(session))
    })
}

pub(super) fn clear() {
    ACTIVE.with(|active| *active = None);
}

pub(crate) fn start_new() {
    if ENABLED.load(Ordering::Relaxed) {
        restore(owner());
    }
}

pub(super) fn restore(p: u32) -> bool {
    if !ENABLED.load(Ordering::Relaxed) || p == 0 || p != owner() || !save::character_loaded() {
        return false;
    }
    let mut slots = vec![[0, 0]; SLOTS];
    native(p, |base| slots[..RETAIL_SLOTS].copy_from_slice(base));
    // Restore registered custom bases and overflow together. A displaced custom base
    // can spill past slot 2299 even if GU filled every physical slot in our absence.
    let mut deferred = Vec::new();
    let mut extra = Vec::new();
    CHARACTER.with(|data| {
        for e in &data.custom_items {
            if registered(e.item_id) {
                extra.push([e.slot, e.item_id, e.count]);
            }
        }
        for &record @ [_, id, _] in &data.item_box_extra {
            if id < NATIVE_ITEM_COUNT || registered(id) {
                extra.push(record);
            } else {
                deferred.push(record);
            }
        }
    });
    pages::restore(&mut slots, &mut extra);
    for [preferred, id, count] in extra {
        if count != 0 {
            deferred.push([preferred, id, count]);
        }
        if id >= NATIVE_ITEM_COUNT {
            mark_acquired(id);
        }
    }
    let session = Session {
        owner: p,
        pages: Pages {
            slots,
            map: IDENTITY,
        },
        deferred,
        preview: None,
        ui: ui::Grid::default(),
    };
    session.display();
    ACTIVE.with(|active| *active = Some(session));
    true
}

pub(super) fn project(p: u32) -> bool {
    with_box(p, |s| {
        let mut extra = s.deferred.clone();
        native(p, |base| s.pages.split(base, &mut extra));
        CHARACTER.with(|data| data.item_box_extra = extra);
    })
    .is_some()
}

pub(super) fn resume(p: u32) {
    ACTIVE.with(|active| {
        if let Some(s) = active.as_ref().filter(|s| s.owner == p) {
            s.display();
        }
    });
}

pub(super) fn prepare(p: u32) -> bool {
    with_box(p, Session::preview).is_some()
}

#[forge::hook(offset = 0x199d6c)]
unsafe fn commit_sort(p: u32) -> u32 {
    if with_box(p, |s| {
        // GU can confirm without a preview; re-read direct inventory edits.
        let sorted = s.sorted();
        if sorted.len() > s.pages.slots.len() {
            return;
        }
        s.ui.dirty = true;
        s.pages.slots.fill([0, 0]);
        s.pages.slots[..sorted.len()].copy_from_slice(&sorted);
        s.preview = None;
        s.pages.map = IDENTITY;
        s.display();
    })
    .is_some()
    {
        return RETAIL_SLOTS as u32;
    }
    original!(p)
}

#[derive(serde::Deserialize)]
struct Config {
    expand_item_box: bool,
}

pub(super) fn install(base: u32) {
    use crate::save::fs;
    use alloc::{ffi::CString, format};
    let path = CString::new(format!(
        "{}:/nativeNX/config/mhgu-sdk.json",
        fs::romfs_mount()
    ))
    .unwrap();
    let enabled = match fs::read(&path, 4096) {
        Ok(None) => return,
        Ok(Some(bytes)) => serde_json::from_slice::<Config>(&bytes)
            .map(|config| config.expand_item_box)
            .map_err(|e| format!("invalid config: {e}")),
        Err(e) => Err(e),
    };
    match enabled {
        Ok(true) => {}
        Ok(false) => return,
        Err(e) => {
            forge::log::prelude::warn!("mhgu-sdk: box expansion disabled: {e}");
            return;
        }
    }
    // GU 1.4. Do not combine a second inventory implementation with this one.
    // Check before installing any of the expansion hooks, including sort/save.
    for (offset, prologue) in [
        (0x1990dc, 0xe24dd014_e92d4ff0u64),
        (0x199048, 0xe24dd004_e92d4ff0),
        (0x199ae4, 0xe24ddfb1_e92d4ff0),
        (0x199aec, 0xe1a05000_e24ddb0b),
        (0x199d6c, 0xe1a04000_e92d47f0),
        (0x19a55c, 0xe1a08000_e92d41f0),
        (0x19a4ec, 0xe1a05000_e92d48f0),
        (0x5530b8, 0xe5802008_e3a02000),
        (0x5b8014, 0xe24dd06c_e92d4ff0),
    ] {
        if unsafe { read::<u64>(base, offset) } != prologue {
            forge::log::prelude::warn!(
                "mhgu-sdk: box expansion disabled, unexpected code at {offset:#x}"
            );
            return;
        }
    }
    super::install_box_hooks(base);
    forge::install_hook!(base, commit_sort);
    operations::install(base);
    ui::install(base);
    ENABLED.store(true, Ordering::Relaxed);
}
