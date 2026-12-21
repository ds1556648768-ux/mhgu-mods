//! GU 1.4 quest-counter query, `rQuestGroup` extension, and convention-directory
//! JSON manifest registration (`app:/nativeNX/table/quest/**/*.json`).
//!
//! Retail quest IDs (`< 10_000_000`) are strictly protected: neither JSON manifests
//! nor the `mhgu::Quest` C ABI may register group entries or override unlock state
//! for IDs below `FIRST_CUSTOM_QUEST_ID`.
//!
//! Custom quests (`>= 10_000_000`) registered via JSON manifests declare their
//! `category`, `star`, and `prowler` metadata explicitly; classification and local
//! RomFS loading hooks route them using that metadata instead of decimal ID digits.

#[cfg(all(target_arch = "arm", target_endian = "little"))]
mod board;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
mod capacity;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
mod flags;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
mod intro;
pub mod manifest;

#[cfg(all(target_arch = "arm", target_endian = "little"))]
mod runtime {
    use super::manifest::{ParsedQuest, QuestCategory, QuestUnlock, parse_manifest_bytes};
    use crate::save::fs;
    use alloc::{
        collections::{BTreeMap, BTreeSet},
        ffi::CString,
        format,
        string::String,
        vec::Vec,
    };
    use core::{
        ffi::{CStr, c_char},
        sync::atomic::{AtomicBool, AtomicU32, Ordering},
    };
    use mhgu_sdk::{
        monster::{MonsterKind, species::SpeciesManager},
        quest::{self, QuestGroup, UnlockCallback, UnlockDecision, is_valid_custom_quest_id},
        stage::StageManager,
        sync::Shared,
    };

    const QUEST_DIR_REL: &str = "nativeNX/table/quest";
    const MAX_SCAN_DEPTH: usize = 3;
    const MAX_MANIFEST_BYTES: usize = 4 * 1024 * 1024;

    const QUEST_GROUP_ENTRY_SIZE: usize = 12;
    const C_QUEST_GROUP_VTABLE_OFFSET: u32 = 0x17530d0;

    static UNLOCK_CALLBACKS: Shared<Vec<UnlockCallback>> = Shared::new(Vec::new());
    static GROUPS: Shared<Vec<QuestGroup>> = Shared::new(Vec::new());
    static MANIFEST_QUESTS: Shared<BTreeMap<u32, ParsedQuest>> = Shared::new(BTreeMap::new());
    static SCANNED_FILES: Shared<BTreeSet<String>> = Shared::new(BTreeSet::new());
    static HOOK_INSTALLED: AtomicBool = AtomicBool::new(false);
    static GROUP_HOOK_INSTALLED: AtomicBool = AtomicBool::new(false);
    static CLASS_HOOKS_INSTALLED: AtomicBool = AtomicBool::new(false);
    static BYPASS_HOOK: AtomicBool = AtomicBool::new(false);
    static ACTIVE_SCRIPT: AtomicU32 = AtomicU32::new(0);

    fn manifest_class_id(quest_id: u32) -> Option<u32> {
        if !is_valid_custom_quest_id(quest_id) {
            return None;
        }
        MANIFEST_QUESTS.with(|map| map.get(&quest_id).map(ParsedQuest::synthetic_class_id))
    }

    pub(super) fn manifest_category_star(quest_id: u32) -> Option<(QuestCategory, u8)> {
        if !is_valid_custom_quest_id(quest_id) {
            return None;
        }
        MANIFEST_QUESTS.with(|map| map.get(&quest_id).map(|e| (e.category, e.star)))
    }

    pub(crate) fn manifest_icons(quest_id: u32) -> Option<[Option<u32>; 5]> {
        if !is_valid_custom_quest_id(quest_id) {
            return None;
        }
        let icons = MANIFEST_QUESTS.with(|map| map.get(&quest_id).map(|e| e.icons))?;
        icons.iter().any(Option::is_some).then_some(icons)
    }

    fn is_manifest_quest(quest_id: u32) -> bool {
        is_valid_custom_quest_id(quest_id)
            && MANIFEST_QUESTS.with(|map| map.contains_key(&quest_id))
    }

    pub(crate) fn player_start_area(quest_id: u32, map_id: u8, area_count: u8) -> Option<u8> {
        MANIFEST_QUESTS.with(|map| {
            let quest = map.get(&quest_id)?;
            if quest.required_map.is_some_and(|id| id.get() != map_id) {
                return None;
            }
            quest.player_start_area.filter(|&area| area < area_count)
        })
    }

    fn manifest_map_ready(quest_id: u32) -> Option<bool> {
        if !is_valid_custom_quest_id(quest_id) {
            return None;
        }
        let required_map = MANIFEST_QUESTS.with(|map| map.get(&quest_id).map(|q| q.required_map))?;
        Some(required_map.is_none_or(|id| {
            StageManager::current().is_some_and(|stage| stage.is_registered(id))
        }))
    }

    fn ensure_unlock_hook() {
        if !HOOK_INSTALLED.swap(true, Ordering::AcqRel) {
            forge::install_hook!(forge::mem::text_addr(), quest_open);
        }
    }

