//! Extra GU dense rows and metadata overrides for custom species and variants.
use super::{DEFINITIONS, MonsterKind};
use alloc::{boxed::Box, ffi::CString};
use core::{
    ffi::{CStr, c_void},
    ptr,
    sync::atomic::{AtomicBool, AtomicU32, Ordering},
};
use mhgu_sdk::monster::species::{LANGUAGE_SLOTS, ResourceKeys};

pub(super) const FIRST: usize = 137;
// The actor's cached row is a byte. 255 remains GU's invalid row.
const ROWS: usize = 255;
const PREFIX: u32 = 0x40000000;
const TYPES: [u32; 51] = [
    0x58a15856, 0x58a15856, 0x58a15856, 0x7cd0e77e, 0x76820d81, 0x76820d81, 0x76820d81, 0x76820d81,
    0x76820d81, 0x76820d81, 0x76820d81, 0x39c52040, 0x10ebe843, 0x1bcc4966, 0x4541367c, 0x4541367c,
    0x5a525c16, 0x5a525c16, 0x254309c9, 0x254309c9, 0x254309c9, 0x254309c9, 0x254309c9, 0x254309c9,
    0x254309c9, 0x73850d05, 0x70bb64ba, 0x70bb64ba, 0x5653c1b0, 0x5653c1b0, 0x1ac7b52d, 0x1ac7b52d,
    0x59d9c3da, 0x48e8ac29, 0x1bbc291e, 0x496f8f22, 0, 0x3aabba02, 0x1f149aec, 0x1f149aec,
    0x4bf84f6f, 0x56d892d0, 0x197e4d7a, 0x15e98d21, 0x0947f3c8, 0x76820d81, 0x33a84e14, 0x33a84e14,
    0x33a84e14, 0x33a84e14, 0x33a84e14,
];

#[derive(PartialEq, Eq)]
pub(super) struct Data {
    /// Retail species whose actor class is reused (`None` for common large actors).
    pub base_template: Option<(MonsterKind, u32)>,
    pub ignore_terrain: bool,
    /// Retail species whose 51-slot resource row is inherited (`None` for `ResourceSource::Custom`).
    pub resource_template: Option<(MonsterKind, u32)>,
    pub keys: ResourceKeys,
    pub names: Option<[Option<CString>; LANGUAGE_SLOTS]>,
    pub icon: Option<u32>,
    pub texture: Option<&'static CStr>,
    pub points: Option<u16>,
    pub alerts_hunters: Option<bool>,
}

impl Data {
    pub(super) fn inherit_kind(&self) -> Option<MonsterKind> {
        self.base_template
            .or(self.resource_template)
            .map(|(kind, _)| kind)
    }

    pub(super) fn inherit_row(&self) -> Option<u32> {
        self.resource_template
            .or(self.base_template)
            .map(|(_, row)| row)
    }

    pub(super) fn localized_name(&self, lang: usize) -> Option<&CStr> {
        let names = self.names.as_ref()?;
        names
            .get(lang)
            .and_then(|n| n.as_deref())
            .or_else(|| names[1].as_deref())
            .or_else(|| names.iter().find_map(|n| n.as_deref()))
    }
}

pub(super) fn next_row(count: usize) -> Option<u32> {
    (FIRST + count < ROWS).then_some((FIRST + count) as u32)
}

static DIRECTORY: AtomicU32 = AtomicU32::new(0);

pub(super) fn publish_row(layout: u32, inherit_row: Option<u32>, keys: &ResourceKeys) {
    let base = forge::mem::text_addr();
    let mut root = DIRECTORY.load(Ordering::Acquire);
    let first = root == 0;
    let source = if first {
        unsafe { *((base + 0x1839618) as *const *const u32) }
    } else {
        root as *const u32
    };
    if first {
        let mut table = Box::new([0u32; ROWS]);
        table[..FIRST].copy_from_slice(unsafe { core::slice::from_raw_parts(source, FIRST) });
        root = Box::leak(table).as_mut_ptr() as u32;
    }
    let inherited = inherit_row.and_then(|r| {
        let ptr = unsafe { *source.add(r as usize) } as *const u32;
        (!ptr.is_null()).then(|| unsafe { core::slice::from_raw_parts(ptr, 51) })
    });
    let row = Box::new(core::array::from_fn::<_, 51, _>(|i| {
        if keys.present[i / 32] & (1 << (i % 32)) != 0 {
            PREFIX | (layout << 8) | i as u32
        } else if let Some(base_slots) = inherited {
            base_slots[i]
        } else {
            u32::MAX
        }
    }));
    unsafe {
        AtomicU32::from_ptr((root as *mut u32).add(layout as usize))
            .store(Box::leak(row).as_ptr() as u32, Ordering::Release);
    }
    if first {
        DIRECTORY.store(root, Ordering::Release);
        unsafe {
            AtomicU32::from_ptr((base + 0x1839618) as *mut u32).store(root, Ordering::Release);
        }
    }
}

