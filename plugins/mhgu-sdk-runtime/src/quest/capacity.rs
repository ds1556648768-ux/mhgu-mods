//! Lift GU 1.4 quest preload, counter bucket, urgent, and special-permit caps.
//!
//! Native `sQuestSelector` (`dword_188AE38`) hardcodes four independent limits:
//! - Lobby `rQuestData` preload cache (`*(mgr + 36)`): 864 entries (`0x3B7CF8`,
//!   `0x3B7DE8`, `0x3B62D8`, `0x3B651C`). Retail G-rank Pub already uses 814.
//! - Normal star/category/training/arena/daily buckets (`*(mgr + 52)`): 99
//!   entries per bucket (`0x3BA8FC`, `0x3BB318`, `0x3BC96C`, `0x3BC9F8`).
//!   Retail Weapon Training already uses 98 and G4 uses 86.
//! - Urgent quest lists (`mgr + 104 + 64 * band`): 16 entries per rank band
//!   (`0x3BB318`, `0x783B48`, `0x784B6C`), plus `0x54B994` lacks pagination for
//!   category 16 and `0x784B6C` truncates quest IDs to `u16` when count >= 9.
//! - Special Permit (Deviant) lists (`*(mgr + 436) + 64 * idx`): 16 entries per
//!   group (`0x3BA8FC`, `0x3BB318`, `0x3BC9E0`), plus UI/ticket caps at 16 and
//!   `qid % 100` level assumptions (`0x783074`, `0x783FB0`, `0x54D7B8`,
//!   `0x54CB3C`, `0x618324`, `0x54DB40`, `0x54C130`, `0x3B98CC`, `0x784E94`,
//!   `0x54CF10`). Retail groups 1..=12 already use all 16 slots.
//!
//! Hooks are installed lazily only after at least one valid custom quest
//! (`>= 10_000_000`) is registered, preserving zero-registration GU behavior.

use super::manifest::QuestCategory;
use alloc::{collections::BTreeMap, vec::Vec};
use core::{
    ffi::c_char,
    fmt::Write as _,
    sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering},
};
use mhgu_sdk::{quest::is_valid_custom_quest_id, sync::Shared};

const NATIVE_PRELOAD_CAP: u32 = 864;
const NATIVE_BUCKET_CAP: usize = 99;
const NATIVE_URGENT_CAP: usize = 16;
const NATIVE_SP_CAP: usize = 16;
const MAX_UI_LIST_LEN: usize = u16::MAX as usize;

const BUCKET_COUNT: usize = 24;
const URGENT_BAND_COUNT: usize = 5;
const SP_GROUP_COUNT: usize = 18;

const RANK_TO_URGENT_BAND: [u32; 5] = [0, 2, 1, 3, 4];

struct ManagerExt {
    buckets: [Option<Vec<u32>>; BUCKET_COUNT],
    urgent: [Option<Vec<u32>>; URGENT_BAND_COUNT],
    special: [Option<Vec<u32>>; SP_GROUP_COUNT],
}

impl ManagerExt {
    fn new() -> Self {
        Self {
            buckets: core::array::from_fn(|_| None),
            urgent: core::array::from_fn(|_| None),
            special: core::array::from_fn(|_| None),
        }
    }
}

static HOOKS_INSTALLED: AtomicBool = AtomicBool::new(false);
static PRELOAD_CAPS: Shared<BTreeMap<u32, u32>> = Shared::new(BTreeMap::new());
static MANAGERS: Shared<BTreeMap<u32, ManagerExt>> = Shared::new(BTreeMap::new());
static URGENT_PANELS: Shared<BTreeMap<u32, Vec<u32>>> = Shared::new(BTreeMap::new());
static SP_PANELS: Shared<BTreeMap<u32, Vec<u32>>> = Shared::new(BTreeMap::new());

static ACTIVE_SP_CHECK_QID: AtomicU32 = AtomicU32::new(0);
static ACTIVE_SP_CHECK_DEVIANT: AtomicU8 = AtomicU8::new(0);
static ACTIVE_SP_ACCEPT_QID: AtomicU32 = AtomicU32::new(0);
static SP_SINGLE_SLOT: AtomicU32 = AtomicU32::new(0);

struct StackCString<const N: usize> {
    buf: [u8; N],
    len: usize,
}

impl<const N: usize> StackCString<N> {
    fn new() -> Self {
        Self {
            buf: [0; N],
            len: 0,
        }
    }

    fn as_ptr(&self) -> *const c_char {
        self.buf.as_ptr() as *const c_char
    }
}

impl<const N: usize> core::fmt::Write for StackCString<N> {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let bytes = s.as_bytes();
        let avail = N.saturating_sub(1).saturating_sub(self.len);
        let take = bytes.len().min(avail);
        self.buf[self.len..self.len + take].copy_from_slice(&bytes[..take]);
        self.len += take;
        self.buf[self.len] = 0;
        if take == bytes.len() {
            Ok(())
        } else {
            Err(core::fmt::Error)
        }
    }
}

#[inline]
unsafe fn quest_selector(base: u32) -> u32 {
    unsafe { *((base + 0x188ae38) as *const u32) }
}

#[inline]
unsafe fn save_manager(base: u32) -> u32 {
    unsafe { *((base + 0x1897f78) as *const u32) }
}

#[inline]
unsafe fn is_quest_visible_native(base: u32, quest_id: u32) -> bool {
    let f: unsafe extern "C" fn(u32, u32, u32) -> u32 =
        unsafe { core::mem::transmute(base + 0x54af8c) };
    unsafe { (f(quest_id, 255, 0) & 0xff) != 0 }
}

#[inline]
unsafe fn is_quest_cleared_native(base: u32, quest_id: u32) -> bool {
    let save_mgr = unsafe { save_manager(base) };
    if save_mgr == 0 {
        return false;
    }
    let f: unsafe extern "C" fn(u32, u32) -> u32 =
        unsafe { core::mem::transmute(base + 0x523da4) };
    unsafe { (f(save_mgr + 1068, quest_id) & 0xff) != 0 }
}

#[inline]
unsafe fn find_quest_resource(base: u32, mgr: u32, quest_id: u32) -> u32 {
    let f: unsafe extern "C" fn(u32, u32) -> u32 =
        unsafe { core::mem::transmute(base + 0x3ba50c) };
    unsafe { f(mgr, quest_id) }
}

#[inline]
unsafe fn find_quest_desc(base: u32, mgr: u32, quest_id: u32) -> u32 {
    let f: unsafe extern "C" fn(u32, u32) -> u32 =
        unsafe { core::mem::transmute(base + 0x3b9fd4) };
    unsafe { f(mgr, quest_id) }
}

#[inline]
unsafe fn sp_ticket_cost(base: u32, mgr: u32, quest_id: u32) -> u32 {
    let desc = unsafe { find_quest_desc(base, mgr, quest_id) };
    if desc != 0 {
        unsafe { *((desc + 223) as *const u8) as u32 }
    } else {
        0
    }
}

#[inline]
unsafe fn owned_sp_tickets(base: u32, deviant_idx: u32) -> u32 {
    let save_mgr = unsafe { save_manager(base) };
    if save_mgr == 0 {
        return 0;
    }
    let f: unsafe extern "C" fn(u32, u32) -> u32 =
        unsafe { core::mem::transmute(base + 0x525e38) };
    unsafe { f(save_mgr, deviant_idx) & 0xffff }
}

fn clear_manager_ext(mgr: u32) {
    MANAGERS.with(|map| {
        map.remove(&mgr);
    });
    URGENT_PANELS.with(BTreeMap::clear);
    SP_PANELS.with(BTreeMap::clear);
}

// --- Layer 1: Lobby quest preload array (`*(mgr + 36)`, native cap 864) ---