    fn ensure_group_hook() {
        if !GROUP_HOOK_INSTALLED.swap(true, Ordering::AcqRel) {
            forge::install_hook!(forge::mem::text_addr(), r_quest_group_load);
        }
    }

    fn ensure_class_hooks() {
        if !CLASS_HOOKS_INSTALLED.swap(true, Ordering::AcqRel) {
            let base = forge::mem::text_addr();
            forge::install_hook!(base, parse_quest_flags);
            forge::install_hook!(base, quest_type_from_desc);
            forge::install_hook!(base, is_prowler);
            forge::install_hook!(base, is_arena);
            forge::install_hook!(base, is_training);
            forge::install_hook!(base, is_deviant);
            forge::install_hook!(base, lobby_quest_filter);
            forge::install_hook!(base, is_dlc);
            forge::install_hook!(base, is_village_low);
            forge::install_hook!(base, is_village_high);
            forge::install_hook!(base, is_hub_low);
            forge::install_hook!(base, is_hub_high);
            forge::install_hook!(base, is_hub_g);
            forge::install_hook!(base, is_dlc_arena);
            forge::install_hook!(base, is_dlc_2);
            forge::install_hook!(base, is_dlc_non_arena);
            forge::install_hook!(base, load_quest_arc);
            forge::install_hook!(base, find_dlc_cache_1);
            forge::install_hook!(base, find_dlc_cache_2);
            forge::install_hook!(base, load_local_quest_data);
            forge::install_hook!(base, validate_quest_accept);
            forge::install_hook!(base, board_quest_filter);
            forge::install_hook!(base, quest_rank_band);
            forge::install_hook!(base, is_hub_any);
            forge::install_hook!(base, is_village_any);
            forge::install_hook!(base, is_local_arena);
            forge::install_hook!(base, is_training_2);
            forge::install_hook!(base, is_training_weapon);
            forge::install_hook!(base, is_prowler_2);
            forge::install_hook!(base, quest_ext_gmd_ref);
            forge::install_hook!(base, post_quest);
            forge::install_hook!(base, join_posted_quest);
            forge::install_hook!(base, load_dlc_arena_hunter_preset);
            forge::install_hook!(base, load_dlc_arena_prowler_preset);
            forge::install_hook!(base, apply_arena_training_preset);
            forge::install_hook!(base, load_hunter_arena_training_preset);
            forge::install_hook!(base, load_prowler_arena_training_preset);
            forge::install_hook!(base, sync_board_slots);
        }
    }

    // --- Manifest-driven classification & local RomFS loading hooks ---

    #[forge::hook(offset = 0x3ae634)]
    unsafe fn parse_quest_flags(a1: u32, a2: u32, quest_id: u32) -> u32 {
        let effective = manifest_class_id(quest_id).unwrap_or(quest_id);
        original!(a1, a2, effective)
    }

    #[forge::hook(offset = 0x3b598c)]
    unsafe fn quest_type_from_desc(desc: u32) -> u32 {
        if desc != 0 {
            let slot = (desc + 8) as *mut u32;
            let raw = unsafe { *slot };
            if let Some(synth) = manifest_class_id(raw) {
                unsafe { *slot = synth };
                let ret = original!(desc);
                unsafe { *slot = raw };
                return ret;
            }
        }
        original!(desc)
    }

    #[forge::hook(offset = 0x3b5ac0)]
    unsafe fn is_prowler(a1: u32, quest_id: u32) -> u32 {
        original!(a1, manifest_class_id(quest_id).unwrap_or(quest_id))
    }

    #[forge::hook(offset = 0x3b5af0)]
    unsafe fn is_arena(a1: u32, quest_id: u32) -> u32 {
        original!(a1, manifest_class_id(quest_id).unwrap_or(quest_id))
    }

    #[forge::hook(offset = 0x3b5b28)]
    unsafe fn is_training(a1: u32, quest_id: u32) -> u32 {
        original!(a1, manifest_class_id(quest_id).unwrap_or(quest_id))
    }

    #[forge::hook(offset = 0x3b5bb4)]
    unsafe fn is_deviant(a1: u32, quest_id: u32) -> u32 {
        original!(a1, manifest_class_id(quest_id).unwrap_or(quest_id))
    }

    #[forge::hook(offset = 0x3b8090)]
    unsafe fn lobby_quest_filter(a1: u32, quest_id: u32, lobby: u32) -> u32 {
        original!(a1, manifest_class_id(quest_id).unwrap_or(quest_id), lobby)
    }

    #[forge::hook(offset = 0x3b9870)]
    unsafe fn is_dlc(a1: u32, quest_id: u32) -> u32 {
        original!(a1, manifest_class_id(quest_id).unwrap_or(quest_id))
    }

    #[forge::hook(offset = 0x3b98e8)]
    unsafe fn is_village_low(a1: u32, quest_id: u32) -> u32 {
        original!(a1, manifest_class_id(quest_id).unwrap_or(quest_id))
    }

    #[forge::hook(offset = 0x3b9a18)]
    unsafe fn is_village_high(a1: u32, quest_id: u32) -> u32 {
        original!(a1, manifest_class_id(quest_id).unwrap_or(quest_id))
    }