pub(super) fn current_language() -> usize {
    let sys = unsafe { *((forge::mem::text_addr() + 0x188ca48) as *const u32) };
    if sys != 0 {
        unsafe { *((sys + 165) as *const u8) as usize }
    } else {
        1
    }
}

fn for_kind<T>(raw: u32, read: impl FnOnce(&Data) -> T) -> Option<T> {
    let kind = MonsterKind(raw.try_into().ok()?);
    DEFINITIONS.with(|defs| Some(read(&defs.get(&kind)?.data)))
}

fn for_row<T>(row: u32, read: impl FnOnce(&Data) -> T) -> Option<T> {
    if row < FIRST as u32 {
        return None;
    }
    DEFINITIONS.with(|defs| Some(read(&defs.values().find(|d| d.layout == row)?.data)))
}

#[forge::hook(offset = 0x152960)]
unsafe fn resource(manager: u32, key: u32) -> u32 {
    if key & 0xffff0000 != PREFIX {
        if let Some(resolved) = crate::stage::resolve_resource(key) {
            return resolved;
        }
        if let Some(resolved) = crate::equipment::resolve_resource(key) {
            return resolved;
        }
        return original!(manager, key);
    }
    let row = (key >> 8) & 255;
    let slot = (key & 255) as usize;
    let Some(&kind) = TYPES.get(slot) else {
        return original!(manager, key);
    };
    let Some(Some(hash)) = for_row(row, |d| {
        (d.keys.present[slot / 32] & (1 << (slot % 32)) != 0).then_some(d.keys.paths[slot])
    }) else {
        return original!(manager, key);
    };
    let cache = unsafe { *((forge::mem::text_addr() + 0x2126a64) as *const u32) };
    if cache == 0 {
        return 0;
    }
    let lookup = unsafe { *(*(cache as *const *const u32)).add(14) };
    let lookup_fn: unsafe extern "C" fn(u32, u32, u32, u32) -> u32 =
        unsafe { core::mem::transmute(lookup) };
    unsafe { lookup_fn(cache, lookup, hash, kind) }
}

// CommonLarge actors have no retail CRO. Native-based variants delegate to their base template's CRO.
#[forge::hook(offset = 0x4ed10)]
unsafe fn module_name(id: u32) -> u32 {
    match for_kind(id, |d| d.base_template.map(|(k, _)| k.get() as u32)) {
        Some(Some(template)) => original!(template),
        Some(None) => c"".as_ptr() as u32,
        None => original!(id),
    }
}
// 0x4ed48 (`sub_4ED48`) checks whether a species CRO is still loaded (`sub_3CCF9C != 0`).
// Its sole caller (`0x3a4a40`, multi-wave quest unload state 0) waits for `0` before advancing
// to load the next wave, so `CommonLarge` species (which have no CRO) must return `0` here,
// while `0x4ed9c` (load) and `0x4edec` (unload) return `1` like retail GU.
macro_rules! resident {
    ($name:ident,$pc:literal,$no_cro_ret:literal) => {
        #[forge::hook(offset=$pc)]
        unsafe fn $name(id: u32) -> u32 {
            match for_kind(id, |d| d.base_template.map(|(k, _)| k.get() as u32)) {
                Some(Some(template)) => original!(template),
                Some(None) => $no_cro_ret,
                None => original!(id),
            }
        }
    };
}
resident!(module_ready, 0x4ed48, 0);
resident!(module_load, 0x4ed9c, 1);
resident!(module_unload, 0x4edec, 1);