unsafe fn release_extra_preload(base: u32, mgr: u32, cap: u32) {
    if cap <= NATIVE_PRELOAD_CAP || mgr == 0 {
        return;
    }
    let list = unsafe { *((mgr + 36) as *const u32) };
    if list == 0 {
        return;
    }
    let release_res: unsafe extern "C" fn(u32) -> u32 =
        unsafe { core::mem::transmute(base + 0x887660) };
    for idx in NATIVE_PRELOAD_CAP..cap {
        let slot = (list + 4 * idx) as *mut u32;
        let ptr = unsafe { *slot };
        if ptr != 0 {
            unsafe {
                release_res(ptr);
                *slot = 0;
            }
        }
    }
}

#[forge::hook(offset = 0x3b7cf8)]
unsafe fn qd_loader_run(loader: u32, mgr: u32) -> u32 {
    if mgr == 0 {
        return original!(loader, mgr);
    }
    let base = forge::mem::text_addr();
    let s_quest = unsafe { *((base + 0x188ad90) as *const u32) };
    let qgroup = if s_quest != 0 {
        unsafe { *((s_quest + 180) as *const u32) }
    } else {
        0
    };
    let group_count = if qgroup != 0 {
        unsafe { *((qgroup + 100) as *const u32) }
    } else {
        0
    };
    let cap = group_count.max(NATIVE_PRELOAD_CAP).min(MAX_UI_LIST_LEN as u32);
    if cap <= NATIVE_PRELOAD_CAP {
        PRELOAD_CAPS.with(|m| m.remove(&mgr));
        return original!(loader, mgr);
    }

    let allocator = unsafe { *((base + 0x18a6364) as *const u32) };
    if allocator == 0 {
        PRELOAD_CAPS.with(|m| m.remove(&mgr));
        return original!(loader, mgr);
    }
    let alloc_vtbl = unsafe { *(allocator as *const u32) };
    let old_ptr = unsafe { *((mgr + 36) as *const u32) };
    if old_ptr != 0 {
        let free_fn: unsafe extern "C" fn(u32, u32) =
            unsafe { core::mem::transmute(*((alloc_vtbl + 52) as *const u32)) };
        unsafe {
            free_fn(allocator, old_ptr);
            *((mgr + 36) as *mut u32) = 0;
        }
    }

    let mgr_vtbl = unsafe { *(mgr as *const u32) };
    let get_dti: unsafe extern "C" fn(u32) -> u32 =
        unsafe { core::mem::transmute(*((mgr_vtbl + 20) as *const u32)) };
    let dti = unsafe { get_dti(mgr) };
    let tag = if dti != 0 {
        unsafe { *((dti + 28) as *const u32) }
    } else {
        0
    };
    let byte_len = cap * 4;
    let alloc_fn: unsafe extern "C" fn(u32, u32, u32, u32) -> u32 =
        unsafe { core::mem::transmute(*((alloc_vtbl + 32) as *const u32)) };
    let buf = unsafe { alloc_fn(allocator, byte_len, 16, tag) };
    if buf == 0 {
        PRELOAD_CAPS.with(|m| m.remove(&mgr));
        return original!(loader, mgr);
    }

    unsafe {
        core::ptr::write_bytes(buf as *mut u8, 0, byte_len as usize);
        *((mgr + 36) as *mut u32) = buf;
        *((mgr + 40) as *mut u32) = 0;
        *((mgr + 44) as *mut u32) = 0;
        *((mgr + 48) as *mut u32) = 0;
        *((mgr + 55200) as *mut u8) = 0;
        for off in 499u32..=506u32 {
            *((mgr + off) as *mut u8) = 0xff;
        }
    }
    PRELOAD_CAPS.with(|m| m.insert(mgr, cap));

    let lang_mgr = unsafe { *((base + 0x188ca48) as *const u32) };
    let lobby = if lang_mgr != 0 {
        unsafe { *((lang_mgr + 76) as *const u8) as u32 }
    } else {
        0
    };
    let step_fn: unsafe extern "C" fn(u32, u32) -> u32 =
        unsafe { core::mem::transmute(base + 0x3b7de8) };
    loop {
        let done = unsafe { step_fn(mgr, lobby) };
        if done == 1 {
            return done;
        }
    }
}

#[forge::hook(offset = 0x3b7de8)]
unsafe fn qd_loader_step(mgr: u32, lobby: u32) -> u32 {
    let cap = PRELOAD_CAPS.with(|m| m.get(&mgr).copied());
    let Some(cap) = cap.filter(|&c| c > NATIVE_PRELOAD_CAP) else {
        return original!(mgr, lobby);
    };
    let base = forge::mem::text_addr();
    let s_quest = unsafe { *((base + 0x188ad90) as *const u32) };
    if s_quest == 0 {
        return 1;
    }
    let qgroup = unsafe { *((s_quest + 180) as *const u32) };
    if qgroup == 0 {
        return 1;
    }
    let list = unsafe { *((mgr + 36) as *const u32) };
    if list == 0 {
        return 1;
    }
    let state = unsafe { *((mgr + 48) as *const u32) };
    if state == 2 {
        return 1;
    }
    let total = unsafe { *((qgroup + 100) as *const u32) };
    if state == 1 {
        let loaded = unsafe { *((mgr + 40) as *const i32) };
        if loaded != 0 {
            let mut in_flight = 0i32;
            if loaded > 0 {
                for i in 0..loaded as u32 {
                    let res = unsafe { *((list + 4 * i) as *const u32) };
                    if res != 0 && (unsafe { *((res + 80) as *const u32) } & 1) == 0 {
                        in_flight += 1;
                    }
                }
                if in_flight >= 32 {
                    return 0;
                }
            }
            let cursor = unsafe { *((mgr + 44) as *const u32) };
            if cursor < total {
                if (loaded as u32) < cap {
                    unsafe { *((mgr + 48) as *mut u32) = 0 };
                    return 0;
                }
                if in_flight != 0 {
                    return 0;
                }
                unsafe { *((mgr + 48) as *mut u32) = 2 };
                return 0;
            }
            if in_flight != 0 {
                return 0;
            }
        }
        unsafe { *((mgr + 48) as *mut u32) = 2 };
        return 0;
    }
    if state == 0 {
        let s_res = unsafe { *((base + 0x2126a64) as *const u32) };
        if s_res == 0 {
            unsafe { *((mgr + 48) as *mut u32) = 1 };
            return 0;
        }
        let get_group_entry: unsafe extern "C" fn(u32, u32) -> u32 =
            unsafe { core::mem::transmute(base + 0x39bd1c) };
        let lobby_filter: unsafe extern "C" fn(u32, u32, u32) -> u32 =
            unsafe { core::mem::transmute(base + 0x3b8090) };
        let res_vtbl = unsafe { *(s_res as *const u32) };
        let load_res: unsafe extern "C" fn(u32, u32, *const c_char, u32) -> u32 =
            unsafe { core::mem::transmute(*((res_vtbl + 48) as *const u32)) };
        let dti_ptr = base + 0x188ab98;

        while unsafe { *((mgr + 44) as *const u32) } < total
            && (unsafe { *((mgr + 40) as *const i32) } as u32) < cap
        {
            let idx = unsafe { *((mgr + 44) as *const u32) };
            unsafe { *((mgr + 44) as *mut u32) = idx + 1 };
            let entry = unsafe { get_group_entry(qgroup, idx) };
            let qid = if entry != 0 {
                unsafe { *((entry + 4) as *const u32) }
            } else {
                0
            };
            if qid != 0 && unsafe { (lobby_filter(mgr, qid, lobby) & 0xff) != 0 } {
                let mut path = StackCString::<64>::new();
                let _ = write!(path, "loc\\quest\\questData\\questData_{qid:07}");
                let loaded = unsafe { *((mgr + 40) as *const u32) };
                let res = unsafe { load_res(s_res, dti_ptr, path.as_ptr(), 2) };
                unsafe { *((list + 4 * loaded) as *mut u32) = res };
                if res != 0 {
                    unsafe {
                        *((mgr + 40) as *mut u32) = loaded + 1;
                        *((mgr + 48) as *mut u32) = 1;
                    }
                    return 0;
                }
            }
        }
        unsafe { *((mgr + 48) as *mut u32) = 1 };
        return 0;
    }
    0
}