    #[forge::hook(offset = 0x3b9b60)]
    unsafe fn is_hub_low(a1: u32, quest_id: u32) -> u32 {
        original!(a1, manifest_class_id(quest_id).unwrap_or(quest_id))
    }

    #[forge::hook(offset = 0x3b9ccc)]
    unsafe fn is_hub_high(a1: u32, quest_id: u32) -> u32 {
        original!(a1, manifest_class_id(quest_id).unwrap_or(quest_id))
    }

    #[forge::hook(offset = 0x3b9e50)]
    unsafe fn is_hub_g(a1: u32, quest_id: u32) -> u32 {
        original!(a1, manifest_class_id(quest_id).unwrap_or(quest_id))
    }

    #[forge::hook(offset = 0x3b9ff8)]
    unsafe fn is_dlc_arena(a1: u32, quest_id: u32) -> u32 {
        original!(a1, manifest_class_id(quest_id).unwrap_or(quest_id))
    }

    #[forge::hook(offset = 0x3ba078)]
    unsafe fn is_dlc_2(a1: u32, quest_id: u32) -> u32 {
        original!(a1, manifest_class_id(quest_id).unwrap_or(quest_id))
    }

    #[forge::hook(offset = 0x3ba100)]
    unsafe fn is_dlc_non_arena(a1: u32, quest_id: u32) -> u32 {
        original!(a1, manifest_class_id(quest_id).unwrap_or(quest_id))
    }

    // Load local RomFS `loc/arc/quest/q%07d.arc` directly for manifest-registered
    // custom quests even when their millions digit is `1` (e.g. `11xxxxxx`).
    unsafe fn load_quest_arc_local(quest_id: u32) -> u32 {
        let base = forge::mem::text_addr();
        let res_mgr = unsafe { *((base + 0x18571e8) as *const u32) };
        let load_arc: unsafe extern "C" fn(u32, u32, u32, u32) -> u32 =
            unsafe { core::mem::transmute(base + 0x152c68) };
        unsafe { load_arc(res_mgr, 2, 1, quest_id) }
    }

    #[forge::hook(offset = 0x3ba3c8)]
    unsafe fn load_quest_arc(a1: u32, quest_id: u32) -> u32 {
        if is_manifest_quest(quest_id) {
            return unsafe { load_quest_arc_local(quest_id) };
        }
        original!(a1, quest_id)
    }

    #[forge::hook(offset = 0x3ba5e4)]
    unsafe fn find_dlc_cache_1(a1: u32, quest_id: u32) -> u32 {
        if is_manifest_quest(quest_id) {
            return 0;
        }
        original!(a1, quest_id)
    }

    #[forge::hook(offset = 0x3ba70c)]
    unsafe fn find_dlc_cache_2(a1: u32, quest_id: u32) -> u32 {
        if is_manifest_quest(quest_id) {
            return 0;
        }
        original!(a1, quest_id)
    }

    // `sub_3BA88C` returns 0 for DLC quests and loads `rQuestData` from the local
    // RomFS quest `.arc` for non-DLC quests. Route manifest-registered custom
    // quests through the local RomFS path even when their millions digit is `1`.
    #[forge::hook(offset = 0x3ba88c)]
    unsafe fn load_local_quest_data(a1: u32, quest_id: u32) -> u32 {
        if is_manifest_quest(quest_id) {
            let arc = unsafe { load_quest_arc_local(quest_id) };
            if arc == 0 {
                return 0;
            }
            let count = unsafe { *((arc + 104) as *const u32) };
            if count == 0 {
                return 0;
            }
            let list = unsafe { *((arc + 100) as *const u32) };
            let entry = unsafe { *((list + 4 * count - 4) as *const u32) };
            if entry == 0 {
                return 0;
            }
            let base = forge::mem::text_addr();
            let get_data: unsafe extern "C" fn(u32, u32) -> u32 =
                unsafe { core::mem::transmute(base + 0x39b848) };
            return unsafe { get_data(entry, 0) };
        }
        original!(a1, quest_id)
    }

    // `sub_3C47A0` validates a quest before accepting/posting: retail returns 1 for
    // non-DLC quests and validates DLC link/cache state. Manifest quests with
    // a map dependency must also resolve the same map when accepting a room post.
    #[forge::hook(offset = 0x3c47a0)]
    unsafe fn validate_quest_accept(a1: u32, quest_id: u32) -> u32 {
        if let Some(ready) = manifest_map_ready(quest_id) {
            return u32::from(ready);
        }
        original!(a1, quest_id)
    }

    #[forge::hook(offset = 0x3bbbbc)]
    unsafe fn board_quest_filter(a1: u32, desc: u32, a3: u32, a4: u32, a5: u32) -> u32 {
        if desc != 0 {
            let slot = (desc + 8) as *mut u32;
            let raw = unsafe { *slot };
            if let Some(synth) = manifest_class_id(raw) {
                unsafe { *slot = synth };
                let ret = original!(a1, desc, a3, a4, a5);
                unsafe { *slot = raw };
                return ret;
            }
        }
        original!(a1, desc, a3, a4, a5)
    }