#[forge::hook(offset = 0x560ca4)]
unsafe fn icon(manager: u32, id: u32) -> u32 {
    match for_kind(id, |d| (d.icon, d.inherit_kind())) {
        Some((Some(tile), _)) => tile,
        Some((None, Some(template))) => original!(manager, template.get().into()),
        _ => original!(manager, id),
    }
}
#[forge::hook(offset = 0x6b3fc)]
unsafe fn species_flags(manager: u32, id: u32) -> u32 {
    match for_kind(id, |d| (d.alerts_hunters, d.inherit_kind())) {
        Some((Some(flag), _)) => u32::from(flag),
        Some((None, Some(template))) => original!(manager, template.get().into()),
        Some((None, None)) => 0,
        None => original!(manager, id),
    }
}
#[forge::hook(offset = 0x264240)]
unsafe fn rank_points(manager: u32, row: u32) -> u32 {
    match for_row(row, |d| (d.points, d.inherit_row())) {
        Some((Some(pts), _)) => u32::from(pts),
        Some((None, Some(base_row))) => original!(manager, base_row),
        Some((None, None)) => 0,
        None => original!(manager, row),
    }
}
#[forge::hook(offset = 0x55bc4c)]
unsafe fn display(manager: u32, group: u32, row: u32) -> u32 {
    if group == 17 && let Some(text) = crate::species::notes::message(row) {
        return text;
    }
    if group == 3 {
        let lang = current_language();
        match for_row(row, |d| {
            (
                d.localized_name(lang).map(|s| s.as_ptr() as u32),
                d.inherit_row(),
            )
        }) {
            Some((Some(name), _)) => return name,
            Some((None, Some(base_row))) => return original!(manager, group, base_row),
            _ => {}
        }
    }
    original!(manager, group, row)
}
#[forge::hook(offset = 0x55bac0)]
unsafe fn message(manager: u32, bank: u32, group: u32, row: u32) -> u32 {
    if bank == 0 && group == 3 {
        let lang = current_language();
        match for_row(row, |d| {
            (
                d.localized_name(lang).map(|s| s.as_ptr() as u32),
                d.inherit_row(),
            )
        }) {
            Some((Some(name), _)) => return name,
            Some((None, Some(base_row))) => return original!(manager, bank, group, base_row),
            _ => {}
        }
    }
    original!(manager, bank, group, row)
}
#[forge::hook(offset = 0x551e1c)]
unsafe fn card_bit(row: u32, word: *mut u32, mask: *mut u32) -> u32 {
    if for_row(row, |_| ()).is_some() {
        unsafe {
            word.write(0);
            mask.write(0)
        };
        return 0;
    }
    original!(row, word, mask)
}

// Only the branch for a missing explicit quest setting reaches ACB1C. Leave
// explicit settings alone. Native-based variants fall back to their template's
// default parameter row; CommonLarge species use row zero.
#[unsafe(naked)]
unsafe extern "C" fn default_parameter() {
    core::arch::naked_asm!("push {{r0,r1,r3,ip}}","mov r0,r4","bl {select}","mov r2,r0","mov lr,r1","pop {{r0,r1,r3,ip}}","bx lr",select=sym parameter);
}
unsafe extern "C" fn parameter(actor: u32) -> u64 {
    let row = unsafe { *((actor + 46582) as *const u8) } as u32;
    let index = if row >= FIRST as u32 {
        // [actor + 46576] holds the full packed species ID (GU 0x6FB14).
        let packed_kind = unsafe { *((actor + 46576) as *const u32) };
        match for_kind(packed_kind, |d| d.inherit_row()) {
            Some(Some(base_row)) => base_row + 1,
            Some(None) => 0,
            None => row + 1,
        }
    } else {
        row + 1
    };
    (u64::from(forge::mem::text_addr() + 0xacb28) << 32) | u64::from(index)
}

static RESOURCE_HOOK_INSTALLED: AtomicBool = AtomicBool::new(false);
static CUSTOM_HOOKS_INSTALLED: AtomicBool = AtomicBool::new(false);

pub(crate) fn install_resource_hook() {
    if !RESOURCE_HOOK_INSTALLED.swap(true, Ordering::AcqRel) {
        forge::install_hook!(forge::mem::text_addr(), resource);
    }
}

pub(super) fn install_display() {
    static INSTALLED: AtomicBool = AtomicBool::new(false);
    if !INSTALLED.swap(true, Ordering::AcqRel) {
        let base = forge::mem::text_addr();
        forge::install_hook!(base, display);
    }
}

pub(super) fn install() {
    if CUSTOM_HOOKS_INSTALLED.swap(true, Ordering::AcqRel) {
        return;
    }
    let base = forge::mem::text_addr();
    install_resource_hook();
    forge::install_hook!(base, module_name);
    forge::install_hook!(base, module_ready);
    forge::install_hook!(base, module_load);
    forge::install_hook!(base, module_unload);
    forge::install_hook!(base, icon);
    forge::install_hook!(base, species_flags);
    forge::install_hook!(base, rank_points);
    install_display();
    forge::install_hook!(base, message);
    forge::install_hook!(base, card_bit);
    unsafe {
        forge::sys::hook::forge_hook_create(
            (base + 0xacb1c) as *const c_void,
            default_parameter as *const c_void,
            ptr::null_mut(),
        );
    }
}