#[forge::hook(offset = 0x3b62d8)]
unsafe fn release_quest_list_sync(mgr: u32) -> u32 {
    if mgr != 0 {
        clear_manager_ext(mgr);
        if let Some(cap) = PRELOAD_CAPS.with(|m| m.remove(&mgr)) {
            unsafe { release_extra_preload(forge::mem::text_addr(), mgr, cap) };
        }
    }
    original!(mgr)
}

#[forge::hook(offset = 0x3b651c)]
unsafe fn release_quest_list_async(mgr: u32) -> u32 {
    if mgr != 0 {
        let state = unsafe { *((mgr + 498) as *const u8) };
        if state == 0 {
            clear_manager_ext(mgr);
            if let Some(cap) = PRELOAD_CAPS.with(|m| m.remove(&mgr)) {
                unsafe { release_extra_preload(forge::mem::text_addr(), mgr, cap) };
            }
        } else if state == 3 {
            clear_manager_ext(mgr);
            PRELOAD_CAPS.with(|m| m.remove(&mgr));
        }
    }
    original!(mgr)
}

// --- Layer 2: Counter buckets (0..=23), urgent (0..=4), special permit (0..=17) ---

#[forge::hook(offset = 0x3ba8fc)]
unsafe fn rebuild_counter_buckets(mgr: u32) -> u32 {
    if mgr != 0 {
        clear_manager_ext(mgr);
    }
    original!(mgr)
}

#[forge::hook(offset = 0x3bc234)]
unsafe fn rebuild_dlc_event_buckets(mgr: u32, rank: u32) -> u32 {
    if mgr != 0 {
        MANAGERS.with(|map| {
            if let Some(ext) = map.get_mut(&mgr) {
                ext.buckets[15] = None;
                ext.buckets[16] = None;
                ext.buckets[17] = None;
            }
        });
    }
    original!(mgr, rank)
}

#[forge::hook(offset = 0x3bc458)]
unsafe fn rebuild_dlc_challenge_buckets(mgr: u32) -> u32 {
    if mgr != 0 {
        MANAGERS.with(|map| {
            if let Some(ext) = map.get_mut(&mgr) {
                ext.buckets[19] = None;
            }
        });
    }
    original!(mgr)
}

unsafe fn resolve_native_bucket_buf(base: u32, mgr: u32, bucket: u32) -> Option<u32> {
    if bucket as usize >= BUCKET_COUNT {
        return None;
    }
    let table = unsafe { *((mgr + 52) as *const u32) };
    if table == 0 {
        return None;
    }
    let lang_mgr = unsafe { *((base + 0x188ca48) as *const u32) };
    if lang_mgr == 0 {
        return None;
    }
    let lobby = unsafe { *((lang_mgr + 76) as *const i8) };
    if !(0..=7).contains(&lobby) {
        return None;
    }
    let row = unsafe { *((base + 0x159f0b0 + 4 * (lobby as u32)) as *const u32) };
    let slot_idx = unsafe { *((base + 0x1753ff4 + 24 * row + bucket) as *const i8) };
    if slot_idx < 0 {
        return None;
    }
    let buf = table.wrapping_add(396u32.wrapping_mul(slot_idx as i16 as u32));
    (buf != 0).then_some(buf)
}

unsafe fn append_counter_bucket_ext(base: u32, mgr: u32, bucket: u32, quest_id: u32) -> u32 {
    let Some(buf) = (unsafe { resolve_native_bucket_buf(base, mgr, bucket) }) else {
        return 0;
    };
    let count_ptr = (mgr + 56 + 2 * bucket) as *mut u16;
    let b_idx = bucket as usize;
    MANAGERS.with(|map| {
        if let Some(ext) = map.get_mut(&mgr)
            && let Some(vec) = ext.buckets[b_idx].as_mut()
        {
            if !vec.contains(&quest_id) && vec.len() < MAX_UI_LIST_LEN {
                vec.push(quest_id);
            }
            return vec.len() as u32;
        }
        let native_count = unsafe { *count_ptr } as usize;
        let clamped = native_count.min(NATIVE_BUCKET_CAP);
        for i in 0..clamped {
            if unsafe { *((buf + 4 * i as u32) as *const u32) } == quest_id {
                return buf;
            }
        }
        if clamped < NATIVE_BUCKET_CAP {
            unsafe {
                *((buf + 4 * clamped as u32) as *mut u32) = quest_id;
                let next = clamped as u16 + 1;
                *count_ptr = next;
                return next as u32;
            }
        }
        let mut vec = Vec::with_capacity(NATIVE_BUCKET_CAP + 16);
        for i in 0..NATIVE_BUCKET_CAP {
            vec.push(unsafe { *((buf + 4 * i as u32) as *const u32) });
        }
        vec.push(quest_id);
        let len = vec.len() as u32;
        map.entry(mgr).or_insert_with(ManagerExt::new).buckets[b_idx] = Some(vec);
        len
    })
}

unsafe fn append_urgent_ext(mgr: u32, rank_band: u32, quest_id: u32) -> u32 {
    let band = rank_band as usize;
    if band >= URGENT_BAND_COUNT {
        return 0;
    }
    let count_ptr = (mgr + 424 + 2 * rank_band) as *mut u16;
    let list = mgr + (rank_band << 6) + 104;
    MANAGERS.with(|map| {
        if let Some(ext) = map.get_mut(&mgr)
            && let Some(vec) = ext.urgent[band].as_mut()
        {
            if !vec.contains(&quest_id) && vec.len() < MAX_UI_LIST_LEN {
                vec.push(quest_id);
            }
            return count_ptr as u32;
        }
        let native_count = (unsafe { *count_ptr } as usize).min(NATIVE_URGENT_CAP);
        for i in 0..native_count {
            if unsafe { *((list + 4 * i as u32) as *const u32) } == quest_id {
                return count_ptr as u32;
            }
        }
        if native_count < NATIVE_URGENT_CAP {
            unsafe {
                *((list + 4 * native_count as u32) as *mut u32) = quest_id;
                *count_ptr = native_count as u16 + 1;
            }
            return count_ptr as u32;
        }
        let mut vec = Vec::with_capacity(NATIVE_URGENT_CAP + 8);
        for i in 0..NATIVE_URGENT_CAP {
            vec.push(unsafe { *((list + 4 * i as u32) as *const u32) });
        }
        vec.push(quest_id);
        map.entry(mgr).or_insert_with(ManagerExt::new).urgent[band] = Some(vec);
        count_ptr as u32
    })
}