    #[forge::hook(offset = 0x3bc5f0)]
    unsafe fn quest_rank_band(a1: u32, quest_id: u32, a3: u32) -> u32 {
        original!(a1, manifest_class_id(quest_id).unwrap_or(quest_id), a3)
    }

    #[forge::hook(offset = 0x3bce2c)]
    unsafe fn is_hub_any(a1: u32, quest_id: u32) -> u32 {
        original!(a1, manifest_class_id(quest_id).unwrap_or(quest_id))
    }

    #[forge::hook(offset = 0x3bcf68)]
    unsafe fn is_village_any(a1: u32, quest_id: u32) -> u32 {
        original!(a1, manifest_class_id(quest_id).unwrap_or(quest_id))
    }

    #[forge::hook(offset = 0x3bd064)]
    unsafe fn is_local_arena(a1: u32, quest_id: u32) -> u32 {
        original!(a1, manifest_class_id(quest_id).unwrap_or(quest_id))
    }

    #[forge::hook(offset = 0x3bd0cc)]
    unsafe fn is_training_2(a1: u32, quest_id: u32) -> u32 {
        original!(a1, manifest_class_id(quest_id).unwrap_or(quest_id))
    }

    #[forge::hook(offset = 0x3bd150)]
    unsafe fn is_training_weapon(a1: u32, quest_id: u32) -> u32 {
        original!(a1, manifest_class_id(quest_id).unwrap_or(quest_id))
    }

    #[forge::hook(offset = 0x3bd4b8)]
    unsafe fn is_prowler_2(a1: u32, quest_id: u32) -> u32 {
        original!(a1, manifest_class_id(quest_id).unwrap_or(quest_id))
    }

    // `sub_2321E8` resolves `questData.ext` embedded resource refs (`rGUIMessage`
    // `dword_2126304`) by taking `byte_1884608 + 8` as the language directory,
    // which assumes a 7-digit ID (`0010334_chS` -> `chS`). For 8+-digit custom
    // quest IDs (`11000001_chS`), `+8` points at `_chS`, so the initial lookup
    // returns 0. Retry once with the real suffix after `_`.
    #[forge::hook(offset = 0x2321e8)]
    unsafe fn quest_ext_gmd_ref(stream: u32) -> u32 {
        let ret = original!(stream);
        if ret != 0 {
            return ret;
        }
        let base = forge::mem::text_addr();
        let slot_ptr = (base + 0x1884608) as *const u8;
        let path_ptr = (base + 0x18846d0) as *const u8;
        let path_buf = unsafe { core::slice::from_raw_parts(path_ptr, 64) };
        let path_len = path_buf.iter().position(|&b| b == 0).unwrap_or(64);
        let Ok(built_path) = core::str::from_utf8(&path_buf[..path_len]) else {
            return 0;
        };
        if !built_path.contains("\\quest\\questData\\questData_") {
            return 0;
        }
        let slot_buf = unsafe { core::slice::from_raw_parts(slot_ptr, 16) };
        let slot_len = slot_buf.iter().position(|&b| b == 0).unwrap_or(16);
        let Ok(slot_str) = core::str::from_utf8(&slot_buf[..slot_len]) else {
            return 0;
        };
        let Some((id_part, lang)) = slot_str.split_once('_') else {
            return 0;
        };
        if id_part.len() <= 7 || lang.is_empty() {
            return 0;
        }
        let Ok(quest_id) = id_part.parse::<u32>() else {
            return 0;
        };
        if !is_manifest_quest(quest_id) {
            return 0;
        }
        let Ok(fixed) = CString::new(format!("{lang}\\quest\\questData\\questData_{slot_str}")) else {
            return 0;
        };
        let res_mgr = unsafe { *((base + 0x2126a64) as *const u32) };
        let gmd_hash = unsafe { *((base + 0x2126304) as *const u32) };
        if res_mgr == 0 || gmd_hash == 0 {
            return 0;
        }
        let find_dti: unsafe extern "C" fn(u32) -> u32 =
            unsafe { core::mem::transmute(base + 0x7aef68) };
        let dti = unsafe { find_dti(gmd_hash) };
        let vtbl = unsafe { *(res_mgr as *const u32) };
        let load_fn: unsafe extern "C" fn(u32, u32, *const c_char, u32) -> u32 =
            unsafe { core::mem::transmute(*((vtbl + 48) as *const u32)) };
        unsafe { load_fn(res_mgr, dti, fixed.as_ptr(), 1) }
    }

