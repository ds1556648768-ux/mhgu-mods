//! Generic GU-native battle BGM extension (`mhgu::BattleBgmV1`, `BBG1`).
//!
//! Lazily hooks `sSoundControl`'s battle track resolver (`0x4E60D4`) only when a
//! content plugin registers a custom species `rSoundStreamRequest` (`STQR v8`) bank.
//! Unregistered runs install zero hooks and execute GU's native code untouched.
use alloc::{collections::BTreeMap, ffi::CString};
use core::{
    ffi::{CStr, c_char},
    sync::atomic::{AtomicBool, AtomicU32, Ordering},
};
use mhgu_sdk::{
    monster::MonsterKind,
    service::on_game_thread,
    sound::bgm::{BattleBgmSelectFn, NO_OVERRIDE, ServiceV1, publish},
    sync::Shared,
};

const DTI_SOUND_STREAM_REQUEST: u32 = 0x2125_d40;
const RES_READY: u32 = 1;
const RES_FAILED_OR_CANCELED: u32 = 0x50;
const BANK_CUSTOM_SLOT: u8 = 4;
const SOUND_MODE_OFFSET: usize = 6805;
const SOUND_BANK4_OFFSET: usize = 6800;

struct BgmEntry {
    path: CString,
    select: BattleBgmSelectFn,
    resource: u32,
}

static ENTRIES: Shared<BTreeMap<MonsterKind, BgmEntry>> = Shared::new(BTreeMap::new());
static HOOK_INSTALLED: AtomicBool = AtomicBool::new(false);

unsafe fn resource_ready(resource: u32) -> bool {
    if resource == 0 {
        return false;
    }
    let flags = unsafe { AtomicU32::from_ptr((resource + 80) as *mut u32) }.load(Ordering::Acquire);
    flags & (RES_READY | RES_FAILED_OR_CANCELED) == RES_READY
}

unsafe fn load_stqr(entry: &mut BgmEntry) -> Option<u32> {
    let base = forge::mem::text_addr();
    if entry.resource != 0 {
        let flags = unsafe { AtomicU32::from_ptr((entry.resource + 80) as *mut u32) }
            .load(Ordering::Acquire);
        if flags & RES_FAILED_OR_CANCELED != 0 {
            let release: unsafe extern "C" fn(u32) = unsafe { core::mem::transmute(base + 0x887660) };
            unsafe { release(entry.resource) };
            entry.resource = 0;
        } else {
            return (flags & RES_READY != 0).then_some(entry.resource);
        }
    }
    let mgr = unsafe { *((base + 0x2126a64) as *const u32) };
    if mgr == 0 {
        return None;
    }
    let vtable = unsafe { *(mgr as *const *const usize) };
    if vtable.is_null() {
        return None;
    }
    let load: unsafe extern "C" fn(u32, u32, *const c_char, u32) -> u32 =
        unsafe { core::mem::transmute(vtable.add(12).read()) };
    let res = unsafe { load(mgr, base + DTI_SOUND_STREAM_REQUEST, entry.path.as_ptr(), 1) };
    if res == 0 {
        return None;
    }
    entry.resource = res;
    unsafe { resource_ready(res) }.then_some(res)
}

unsafe fn stqr_has_track(resource: u32, track: u32) -> bool {
    let base = forge::mem::text_addr();
    let find: unsafe extern "C" fn(u32, u32) -> u32 =
        unsafe { core::mem::transmute(base + 0xb6d72c) };
    unsafe { find(resource, track) != 0 }
}

#[forge::hook(offset = 0x4e60d4)]
unsafe fn resolve_battle_bgm(
    sound: u32,
    candidate: *const u8,
    bank_out: *mut u8,
    track_out: *mut u32,
) -> u32 {
    if !on_game_thread() || sound == 0 || candidate.is_null() || bank_out.is_null() || track_out.is_null() {
        return original!(sound, candidate, bank_out, track_out);
    }
    // Only intercept normal quest scenes where bank 4 (+6800) is otherwise unused.
    if unsafe { *((sound as usize + SOUND_MODE_OFFSET) as *const u8) } != 1 {
        return original!(sound, candidate, bank_out, track_out);
    }
    let kind = MonsterKind(unsafe { (candidate as *const u16).read_unaligned() });
    let set_id = unsafe { (candidate.add(6) as *const u16).read_unaligned() };

    let resolved = ENTRIES.with(|map| {
        let entry = map.get_mut(&kind)?;
        let track = (entry.select)(set_id);
        if track == NO_OVERRIDE {
            return None;
        }
        let resource = unsafe { load_stqr(entry) }?;
        if !unsafe { stqr_has_track(resource, track) } {
            return None;
        }
        Some((resource, track))
    });

    if let Some((resource, track)) = resolved {
        let bank4_ptr = (sound as usize + SOUND_BANK4_OFFSET) as *mut u32;
        let current = unsafe { bank4_ptr.read() };
        if current == 0 {
            let add_ref: unsafe extern "C" fn(u32) =
                unsafe { core::mem::transmute(forge::mem::text_addr() + 0x887648) };
            unsafe {
                add_ref(resource);
                bank4_ptr.write(resource);
            }
        } else if current != resource {
            // Another STQR already occupies bank 4 for this quest; do not clobber it.
            return original!(sound, candidate, bank_out, track_out);
        }
        unsafe {
            bank_out.write(BANK_CUSTOM_SLOT);
            track_out.write(track);
        }
        return 1;
    }

    original!(sound, candidate, bank_out, track_out)
}

unsafe extern "C" fn register_bgm(
    kind: MonsterKind,
    path_ptr: *const c_char,
    select: BattleBgmSelectFn,
) -> bool {
    if !on_game_thread() || !kind.is_valid_large() || path_ptr.is_null() {
        return false;
    }
    let cstr = unsafe { CStr::from_ptr(path_ptr) };
    let bytes = cstr.to_bytes();
    if bytes.is_empty() || bytes.len() >= 64 || !bytes.is_ascii() || bytes.contains(&b'/') {
        return false;
    }
    let Ok(path) = CString::new(bytes) else {
        return false;
    };
    let ok = ENTRIES.with(|map| {
        if let Some(existing) = map.get(&kind) {
            return existing.path == path && existing.select as usize == select as usize;
        }
        map.insert(
            kind,
            BgmEntry {
                path,
                select,
                resource: 0,
            },
        );
        true
    });
    if ok && !HOOK_INSTALLED.swap(true, Ordering::AcqRel) {
        forge::install_hook!(forge::mem::text_addr(), resolve_battle_bgm);
    }
    ok
}

pub(crate) fn install() {
    static SERVICE: ServiceV1 = ServiceV1 {
        register: register_bgm,
    };
    unsafe {
        publish(&SERVICE);
    }
}