unsafe fn append_special_permit_ext(mgr: u32, idx: u32, quest_id: u32) -> u32 {
    let sp = idx as usize;
    if sp >= SP_GROUP_COUNT {
        return 0;
    }
    let table = unsafe { *((mgr + 436) as *const u32) };
    if table == 0 {
        return 0;
    }
    let buf = table + ((idx << 6) & 0x3fc0);
    let count_ptr = (mgr + 440 + 2 * idx) as *mut u16;
    MANAGERS.with(|map| {
        if let Some(ext) = map.get_mut(&mgr)
            && let Some(vec) = ext.special[sp].as_mut()
        {
            if !vec.contains(&quest_id) && vec.len() < MAX_UI_LIST_LEN {
                vec.push(quest_id);
                unsafe { *count_ptr = vec.len() as u16 };
            }
            return vec.len() as u32;
        }
        let native_count = (unsafe { *count_ptr } as usize).min(NATIVE_SP_CAP);
        for i in 0..native_count {
            if unsafe { *((buf + 4 * i as u32) as *const u32) } == quest_id {
                return buf;
            }
        }
        if native_count < NATIVE_SP_CAP {
            unsafe {
                *((buf + 4 * native_count as u32) as *mut u32) = quest_id;
                let next = native_count as u16 + 1;
                *count_ptr = next;
                return next as u32;
            }
        }
        let mut vec = Vec::with_capacity(NATIVE_SP_CAP + 8);
        for i in 0..NATIVE_SP_CAP {
            vec.push(unsafe { *((buf + 4 * i as u32) as *const u32) });
        }
        vec.push(quest_id);
        let len = vec.len() as u16;
        unsafe { *count_ptr = len };
        map.entry(mgr).or_insert_with(ManagerExt::new).special[sp] = Some(vec);
        len as u32
    })
}

enum NativeDest {
    None,
    Bucket(u32),
    Urgent(u32),
    SpecialPermit(u32),
}

fn bucket_is_at_cap(mgr: u32, bucket: u32) -> bool {
    let idx = bucket as usize;
    if idx >= BUCKET_COUNT {
        return false;
    }
    let native_full = unsafe { *((mgr + 56 + 2 * bucket) as *const u16) as usize } >= NATIVE_BUCKET_CAP;
    native_full
        || MANAGERS.with(|m| m.get(&mgr).is_some_and(|e| e.buckets[idx].is_some()))
}

fn urgent_is_at_cap(mgr: u32, band: u32) -> bool {
    let idx = band as usize;
    if idx >= URGENT_BAND_COUNT {
        return false;
    }
    let native_full = unsafe { *((mgr + 424 + 2 * band) as *const u16) as usize } >= NATIVE_URGENT_CAP;
    native_full
        || MANAGERS.with(|m| m.get(&mgr).is_some_and(|e| e.urgent[idx].is_some()))
}

fn sp_is_at_cap(mgr: u32, idx: u32) -> bool {
    let sp = idx as usize;
    if sp >= SP_GROUP_COUNT {
        return false;
    }
    let native_full = unsafe { *((mgr + 440 + 2 * idx) as *const u16) as usize } >= NATIVE_SP_CAP;
    native_full
        || MANAGERS.with(|m| m.get(&mgr).is_some_and(|e| e.special[sp].is_some()))
}

unsafe fn classify_native_dest(
    base: u32,
    mgr: u32,
    quest_id: u32,
    bucket: u32,
    desc: u32,
) -> NativeDest {
    let mil = (quest_id / 1_000_000) % 10;
    let cat = (quest_id / 10_000) % 10;
    if mil == 1 && cat != 2 {
        return NativeDest::Bucket(bucket & 0xff);
    }
    let kind = if mil == 1 { 2 } else { cat & 0xf };
    match kind {
        4 => {
            let star = (quest_id / 100) % 100;
            let seq = quest_id % 100;
            if (1..=18).contains(&star) && (1..=16).contains(&seq) {
                return NativeDest::SpecialPermit(star - 1);
            }
        }
        3 => {
            let star = (quest_id / 100) % 100;
            let seq = quest_id % 100;
            if (1..=3).contains(&star) && (1..=99).contains(&seq) {
                return NativeDest::Bucket(20 + (star - 1));
            }
            return NativeDest::None;
        }
        2 => {
            return match mil {
                0 => NativeDest::Bucket(18),
                1 => NativeDest::Bucket(19),
                _ => NativeDest::None,
            };
        }
        _ => {}
    }
    let get_rank_band: unsafe extern "C" fn(u32, u32, u32) -> u32 =
        unsafe { core::mem::transmute(base + 0x3bc5f0) };
    let rank_band = unsafe { get_rank_band(mgr, quest_id, desc) };
    let cleared = unsafe { is_quest_cleared_native(base, quest_id) };
    if rank_band != 5 && !cleared {
        NativeDest::Urgent(rank_band)
    } else {
        NativeDest::Bucket(bucket & 0xff)
    }
}

#[forge::hook(offset = 0x3bb318)]
unsafe fn insert_counter_quest(mgr: u32, quest_id: u32, bucket: u32, desc: u32) -> u32 {
    let base = forge::mem::text_addr();
    let is_special: unsafe extern "C" fn(u32, u32, u32, u32, u32) -> u32 =
        unsafe { core::mem::transmute(base + 0x3bb9f0) };

    if let Some((category, star)) = crate::quest::manifest_category_star(quest_id) {
        let get_rank_band: unsafe extern "C" fn(u32, u32, u32) -> u32 =
            unsafe { core::mem::transmute(base + 0x3bc5f0) };
        let rank_band = unsafe { get_rank_band(mgr, quest_id, desc) };
        let cleared = unsafe { is_quest_cleared_native(base, quest_id) };
        if unsafe { is_special(mgr, desc, 0, 0, 1) } == 1 {
            unsafe { append_counter_bucket_ext(base, mgr, 23, quest_id) };
        }
        return match category {
            QuestCategory::Village | QuestCategory::Hub => {
                if rank_band != 5 && !cleared {
                    unsafe { append_urgent_ext(mgr, rank_band, quest_id) }
                } else {
                    unsafe { append_counter_bucket_ext(base, mgr, star as u32, quest_id) }
                }
            }
            QuestCategory::Arena => unsafe { append_counter_bucket_ext(base, mgr, 18, quest_id) },
            QuestCategory::Training => {
                if (1..=3).contains(&star) {
                    unsafe { append_counter_bucket_ext(base, mgr, 20 + (star as u32 - 1), quest_id) }
                } else {
                    0
                }
            }
            QuestCategory::SpecialPermit => {
                if (1..=18).contains(&star) {
                    unsafe { append_special_permit_ext(mgr, star as u32 - 1, quest_id) }
                } else {
                    0
                }
            }
        };
    }

    // Non-manifest (retail or C ABI) quest: pass straight through to native unless
    // either the daily bucket or the primary destination is at native capacity.
    let daily_full = bucket_is_at_cap(mgr, 23);
    let dest = unsafe { classify_native_dest(base, mgr, quest_id, bucket, desc) };
    let dest_full = match dest {
        NativeDest::None => false,
        NativeDest::Bucket(b) => bucket_is_at_cap(mgr, b),
        NativeDest::Urgent(band) => urgent_is_at_cap(mgr, band),
        NativeDest::SpecialPermit(idx) => sp_is_at_cap(mgr, idx),
    };
    if !daily_full && !dest_full {
        return original!(mgr, quest_id, bucket, desc);
    }
    if unsafe { is_special(mgr, desc, 0, 0, 1) } == 1 {
        unsafe { append_counter_bucket_ext(base, mgr, 23, quest_id) };
    }
    match dest {
        NativeDest::None => 0,
        NativeDest::Bucket(b) => unsafe { append_counter_bucket_ext(base, mgr, b, quest_id) },
        NativeDest::Urgent(band) => unsafe { append_urgent_ext(mgr, band, quest_id) },
        NativeDest::SpecialPermit(idx) => unsafe { append_special_permit_ext(mgr, idx, quest_id) },
    }
}

#[forge::hook(offset = 0x3bc96c)]
unsafe fn get_bucket_ptr(mgr: u32, bucket: u32) -> u32 {
    if mgr != 0 && (bucket as usize) < BUCKET_COUNT && unsafe { *((mgr + 52) as *const u32) } != 0 {
        if let Some(ptr) = MANAGERS.with(|map| {
            map.get(&mgr)
                .and_then(|ext| ext.buckets[bucket as usize].as_ref())
                .filter(|v| !v.is_empty())
                .map(|v| v.as_ptr() as u32)
        }) {
            return ptr;
        }
    }
    original!(mgr, bucket)
}