    // `sub_3BE7E4` posts a quest to the hub board. When `quest_id / 1_000_000 % 10 == 1`
    // (e.g. `11xxxxxx`), retail enters the DLC upload path and fails with "quest data
    // invalid/outdated". Route manifest-registered custom quests through the native
    // local-RomFS 8-byte post path (`sub_1E2308` + `sub_3BF250`).
    #[forge::hook(offset = 0x3be7e4)]
    unsafe fn post_quest(a1: u32, a2: u32, a3: u32, a4: u32) -> u32 {
        if a2 != 0 {
            let quest_id = unsafe { *(a2 as *const u32) };
            if let Some(ready) = manifest_map_ready(quest_id) {
                if !ready {
                    return 0;
                }
                unsafe {
                    *((a1 + 44824) as *mut u8) = 0;
                    *((a1 + 56488) as *mut u8) = 0;
                }
                let base = forge::mem::text_addr();
                let net_mgr = unsafe { *((base + 0x18843f0) as *const u32) };
                if net_mgr == 0 || unsafe { *((net_mgr + 520) as *const u32) } == 0 {
                    return 1;
                }
                let room = unsafe { *((a1 + 3460) as *const u32) };
                if room == 0 || unsafe { *((a1 + 44825) as *const u8) } != 1 {
                    return 0;
                }
                unsafe {
                    *((a1 + 487) as *mut u8) = 1;
                    *((a1 + 3456) as *mut u32) = 0;
                    *((a1 + 44794) as *mut u8) = 0xff;
                    *((a1 + 44795) as *mut u8) = 0xff;
                    *((a1 + 44799) as *mut u8) = 0xff;
                }
                let mut v82 = [0u32; 2];
                let mut v81 = 0u32;
                let mut payload = [0u32; 2];
                payload[0] = quest_id;
                payload[1] = a4 & 0xff;
                let seat = unsafe { *((a2 + 4) as *const i8) } as i32;
                let post_fn: unsafe extern "C" fn(
                    u32,
                    i32,
                    *mut u32,
                    *mut u32,
                    *const u32,
                    u32,
                    u32,
                    u32,
                    u32,
                ) -> u32 = unsafe { core::mem::transmute(base + 0x1e2308) };
                let rc = unsafe {
                    post_fn(
                        room,
                        seat,
                        v82.as_mut_ptr(),
                        &mut v81,
                        payload.as_ptr(),
                        8,
                        0,
                        0,
                        a3 & 0xff,
                    )
                };
                if rc != 0 {
                    return 0;
                }
                let finalize: unsafe extern "C" fn(u32) -> u32 =
                    unsafe { core::mem::transmute(base + 0x3bf250) };
                unsafe { finalize(a1) };
                return 1;
            }
        }
        original!(a1, a2, a3, a4)
    }

    // `sub_3BF558` joins another player's posted quest in a multiplayer hub. When
    // `quest_id / 1_000_000 % 10 == 1`, retail tries to copy DLC metadata from
    // `dword_184E318`. Route manifest-registered custom quests through the non-DLC path.
    #[forge::hook(offset = 0x3bf558)]
    unsafe fn join_posted_quest(a1: u32, slot: u32, a3: u32) -> u32 {
        if a1 != 0 {
            let room = unsafe { *((a1 + 3460) as *const u32) };
            if room != 0 && unsafe { *((a1 + 44825) as *const u8) } == 1 {
                let base = forge::mem::text_addr();
                let get_slots: unsafe extern "C" fn(u32) -> u32 =
                    unsafe { core::mem::transmute(base + 0x1e22fc) };
                let slots = unsafe { get_slots(room) };
                let slot_base = slots + 10328 * slot;
                let entry_id = unsafe { *(slot_base as *const u32) };
                if entry_id != 0 {
                    let qid = unsafe { *((slot_base + 20) as *const u32) };
                    if let Some(ready) = manifest_map_ready(qid) {
                        if !ready {
                            return 0;
                        }
                        unsafe {
                            *((a1 + 44824) as *mut u8) = 0;
                            *((a1 + 3456) as *mut u32) = 0;
                            *((a1 + 56488) as *mut u8) = 0;
                            *((a1 + 44794) as *mut u8) = 0xff;
                            *((a1 + 44795) as *mut u8) = 0xff;
                            *((a1 + 44799) as *mut u8) = 0xff;
                            *((a1 + 44786) as *mut u8) = 0xff;
                        }
                        let mut out_pair = [0u32; 2];
                        let join_fn: unsafe extern "C" fn(u32, u32, *mut u32, u32) -> u32 =
                            unsafe { core::mem::transmute(base + 0x1e3a4c) };
                        if unsafe { join_fn(room, entry_id, out_pair.as_mut_ptr(), a3 & 0xff) } == 0
                        {
                            unsafe { *((a1 + 44786) as *mut u8) = 0 };
                            return 1;
                        }
                        return 0;
                    }
                }
            }
        }
        original!(a1, slot, a3)
    }

    // `sub_3C07A4` / `sub_3C09EC` load DLC arena equipment presets when
    // `quest_id / 1_000_000 % 10 == 1 && quest_id / 10_000 % 10 == 2`.
    // Manifest quests are local RomFS quests, never downloaded DLC arena quests.
    #[forge::hook(offset = 0x3c07a4)]
    unsafe fn load_dlc_arena_hunter_preset(a1: u32, a2: u32, quest_id: u32) -> u32 {
        if is_manifest_quest(quest_id) {
            return 0;
        }
        original!(a1, a2, quest_id)
    }

    #[forge::hook(offset = 0x3c09ec)]
    unsafe fn load_dlc_arena_prowler_preset(a1: u32, a2: u32, quest_id: u32) -> u32 {
        if is_manifest_quest(quest_id) {
            return 0;
        }
        original!(a1, a2, quest_id)
    }

