//! Independent weapons, hunter styles and combat integration.
pub(crate) mod customization;
pub(crate) mod decorations;
mod guild;
mod hud;
pub(crate) mod icon;
pub(crate) mod inventory;
pub(crate) mod menu;
pub(crate) mod model;
pub(crate) mod party;
pub(crate) mod profile;
mod quest_equipment;
pub(crate) mod records;
pub(crate) mod resource;
pub(crate) mod stats;
pub(super) mod style;
pub(crate) mod trade;

pub(super) use crate::gu::{gu, read, set};

// GU 16320E0 (equipment kind minus 7). The notebook and 142268 use the same order.
pub(crate) const NATIVE_MENU_ORDER: [u32; 14] = [0, 7, 1, 11, 2, 12, 3, 9, 8, 14, 13, 6, 4, 10];

// GU's resident information dialog (slot 8, mode 0, text group 7).
static INFO_PANEL: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
use core::sync::atomic::Ordering::Relaxed;
struct Information;
impl Information {
    fn panel() -> u32 {
        let get: unsafe extern "C" fn() -> u32 =
            unsafe { core::mem::transmute(forge::mem::text_addr() + 0x65efd0) };
        unsafe { get() }
    }
    fn open(text: &core::ffi::CStr) -> bool {
        unsafe {
            let panel = Self::panel();
            if panel == 0
                || read::<u8>(panel, 24) != 0
                || gu!(0x65f190, 0, text.as_ptr() as u32, 0, 0, 0) == 0
            {
                return false;
            }
            INFO_PANEL.store(panel, Relaxed);
            true
        }
    }
    fn update(text: &core::ffi::CStr) {
        let panel = INFO_PANEL.load(Relaxed);
        if panel != 0 && Self::panel() == panel {
            unsafe {
                gu!(0x56e808, panel, 7, 1, text.as_ptr() as u32);
            }
        }
    }
    fn close() {
        let panel = INFO_PANEL.swap(0, Relaxed);
        if panel != 0 && Self::panel() == panel {
            unsafe {
                gu!(0x64c600, panel);
            }
        }
    }
}

// Stock mode 0 treats A as dismissal. In our readers the owning menu consumes it.
#[forge::hook(offset = 0x64bc40)]
unsafe fn information_input(panel: u32) -> u32 {
    if INFO_PANEL.load(Relaxed) == panel && unsafe { read::<u32>(panel, 76) } == 2 {
        return 2;
    }
    original!(panel)
}

pub(crate) unsafe fn local_hunter() -> u32 {
    unsafe { mhgu_sdk::hunter::local() }.unwrap_or(0)
}

pub(super) fn install(base: u32) -> bool {
    if !style::install(base) {
        return false;
    }
    forge::install_hook!(base, information_input);
    inventory::install(base);
    customization::install();
    decorations::install(base);
    guild::install(base);
    hud::install(base);
    icon::install(base);
    menu::install(base);
    model::install(base);
    stats::install(base);
    records::install(base);
    party::install();
    quest_equipment::install(base);
    profile::install(base);
    trade::install(base);
    true
}