#[forge::hook(offset = 0x3bc9f8)]
unsafe fn get_bucket_count(mgr: u32, bucket: u32) -> u32 {
    if mgr != 0 && (bucket as usize) < BUCKET_COUNT {
        if let Some(len) = MANAGERS.with(|map| {
            map.get(&mgr)
                .and_then(|ext| ext.buckets[bucket as usize].as_ref())
                .map(|v| v.len().min(MAX_UI_LIST_LEN) as u32)
        }) {
            return len;
        }
    }
    original!(mgr, bucket)
}

#[forge::hook(offset = 0x3bc9e0)]
unsafe fn get_special_permit_ptr(mgr: u32, idx: u32) -> u32 {
    if ACTIVE_SP_CHECK_QID.load(Ordering::Acquire) != 0
        && idx == ACTIVE_SP_CHECK_DEVIANT.load(Ordering::Acquire) as u32
    {
        return (&raw const SP_SINGLE_SLOT) as u32;
    }
    if mgr != 0 && (idx as usize) < SP_GROUP_COUNT && unsafe { *((mgr + 436) as *const u32) } != 0 {
        if let Some(ptr) = MANAGERS.with(|map| {
            map.get(&mgr)
                .and_then(|ext| ext.special[idx as usize].as_ref())
                .filter(|v| !v.is_empty())
                .map(|v| v.as_ptr() as u32)
        }) {
            return ptr;
        }
    }
    original!(mgr, idx)
}

// --- Layer 3: Urgent quest UI overflow & multi-page support ---

unsafe fn urgent_candidates(mgr: u32, rank_band: u32) -> (Vec<u32>, bool) {
    let band = rank_band as usize;
    if mgr == 0 || band >= URGENT_BAND_COUNT {
        return (Vec::new(), false);
    }
    if let Some(vec) = MANAGERS.with(|map| {
        map.get(&mgr)
            .and_then(|ext| ext.urgent[band].as_ref())
            .cloned()
    }) {
        return (vec, true);
    }
    let count = (unsafe { *((mgr + 424 + 2 * rank_band) as *const u16) } as usize).min(NATIVE_URGENT_CAP);
    let list = mgr + (rank_band << 6) + 104;
    let mut out = Vec::with_capacity(count);
    let mut has_custom = false;
    for i in 0..count {
        let qid = unsafe { *((list + 4 * i as u32) as *const u32) };
        if is_valid_custom_quest_id(qid) {
            has_custom = true;
        }
        out.push(qid);
    }
    let needs_override = has_custom || count > 8;
    (out, needs_override)
}

unsafe fn visible_urgent_quests(base: u32, candidates: &[u32]) -> Vec<u32> {
    let mut out = Vec::new();
    for &qid in candidates {
        if qid != 0
            && unsafe { is_quest_visible_native(base, qid) }
            && !unsafe { is_quest_cleared_native(base, qid) }
        {
            out.push(qid);
            if out.len() >= MAX_UI_LIST_LEN {
                break;
            }
        }
    }
    out
}

unsafe fn write_urgent_mirror(ui: u32, visible: &[u32]) {
    unsafe {
        core::ptr::write_bytes((ui + 4416) as *mut u8, 0, 0x44);
        for (i, &qid) in visible.iter().take(NATIVE_URGENT_CAP).enumerate() {
            *((ui + 4416 + 4 * i as u32) as *mut u32) = qid;
        }
        *((ui + 4480) as *mut u32) = visible.len().min(MAX_UI_LIST_LEN) as u32;
    }
}

unsafe fn clear_panel_page(panel: u32) {
    unsafe {
        core::ptr::write_bytes((panel + 56) as *mut u8, 0, 32);
        *((panel + 10) as *mut u16) = 0;
        core::ptr::write_bytes((panel + 12) as *mut u8, 0, 32);
        core::ptr::write_bytes((panel + 4428) as *mut u8, 0, 16);
    }
}

unsafe fn fill_urgent_page(base: u32, mgr: u32, panel: u32, visible: &[u32], page: u16) -> u16 {
    unsafe { clear_panel_page(panel) };
    let start = (page as usize).saturating_mul(8);
    let slice = visible.get(start..).unwrap_or(&[]);
    let n = slice.len().min(8);
    for (i, &qid) in slice.iter().take(n).enumerate() {
        let idx = i as u32;
        let res = unsafe { find_quest_resource(base, mgr, qid) };
        let cleared = u8::from(unsafe { is_quest_cleared_native(base, qid) });
        unsafe {
            *((panel + 12 + 4 * idx) as *mut u32) = qid;
            *((panel + 56 + 4 * idx) as *mut u32) = res;
            *((panel + 4436 + idx) as *mut u8) = cleared;
            *((panel + 4428 + idx) as *mut u8) = 1;
        }
    }
    unsafe { *((panel + 10) as *mut u16) = n as u16 };
    n as u16
}

#[forge::hook(offset = 0x783b48)]
unsafe fn build_star_menu(ui: u32, panel: u32, reset_cursor: u32) -> u32 {
    let ret = original!(ui, panel, reset_cursor);
    if ui == 0 || panel == 0 {
        return ret;
    }
    let rank_idx = unsafe { *((panel + 89) as *const u8) } as usize;
    if rank_idx >= RANK_TO_URGENT_BAND.len() {
        URGENT_PANELS.with(|m| m.remove(&panel));
        return ret;
    }
    let base = forge::mem::text_addr();
    let mgr = unsafe { quest_selector(base) };
    let rank_band = RANK_TO_URGENT_BAND[rank_idx];
    let (candidates, needs_override) = unsafe { urgent_candidates(mgr, rank_band) };
    if !needs_override {
        URGENT_PANELS.with(|m| m.remove(&panel));
        return ret;
    }
    let visible = unsafe { visible_urgent_quests(base, &candidates) };
    unsafe { write_urgent_mirror(ui, &visible) };
    let has_visible = !visible.is_empty();
    URGENT_PANELS.with(|m| {
        if has_visible {
            m.insert(panel, visible);
        } else {
            m.remove(&panel);
        }
    });
    if !has_visible {
        return ret;
    }

    let count = unsafe { *((panel + 96) as *const u8) } as usize;
    let already_present = (0..count.min(8))
        .any(|i| unsafe { *((panel + 97 + i as u32) as *const u8) } == 16);
    if !already_present && count < 8 {
        let last_is_trailing = count > 0
            && matches!(unsafe { *((panel + 97 + (count - 1) as u32) as *const u8) }, 14 | 15);
        let pos = if last_is_trailing { count - 1 } else { count };
        for i in (pos..count).rev() {
            unsafe {
                *((panel + 97 + (i + 1) as u32) as *mut u8) =
                    *((panel + 97 + i as u32) as *const u8);
                *((panel + 4444 + (i + 1) as u32) as *mut u8) =
                    *((panel + 4444 + i as u32) as *const u8);
            }
        }
        let new_count = count + 1;
        unsafe {
            *((panel + 97 + pos as u32) as *mut u8) = 16;
            *((panel + 4444 + pos as u32) as *mut u8) = 0;
            *((panel + 96) as *mut u8) = new_count as u8;
        }
        if reset_cursor != 0 {
            let mut chosen = 0u8;
            for i in (0..new_count).rev() {
                let item = unsafe { *((panel + 97 + i as u32) as *const u8) };
                if (item & 0xfe) != 0x0e {
                    chosen = i as u8;
                    break;
                }
            }
            unsafe { *((panel + 4472) as *mut u8) = chosen };
        }
        let init_cursor: unsafe extern "C" fn(u32, u32, u32, u32) -> u32 =
            unsafe { core::mem::transmute(base + 0x54edec) };
        unsafe { init_cursor(ui + 4976, new_count as u32, 1, 0) };
        let page_size = unsafe { *((ui + 4990) as *const u8) } as u32;
        if page_size != 0 {
            let sel = unsafe { *((panel + 4472) as *const u8) } as u32;
            unsafe {
                *((ui + 4992) as *mut u16) = (sel / page_size) as u16;
                *((ui + 4989) as *mut u8) = (sel % page_size) as u8;
            }
        }
    }
    ret
}