    // `sub_3C131C` wipes hunter/prowler equipment and loads arena/training presets
    // when `quest_id / 10_000 % 10` is `2` or `3`. Skip entirely for non-arena,
    // non-training manifest quests (e.g. `1120001` or `1130101` in Hub/Village).
    #[forge::hook(offset = 0x3c131c)]
    unsafe fn apply_arena_training_preset(a1: u32) -> u32 {
        if a1 != 0 {
            let qid = unsafe { *((a1 + 3432) as *const u32) };
            if let Some((category, _)) = manifest_category_star(qid) {
                if !matches!(category, QuestCategory::Arena | QuestCategory::Training) {
                    return 0;
                }
            }
        }
        original!(a1)
    }

    #[forge::hook(offset = 0x3c1568)]
    unsafe fn load_hunter_arena_training_preset(
        a1: u32,
        quest_id: u32,
        a3: u32,
        a4: u32,
        a5: u32,
        a6: u32,
        a7: u32,
    ) -> u32 {
        if let Some((category, _)) = manifest_category_star(quest_id) {
            if !matches!(category, QuestCategory::Arena | QuestCategory::Training) {
                return 0;
            }
        }
        original!(a1, quest_id, a3, a4, a5, a6, a7)
    }

    #[forge::hook(offset = 0x3c2038)]
    unsafe fn load_prowler_arena_training_preset(
        a1: u32,
        quest_id: u32,
        a3: u32,
        a4: u32,
        a5: u32,
        a6: u32,
        a7: u32,
    ) -> u32 {
        if let Some((category, _)) = manifest_category_star(quest_id) {
            if !matches!(category, QuestCategory::Arena | QuestCategory::Training) {
                return 0;
            }
        }
        original!(a1, quest_id, a3, a4, a5, a6, a7)
    }

    // `sub_3C3800` validates the 4 posted board slots and sets bit `1 << slot` in
    // `*(a1 + 486)` for any slot whose quest ID has millions digit `1` and fails DLC
    // signature validation. Clear that error bit for manifest-registered custom quests.
    #[forge::hook(offset = 0x3c3800)]
    unsafe fn sync_board_slots(a1: u32) -> u32 {
        let ret = original!(a1);
        if a1 != 0 {
            let err_mask = (a1 + 486) as *mut u8;
            for slot in 0u32..4 {
                let base_off = a1 + 10328 * slot;
                let active = unsafe { *((base_off + 868 * 4) as *const u32) };
                if active != 0 {
                    let qid = unsafe { *((base_off + 873 * 4) as *const u32) };
                    if is_manifest_quest(qid) {
                        unsafe { *err_mask &= !(1u8 << slot) };
                    }
                }
            }
        }
        ret
    }

    // --- Unlock & rQuestGroup hooks ---

    fn evaluate_manifest_unlock(entry: &ParsedQuest) -> UnlockDecision {
        if !entry.required_species.is_empty() {
            let species_ready = SpeciesManager::current().is_some_and(|s| {
                entry
                    .required_species
                    .iter()
                    .all(|&id| s.is_registered(MonsterKind::new(id)))
            });
            if !species_ready {
                return UnlockDecision::Locked;
            }
        }
        match entry.unlock {
            QuestUnlock::Always => UnlockDecision::Unlocked,
            QuestUnlock::Locked => UnlockDecision::Locked,
            QuestUnlock::Mirror { quest_id } => {
                if unsafe { is_unlocked(quest_id) } == 1 {
                    UnlockDecision::Unlocked
                } else {
                    UnlockDecision::Locked
                }
            }
        }
    }

    // The GU counter asks its unlock script about the quest ID.
    // Retail quest IDs (< 10_000_000) are protected and always pass through natively.
    #[forge::hook(offset = 0x3d7e90)]
    unsafe fn quest_open(script: u32, answer: u32, number: u32) -> u32 {
        if BYPASS_HOOK.load(Ordering::Acquire) || !is_valid_custom_quest_id(number) {
            return original!(script, answer, number);
        }
        if manifest_map_ready(number) == Some(false) {
            unsafe {
                *(answer as *mut u8) = 0;
            }
            return 0;
        }
        let previous = ACTIVE_SCRIPT.swap(script, Ordering::AcqRel);
        let mut decision = UNLOCK_CALLBACKS.with(|callbacks| {
            callbacks
                .iter()
                .map(|cb| cb(number))
                .find(|d| !matches!(d, UnlockDecision::Native))
                .unwrap_or(UnlockDecision::Native)
        });
        if matches!(decision, UnlockDecision::Native) {
            let manifest_entry = MANIFEST_QUESTS.with(|map| map.get(&number).cloned());
            if let Some(entry) = manifest_entry {
                decision = evaluate_manifest_unlock(&entry);
            }
        }
        ACTIVE_SCRIPT.store(previous, Ordering::Release);
        match decision {
            UnlockDecision::Native => original!(script, answer, number),
            UnlockDecision::Unlocked => {
                unsafe {
                    *(answer as *mut u8) = 1;
                }
                0
            }
            UnlockDecision::Locked => {
                unsafe {
                    *(answer as *mut u8) = 0;
                }
                0
            }
        }
    }

    unsafe extern "C" fn register_unlock(callback: UnlockCallback) -> i32 {
        if !mhgu_sdk::service::on_game_thread() {
            return 1;
        }
        UNLOCK_CALLBACKS.with(|callbacks| {
            if !callbacks
                .iter()
                .any(|&existing| existing as usize == callback as usize)
            {
                callbacks.push(callback);
            }
        });
        ensure_unlock_hook();
        0
    }

    unsafe extern "C" fn is_unlocked(number: u32) -> i32 {
        if !mhgu_sdk::service::on_game_thread() {
            return -1;
        }
        let base = forge::mem::text_addr();
        let script = match ACTIVE_SCRIPT.load(Ordering::Acquire) {
            0 => unsafe { *((base + 0x188c4c8) as *const u32) },
            active => active,
        };
        if script == 0 {
            return -1;
        }
        let mut answer: u8 = 0;
        let prev = BYPASS_HOOK.swap(true, Ordering::AcqRel);
        let query: unsafe extern "C" fn(u32, u32, u32) -> u32 =
            unsafe { core::mem::transmute(base + 0x3d7e90) };
        unsafe { query(script, &mut answer as *mut u8 as u32, number) };
        BYPASS_HOOK.store(prev, Ordering::Release);
        i32::from(answer != 0)
    }