#[forge::hook(offset = 0x784b6c)]
unsafe fn enter_category_or_urgent(ui: u32, panel: u32, category: u32) -> u32 {
    if category != 16 || ui == 0 || panel == 0 {
        return original!(ui, panel, category);
    }
    let rank_idx = unsafe { *((panel + 89) as *const u8) } as usize;
    if rank_idx >= RANK_TO_URGENT_BAND.len() {
        URGENT_PANELS.with(|m| m.remove(&panel));
        return original!(ui, panel, category);
    }
    let base = forge::mem::text_addr();
    let mgr = unsafe { quest_selector(base) };
    let rank_band = RANK_TO_URGENT_BAND[rank_idx];
    let (candidates, needs_override) = unsafe { urgent_candidates(mgr, rank_band) };
    if !needs_override {
        URGENT_PANELS.with(|m| m.remove(&panel));
        return original!(ui, panel, category);
    }
    unsafe { clear_panel_page(panel) };
    let visible = unsafe { visible_urgent_quests(base, &candidates) };
    unsafe { write_urgent_mirror(ui, &visible) };
    if visible.is_empty() {
        URGENT_PANELS.with(|m| m.remove(&panel));
        return 0;
    }
    let filled = unsafe { fill_urgent_page(base, mgr, panel, &visible, 0) };
    URGENT_PANELS.with(|m| m.insert(panel, visible));
    u32::from(filled != 0)
}

#[forge::hook(offset = 0x54b994)]
unsafe fn fill_quest_list_page(
    list: u32,
    panel: u32,
    page: u32,
    is_arena: u32,
    use_cache: u32,
) -> u32 {
    if is_arena != 1 && panel != 0 && unsafe { *((panel + 7) as *const u8) } == 16 {
        if let Some(visible) = URGENT_PANELS.with(|m| m.get(&panel).cloned()) {
            if use_cache == 0 && list != 0 {
                unsafe { core::ptr::write_bytes((list + 92) as *mut u8, 0, 0x1000) };
            }
            let base = forge::mem::text_addr();
            let mgr = unsafe { quest_selector(base) };
            unsafe { fill_urgent_page(base, mgr, panel, &visible, page as u16) };
            return visible.len().min(MAX_UI_LIST_LEN) as u32;
        }
    }
    original!(list, panel, page, is_arena, use_cache)
}

// --- Layer 4: Special Permit (Deviant) UI overflow & custom-ID support ---

unsafe fn sp_candidates(mgr: u32, idx: u32) -> (Vec<u32>, bool) {
    let sp = idx as usize;
    if mgr == 0 || sp >= SP_GROUP_COUNT {
        return (Vec::new(), false);
    }
    if let Some(vec) = MANAGERS.with(|map| {
        map.get(&mgr)
            .and_then(|ext| ext.special[sp].as_ref())
            .cloned()
    }) {
        return (vec, true);
    }
    let table = unsafe { *((mgr + 436) as *const u32) };
    if table == 0 {
        return (Vec::new(), false);
    }
    let count = (unsafe { *((mgr + 440 + 2 * idx) as *const u16) } as usize).min(NATIVE_SP_CAP);
    let buf = table + ((idx << 6) & 0x3fc0);
    let mut out = Vec::with_capacity(count);
    let mut has_custom = false;
    for i in 0..count {
        let qid = unsafe { *((buf + 4 * i as u32) as *const u32) };
        if is_valid_custom_quest_id(qid) {
            has_custom = true;
        }
        out.push(qid);
    }
    let needs_override = has_custom || (sp >= 12 && count > 6);
    (out, needs_override)
}

// Preserve GU's sequential unlock prefix for retail deviant levels while
// evaluating custom special-permit quests (`>= 10_000_000`) independently.
unsafe fn visible_special_permit(base: u32, candidates: &[u32]) -> Vec<u32> {
    let mut out = Vec::new();
    let mut retail_blocked = false;
    for &qid in candidates {
        if qid == 0 {
            continue;
        }
        if is_valid_custom_quest_id(qid) {
            if unsafe { is_quest_visible_native(base, qid) } {
                out.push(qid);
            }
        } else if !retail_blocked {
            if unsafe { is_quest_visible_native(base, qid) } {
                out.push(qid);
            } else {
                retail_blocked = true;
            }
        }
        if out.len() >= MAX_UI_LIST_LEN {
            break;
        }
    }
    out
}

unsafe fn any_sp_needs_override(mgr: u32) -> bool {
    for idx in 0..SP_GROUP_COUNT as u32 {
        let (_, needs) = unsafe { sp_candidates(mgr, idx) };
        if needs {
            return true;
        }
    }
    false
}

#[forge::hook(offset = 0x783074)]
unsafe fn build_counter_categories(ui: u32, panel: u32) -> u32 {
    let ret = original!(ui, panel);
    if panel == 0 {
        return ret;
    }
    let base = forge::mem::text_addr();
    let mgr = unsafe { quest_selector(base) };
    if mgr == 0 || !unsafe { any_sp_needs_override(mgr) } {
        return ret;
    }
    for slot in 0u32..5 {
        if unsafe { *((panel + 4465 + slot) as *const u8) } == 3
            && unsafe { *((panel + 4460 + slot) as *const u8) } == 0
        {
            for idx in 0..SP_GROUP_COUNT as u32 {
                let (cands, _) = unsafe { sp_candidates(mgr, idx) };
                if !unsafe { visible_special_permit(base, &cands) }.is_empty() {
                    unsafe { *((panel + 4460 + slot) as *mut u8) = 1 };
                    break;
                }
            }
            break;
        }
    }
    ret
}

#[forge::hook(offset = 0x783fb0)]
unsafe fn build_special_permit_menu(ui: u32, panel: u32) -> u32 {
    let base = forge::mem::text_addr();
    let mgr = unsafe { quest_selector(base) };
    if ui == 0 || panel == 0 || mgr == 0 || !unsafe { any_sp_needs_override(mgr) } {
        return original!(ui, panel);
    }

    unsafe {
        *((panel + 4456) as *mut u32) = 0;
        *((panel + 4452) as *mut u32) = 0;
    }
    let get_tickets: unsafe extern "C" fn(u32) -> u32 =
        unsafe { core::mem::transmute(base + 0x54ceec) };
    let mut visible_groups = 0u32;

    for idx in 0..SP_GROUP_COUNT as u32 {
        let reset_slot = panel + 6 * idx;
        unsafe {
            *((reset_slot + 4474) as *mut u16) = 0xffff;
            *((reset_slot + 4476) as *mut u16) = 0;
            *((reset_slot + 4478) as *mut u8) = 0;
            *((reset_slot + 4479) as *mut u8) = 0;
        }
        let (cands, _) = unsafe { sp_candidates(mgr, idx) };
        if cands.is_empty() {
            continue;
        }
        let visible = unsafe { visible_special_permit(base, &cands) };
        if visible.is_empty() {
            continue;
        }

        let name_id = unsafe { *((base + 0x1650a3e + 2 * idx) as *const u16) };
        let tickets = unsafe { get_tickets(idx) as u16 };
        let mut cleared = 0u32;
        let mut locked = 0u32;
        let mut retail_blocked = false;
        for &qid in &cands {
            if unsafe { is_quest_cleared_native(base, qid) } {
                cleared += 1;
            } else if is_valid_custom_quest_id(qid) {
                if !unsafe { is_quest_visible_native(base, qid) } {
                    locked += 1;
                }
            } else if retail_blocked || !unsafe { is_quest_visible_native(base, qid) } {
                retail_blocked = true;
                locked += 1;
            }
        }
        let total = cands.len() as u32;
        let crown = if cleared == total {
            2u8
        } else if cleared == total.saturating_sub(locked) {
            1u8
        } else {
            0u8
        };

        let dst = panel + 6 * visible_groups;
        unsafe {
            *((dst + 4478) as *mut u8) = idx as u8;
            *((dst + 4474) as *mut u16) = name_id;
            *((dst + 4476) as *mut u16) = tickets;
            *((dst + 4479) as *mut u8) = crown;
        }
        visible_groups += 1;
    }

    let init_cursor: unsafe extern "C" fn(u32, u32, u32, u32) -> u32 =
        unsafe { core::mem::transmute(base + 0x54edec) };
    let set_pages: unsafe extern "C" fn(u32, u32, u32) -> u32 =
        unsafe { core::mem::transmute(base + 0x54ee34) };
    let mut result = if visible_groups >= 8 {
        unsafe {
            init_cursor(ui + 5012, 8, 1, 0);
            set_pages(ui + 5012, visible_groups, 3)
        }
    } else {
        unsafe { init_cursor(ui + 5012, visible_groups, 1, 0) }
    };
    if visible_groups != 0 {
        let page_size = unsafe { *((ui + 5026) as *const u8) } as u32;
        if page_size != 0 {
            let sel = unsafe { *((panel + 4473) as *const u8) } as u32;
            result = sel % page_size;
            unsafe {
                *((ui + 5028) as *mut u16) = (sel / page_size) as u16;
                *((ui + 5025) as *mut u8) = result as u8;
            }
        }
    }
    result
}

#[forge::hook(offset = 0x54d7b8)]
unsafe fn open_special_permit_list(list: u32, panel: u32) -> u32 {
    if list == 0 || panel == 0 {
        return original!(list, panel);
    }
    let sel_row = unsafe { *((panel + 4473) as *const u8) } as u32;
    let deviant_idx = unsafe { *((panel + 6 * sel_row + 4478) as *const u8) } as u32;
    let base = forge::mem::text_addr();
    let mgr = unsafe { quest_selector(base) };
    if deviant_idx as usize >= SP_GROUP_COUNT || mgr == 0 {
        SP_PANELS.with(|m| m.remove(&panel));
        return original!(list, panel);
    }
    let (cands, needs_override) = unsafe { sp_candidates(mgr, deviant_idx) };
    if !needs_override {
        SP_PANELS.with(|m| m.remove(&panel));
        return original!(list, panel);
    }
    unsafe { *((panel + 8) as *mut u16) = 0 };
    let visible = unsafe { visible_special_permit(base, &cands) };
    if visible.is_empty() {
        SP_PANELS.with(|m| m.remove(&panel));
        return 0;
    }

    let total = visible.len().min(MAX_UI_LIST_LEN) as u32;
    let init_cursor: unsafe extern "C" fn(u32, u32, u32, u32) -> u32 =
        unsafe { core::mem::transmute(base + 0x54edec) };
    let set_pages: unsafe extern "C" fn(u32, u32, u32) -> u32 =
        unsafe { core::mem::transmute(base + 0x54ee34) };
    let reset_cursor: unsafe extern "C" fn(u32, u32) -> u32 =
        unsafe { core::mem::transmute(base + 0x54ecc0) };
    if total > 7 {
        unsafe {
            init_cursor(list + 4, 8, 1, 0);
            set_pages(list + 4, total, 3);
        }
    } else {
        unsafe { init_cursor(list + 4, total, 1, 0) };
    }
    unsafe { reset_cursor(list + 4, 0) };

    let tickets = unsafe { owned_sp_tickets(base, deviant_idx) };
    for i in 0..8usize {
        let can_pick = visible
            .get(i)
            .is_some_and(|&qid| tickets >= unsafe { sp_ticket_cost(base, mgr, qid) });
        unsafe { *((panel + 4428 + i as u32) as *mut u8) = u8::from(can_pick) };
    }

    SP_PANELS.with(|m| m.insert(panel, visible));
    unsafe {
        init_cursor(list + 40, 3, 9, 0);
        let set_guide: unsafe extern "C" fn(u32, u32, u32, u32, u32, u32) -> u32 =
            core::mem::transmute(base + 0x65e5bc);
        set_guide(4, 1, 1, 2, 0, 0);
        if *((list + 80) as *const u32) == 0 {
            let bind_detail: unsafe extern "C" fn(u32, u32) -> u32 =
                core::mem::transmute(base + 0x613e18);
            bind_detail(0, list + 40);
        }
    }
    1
}

#[forge::hook(offset = 0x54cb3c)]
unsafe fn fill_special_permit_page(list: u32, panel: u32) -> u32 {
    let Some(visible) = (panel != 0)
        .then(|| SP_PANELS.with(|m| m.get(&panel).cloned()))
        .flatten()
    else {
        return original!(list, panel);
    };
    let base = forge::mem::text_addr();
    let mgr = unsafe { quest_selector(base) };
    let sel_row = unsafe { *((panel + 4473) as *const u8) } as u32;
    let deviant_idx = unsafe { *((panel + 6 * sel_row + 4478) as *const u8) } as u32;
    let page_size = unsafe { *((list + 18) as *const u8) } as usize;
    let page_idx = unsafe { *((list + 20) as *const u16) } as usize;
    let tickets = unsafe { owned_sp_tickets(base, deviant_idx) };

    unsafe { clear_panel_page(panel) };
    let start = page_size.saturating_mul(page_idx);
    let slice = visible.get(start..).unwrap_or(&[]);
    let n = slice.len().min(8);
    for (i, &qid) in slice.iter().take(n).enumerate() {
        let idx = i as u32;
        let res = unsafe { find_quest_resource(base, mgr, qid) };
        let cleared = u8::from(unsafe { is_quest_cleared_native(base, qid) });
        let can_pick = u8::from(tickets >= unsafe { sp_ticket_cost(base, mgr, qid) });
        unsafe {
            *((panel + 12 + 4 * idx) as *mut u32) = qid;
            *((panel + 56 + 4 * idx) as *mut u32) = res;
            *((panel + 4436 + idx) as *mut u8) = cleared;
            *((panel + 4428 + idx) as *mut u8) = can_pick;
        }
    }
    unsafe { *((panel + 10) as *mut u16) = n as u16 };
    0
}

#[forge::hook(offset = 0x618324)]
unsafe fn draw_special_permit_list(
    uio: u32,
    cursor: u32,
    tickets: u32,
    descs: u32,
    costs: u32,
    news: u32,
    clears: u32,
) -> u32 {
    if descs != 0 && costs != 0 {
        let mut local_costs = [0u32; 8];
        for (i, slot) in local_costs.iter_mut().enumerate() {
            let desc = unsafe { *((descs + 4 * i as u32) as *const u32) };
            *slot = if desc != 0 {
                unsafe { *((desc + 223) as *const u8) as u32 }
            } else {
                0
            };
        }
        return original!(
            uio,
            cursor,
            tickets,
            descs,
            local_costs.as_ptr() as u32,
            news,
            clears
        );
    }
    original!(uio, cursor, tickets, descs, costs, news, clears)
}