    // Extend rQuestGroup (`0x39bb30`) in memory with registered custom quest-group
    // entries (`>= 10_000_000`) so plugins do not need to overwrite `common.arc`.
    #[forge::hook(offset = 0x39bb30)]
    unsafe fn r_quest_group_load(this: u32, stream: u32) -> u32 {
        let ok = original!(this, stream);
        if ok == 0 {
            return 0;
        }
        let old_count = unsafe { *((this + 100) as *const u32) } as usize;
        let old_ptr = unsafe { *((this + 108) as *const u32) } as usize;
        if old_ptr == 0 {
            return ok;
        }
        let pending: Vec<QuestGroup> = GROUPS.with(|groups| {
            if groups.is_empty() {
                return Vec::new();
            }
            let existing = unsafe {
                core::slice::from_raw_parts(
                    old_ptr as *const u8,
                    old_count * QUEST_GROUP_ENTRY_SIZE,
                )
            };
            let has_id = |id: u32| -> bool {
                existing.chunks_exact(QUEST_GROUP_ENTRY_SIZE).any(|chunk| {
                    u32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]) == id
                })
            };
            let mut out = Vec::new();
            for &entry in groups.iter() {
                if !is_valid_custom_quest_id(entry.quest_id)
                    || has_id(entry.quest_id)
                    || out.iter().any(|g: &QuestGroup| g.quest_id == entry.quest_id)
                {
                    continue;
                }
                out.push(entry);
            }
            out
        });
        if pending.is_empty() {
            return ok;
        }
        let new_count = old_count + pending.len();
        let byte_len = QUEST_GROUP_ENTRY_SIZE * new_count + 8;
        let base = forge::mem::text_addr();
        let vtable = base as u32 + C_QUEST_GROUP_VTABLE_OFFSET;
        let alloc: unsafe extern "C" fn(u32, u32) -> u32 =
            unsafe { core::mem::transmute(base + 0x37a5ec) };
        let free: unsafe extern "C" fn(u32) -> u32 =
            unsafe { core::mem::transmute(base + 0x37a628) };
        let new_hdr = unsafe { alloc(byte_len as u32, 16) };
        if new_hdr == 0 {
            return ok;
        }
        unsafe {
            *(new_hdr as *mut u32) = QUEST_GROUP_ENTRY_SIZE as u32;
            *((new_hdr + 4) as *mut u32) = new_count as u32;
            let new_ptr = (new_hdr + 8) as *mut u8;
            core::ptr::copy_nonoverlapping(
                old_ptr as *const u8,
                new_ptr,
                old_count * QUEST_GROUP_ENTRY_SIZE,
            );
            for (i, entry) in pending.into_iter().enumerate() {
                let dst = new_ptr.add((old_count + i) * QUEST_GROUP_ENTRY_SIZE);
                let mut bytes = [0u8; QUEST_GROUP_ENTRY_SIZE];
                bytes[0..4].copy_from_slice(&vtable.to_le_bytes());
                bytes[4..8].copy_from_slice(&entry.quest_id.to_le_bytes());
                bytes[8..11].copy_from_slice(&entry.group);
                core::ptr::copy_nonoverlapping(bytes.as_ptr(), dst, QUEST_GROUP_ENTRY_SIZE);
            }
            free((old_ptr - 8) as u32);
            *((this + 108) as *mut u32) = new_ptr as u32;
            *((this + 100) as *mut u32) = new_count as u32;
        }
        ok
    }

    fn insert_group(entry: QuestGroup) -> i32 {
        if !is_valid_custom_quest_id(entry.quest_id) {
            return 2;
        }
        let rc = GROUPS.with(|groups| {
            if let Some(existing) = groups.iter().find(|g| g.quest_id == entry.quest_id) {
                return if existing.group == entry.group { 0 } else { 2 };
            }
            groups.push(entry);
            0
        });
        if rc == 0 {
            ensure_group_hook();
            super::capacity::ensure_hooks();
            super::flags::ensure_hooks();
        }
        rc
    }

    unsafe extern "C" fn register_group(entry: *const QuestGroup) -> i32 {
        if entry.is_null() || !mhgu_sdk::service::on_game_thread() {
            return 1;
        }
        let entry = unsafe { *entry };
        insert_group(entry)
    }

    unsafe extern "C" fn read_romfs(
        relative_path: *const c_char,
        buf: *mut u8,
        capacity: usize,
        out_len: *mut usize,
    ) -> i32 {
        if relative_path.is_null() || out_len.is_null() || !mhgu_sdk::service::on_game_thread() {
            return -1;
        }
        let Ok(rel) = unsafe { CStr::from_ptr(relative_path) }.to_str() else {
            return -1;
        };
        let mount = fs::romfs_mount();
        let Ok(full) = CString::new(format!("{mount}:/{rel}")) else {
            return -1;
        };
        match fs::read(&full, 1024 * 1024) {
            Ok(None) => 1,
            Ok(Some(bytes)) => {
                unsafe { *out_len = bytes.len() };
                if buf.is_null() || bytes.len() > capacity {
                    return 2;
                }
                unsafe { core::ptr::copy_nonoverlapping(bytes.as_ptr(), buf, bytes.len()) };
                0
            }
            Err(_) => -1,
        }
    }

    fn collect_json_files(dir_rel: &str, depth: usize, out: &mut Vec<String>) {
        if depth > MAX_SCAN_DEPTH {
            return;
        }
        let mount = fs::romfs_mount();
        let full = format!("{mount}:/{dir_rel}");
        let Ok(dir_c) = CString::new(full.as_str()) else {
            return;
        };
        let Ok(Some(entries)) = fs::list_dir(&dir_c) else {
            return;
        };
        let mut names: Vec<(String, bool)> = entries
            .into_iter()
            .filter(|e| !e.name.starts_with('.'))
            .map(|e| (e.name, e.is_dir))
            .collect();
        names.sort_by(|a, b| a.0.cmp(&b.0));
        for (name, is_dir) in names {
            let child = format!("{dir_rel}/{name}");
            if is_dir {
                collect_json_files(&child, depth + 1, out);
            } else if name.len() > 5
                && name.as_bytes()[name.len() - 5..].eq_ignore_ascii_case(b".json")
            {
                out.push(child);
            }
        }
    }

    fn commit_parsed(entry: ParsedQuest) {
        let quest_id = entry.quest_id;
        let group = entry.group;
        let has_icons = entry.icons.iter().any(Option::is_some);
        if !is_valid_custom_quest_id(quest_id) {
            forge::log::prelude::warn!(
                "Rejecting protected retail quest_id {} from manifest",
                quest_id
            );
            return;
        }
        let inserted = MANIFEST_QUESTS.with(|map| {
            if map.contains_key(&quest_id) {
                return false;
            }
            map.insert(quest_id, entry);
            true
        });
        if !inserted {
            forge::log::prelude::warn!(
                "Ignoring duplicate custom quest_id {} from manifest",
                quest_id
            );
            return;
        }
        let rc = insert_group(QuestGroup { quest_id, group });
        if rc != 0 {
            forge::log::prelude::warn!(
                "Failed to register group for custom quest {} (rc={rc})",
                quest_id
            );
            return;
        }
        ensure_unlock_hook();
        ensure_class_hooks();
        if has_icons {
            crate::species::icon::ensure_quest_icon_hooks();
        }
    }

    /// Scan `app:/nativeNX/table/quest/**/*.json` once per file and register valid custom quests.
    pub(crate) fn scan_romfs() {
        let mut files = Vec::new();
        collect_json_files(QUEST_DIR_REL, 0, &mut files);
        for rel in files {
            let already = SCANNED_FILES.with(|set| !set.insert(rel.clone()));
            if already {
                continue;
            }
            let mount = fs::romfs_mount();
            let full = format!("{mount}:/{rel}");
            let Ok(file_c) = CString::new(full.as_str()) else {
                continue;
            };
            let Ok(Some(bytes)) = fs::read(&file_c, MAX_MANIFEST_BYTES) else {
                continue;
            };
            match parse_manifest_bytes(&bytes) {
                Ok(entries) => {
                    for entry in entries {
                        commit_parsed(entry);
                    }
                }
                Err(err) => {
                    forge::log::prelude::warn!("Invalid quest manifest {rel}: {err}");
                }
            }
        }
    }

    pub(crate) fn install() {
        static SERVICE: quest::ServiceV5 = quest::ServiceV5 {
            base: quest::Service {
                register_unlock,
                is_unlocked,
                register_group,
                read_romfs,
            },
            register_intro: super::intro::register,
        };
        unsafe {
            SERVICE.publish();
        }
        super::board::install(forge::mem::text_addr());
    }
}

#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub(crate) use runtime::{install, manifest_icons, player_start_area, scan_romfs};
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub(self) use runtime::manifest_category_star;