#[forge::hook(offset = 0x54db40)]
unsafe fn has_enough_sp_tickets(deviant_idx: u32) -> u32 {
    let base = forge::mem::text_addr();
    let mgr = unsafe { quest_selector(base) };
    if (deviant_idx as usize) < SP_GROUP_COUNT && mgr != 0 {
        let (cands, needs_override) = unsafe { sp_candidates(mgr, deviant_idx) };
        if needs_override {
            let tickets = unsafe { owned_sp_tickets(base, deviant_idx) };
            let visible = unsafe { visible_special_permit(base, &cands) };
            let ok = visible
                .iter()
                .any(|&qid| tickets >= unsafe { sp_ticket_cost(base, mgr, qid) });
            return u32::from(ok);
        }
    }
    original!(deviant_idx)
}

#[forge::hook(offset = 0x3b98cc)]
unsafe fn quest_seq_mod100(mgr: u32, quest_id: u32) -> u32 {
    let active = ACTIVE_SP_CHECK_QID.load(Ordering::Acquire);
    if active != 0 && active == quest_id {
        let deviant = ACTIVE_SP_CHECK_DEVIANT.load(Ordering::Acquire);
        return if deviant >= 12 { 11 } else { 1 };
    }
    if is_valid_custom_quest_id(quest_id) {
        if let Some((QuestCategory::SpecialPermit, star)) =
            crate::quest::manifest_category_star(quest_id)
        {
            return if star >= 13 { 11 } else { 1 };
        }
        let seq = original!(mgr, quest_id);
        return if seq == 0 || seq > 16 || seq == 15 { 1 } else { seq };
    }
    original!(mgr, quest_id)
}

#[forge::hook(offset = 0x3b85d8)]
unsafe fn prepare_quest_awards(mgr: u32) -> u32 {
    if mgr == 0 {
        return original!(mgr);
    }
    let active_qid = unsafe { *((mgr + 3432) as *const u32) };
    if is_valid_custom_quest_id(active_qid) {
        for off in 499u32..=506u32 {
            unsafe { *((mgr + off) as *mut u8) = 0xff };
        }
        return 0;
    }
    let base = forge::mem::text_addr();
    let s_quest = unsafe { *((base + 0x188ad90) as *const u32) };
    let qgroup = if s_quest != 0 {
        unsafe { *((s_quest + 180) as *const u32) }
    } else {
        0
    };
    if qgroup != 0 {
        let full_count = unsafe { *((qgroup + 100) as *const u32) };
        let get_entry: unsafe extern "C" fn(u32, u32) -> u32 =
            unsafe { core::mem::transmute(base + 0x39bd1c) };
        let mut retail_count = full_count;
        while retail_count > 1 {
            let entry = unsafe { get_entry(qgroup, retail_count - 1) };
            if entry != 0 && is_valid_custom_quest_id(unsafe { *((entry + 4) as *const u32) }) {
                retail_count -= 1;
            } else {
                break;
            }
        }
        if retail_count != full_count {
            unsafe { *((qgroup + 100) as *mut u32) = retail_count };
            let ret = original!(mgr);
            unsafe { *((qgroup + 100) as *mut u32) = full_count };
            return ret;
        }
    }
    original!(mgr)
}

#[forge::hook(offset = 0x3f1950)]
unsafe fn grant_quest_awards() -> u32 {
    let base = forge::mem::text_addr();
    let s_quest = unsafe { *((base + 0x188ad90) as *const u32) };
    if s_quest != 0 && is_valid_custom_quest_id(unsafe { *((s_quest + 224) as *const u32) }) {
        return 0;
    }
    original!()
}

#[forge::hook(offset = 0x54c130)]
unsafe fn quest_list_update(list: u32, panel: u32, is_arena: u32) -> u32 {
    if panel != 0
        && unsafe { *((panel + 1) as *const u8) } == 4
        && unsafe { *((panel + 7) as *const u8) } == 17
    {
        let qid = unsafe { *((panel + 44) as *const u32) };
        if is_valid_custom_quest_id(qid) {
            let sel_row = unsafe { *((panel + 4473) as *const u8) } as u32;
            let deviant = unsafe { *((panel + 6 * sel_row + 4478) as *const u8) };
            SP_SINGLE_SLOT.store(qid, Ordering::Release);
            ACTIVE_SP_CHECK_DEVIANT.store(deviant, Ordering::Release);
            let prev = ACTIVE_SP_CHECK_QID.swap(qid, Ordering::AcqRel);
            let ret = original!(list, panel, is_arena);
            ACTIVE_SP_CHECK_QID.store(prev, Ordering::Release);
            return ret;
        }
    }
    original!(list, panel, is_arena)
}

#[forge::hook(offset = 0x784e94)]
unsafe fn commit_accepted_quest(panel: u32, quest_id: u32, mode: u32) -> u32 {
    if mode == 1 && panel != 0 && unsafe { *((panel + 7) as *const u8) } == 17 {
        let selected = unsafe { *((panel + 44) as *const u32) };
        if is_valid_custom_quest_id(selected) {
            let prev = ACTIVE_SP_ACCEPT_QID.swap(selected, Ordering::AcqRel);
            let ret = original!(panel, quest_id, mode);
            ACTIVE_SP_ACCEPT_QID.store(prev, Ordering::Release);
            return ret;
        }
    }
    original!(panel, quest_id, mode)
}

#[forge::hook(offset = 0x54cf10)]
unsafe fn get_sp_ticket_cost(deviant_idx: u32, level_minus_1: u32) -> u32 {
    let base = forge::mem::text_addr();
    let mgr = unsafe { quest_selector(base) };
    let qid = ACTIVE_SP_ACCEPT_QID.load(Ordering::Acquire);
    if qid != 0 && mgr != 0 {
        return unsafe { sp_ticket_cost(base, mgr, qid) };
    }
    if (deviant_idx as usize) < SP_GROUP_COUNT && mgr != 0 {
        let level_base = if deviant_idx >= 12 { 10 } else { 0 };
        if level_minus_1 >= level_base {
            let pos = (level_minus_1 - level_base) as usize;
            if pos >= NATIVE_SP_CAP {
                if let Some(target) = MANAGERS.with(|map| {
                    map.get(&mgr)
                        .and_then(|ext| ext.special[deviant_idx as usize].as_ref())
                        .and_then(|v| v.get(pos).copied())
                }) {
                    return unsafe { sp_ticket_cost(base, mgr, target) };
                }
            }
        }
    }
    original!(deviant_idx, level_minus_1)
}

pub(super) fn ensure_hooks() {
    if !HOOKS_INSTALLED.swap(true, Ordering::AcqRel) {
        let base = forge::mem::text_addr();
        forge::install_hook!(base, qd_loader_run);
        forge::install_hook!(base, qd_loader_step);
        forge::install_hook!(base, release_quest_list_sync);
        forge::install_hook!(base, release_quest_list_async);
        forge::install_hook!(base, rebuild_counter_buckets);
        forge::install_hook!(base, rebuild_dlc_event_buckets);
        forge::install_hook!(base, rebuild_dlc_challenge_buckets);
        forge::install_hook!(base, insert_counter_quest);
        forge::install_hook!(base, get_bucket_ptr);
        forge::install_hook!(base, get_bucket_count);
        forge::install_hook!(base, get_special_permit_ptr);
        forge::install_hook!(base, build_star_menu);
        forge::install_hook!(base, enter_category_or_urgent);
        forge::install_hook!(base, fill_quest_list_page);
        forge::install_hook!(base, build_counter_categories);
        forge::install_hook!(base, build_special_permit_menu);
        forge::install_hook!(base, open_special_permit_list);
        forge::install_hook!(base, fill_special_permit_page);
        forge::install_hook!(base, draw_special_permit_list);
        forge::install_hook!(base, has_enough_sp_tickets);
        forge::install_hook!(base, quest_seq_mod100);
        forge::install_hook!(base, prepare_quest_awards);
        forge::install_hook!(base, grant_quest_awards);
        forge::install_hook!(base, quest_list_update);
        forge::install_hook!(base, commit_accepted_quest);
        forge::install_hook!(base, get_sp_ticket_cost);
    }
}
