//! Species-level capture and part-break reward tables (`MRW1` + RomFS manifests).
//!
//! Supports both the `mhgu::MonsterRewards` (`MRW1`) C ABI and convention-directory
//! JSON manifests under `app:/nativeNX/table/monster_reward/**/*.json`.
//!
//! Both paths compile into identical 4-byte-aligned 468-byte GU `rBui` rows returned
//! from `0x3A3874`. Hooks are installed lazily only once at least one valid row for
//! a registered custom species becomes active, preserving zero-registration GU behavior
//! and protecting all retail GU species from override.

pub(crate) mod manifest;

#[cfg(all(target_arch = "arm", target_endian = "little"))]
mod runtime {
    use super::manifest::{
        CompiledRewardRow, NativeRewardRow, compile_row, parse_manifest_bytes,
    };
    use crate::save::fs;
    use alloc::{
        boxed::Box,
        collections::{BTreeMap, BTreeSet},
        ffi::CString,
        format,
        string::String,
        vec::Vec,
    };
    use core::sync::atomic::{AtomicBool, Ordering};
    use mhgu_sdk::{
        item::{NATIVE_ITEM_COUNT, is_valid_custom_item_id},
        monster::{
            MonsterKind,
            rewards::{MAX_GROUPS, Registration, Service, publish},
        },
        sync::Shared,
    };

    const REWARD_DIR_REL: &str = "nativeNX/table/monster_reward";
    const MAX_SCAN_DEPTH: usize = 3;
    const MAX_MANIFEST_BYTES: usize = 4 * 1024 * 1024;

    struct PendingReward {
        compiled: CompiledRewardRow,
        source: String,
    }

    static ROWS: Shared<BTreeMap<(MonsterKind, u8), Box<NativeRewardRow>>> =
        Shared::new(BTreeMap::new());
    static PENDING: Shared<BTreeMap<(MonsterKind, u8), PendingReward>> =
        Shared::new(BTreeMap::new());
    static SCANNED_FILES: Shared<BTreeSet<String>> = Shared::new(BTreeSet::new());
    static INSTALLED: AtomicBool = AtomicBool::new(false);

    fn item_available(item: u16) -> bool {
        if item >= 1 && item < NATIVE_ITEM_COUNT {
            return true;
        }
        is_valid_custom_item_id(item) && crate::item::registered(item)
    }

    fn ensure_hook() {
        if !INSTALLED.swap(true, Ordering::AcqRel) {
            forge::install_hook!(forge::mem::text_addr(), lookup);
        }
    }

    #[forge::hook(offset = 0x3a3874)]
    unsafe fn lookup(quest: u32, species: u32) -> u32 {
        if quest != 0 {
            let desc = unsafe { *((quest + 164) as *const u32) };
            if desc != 0 && species <= u16::MAX as u32 {
                let rank = unsafe { *((desc + 44) as *const u8) };
                if let Some(row) = ROWS.with(|rows| {
                    rows.get(&(MonsterKind(species as u16), rank))
                        .map(|row| row.as_ptr() as u32)
                }) {
                    return row;
                }
            }
        }
        original!(quest, species)
    }

    /// Promote any pending JSON manifest rows whose custom species (`MGR1`) and
    /// custom item (`ITM1`) dependencies are now registered.
    ///
    /// Callers must NOT hold `SPECIES` or `ITEMS` locks when invoking this function.
    pub(crate) fn try_activate_pending() {
        let candidates: Vec<((MonsterKind, u8), Vec<u16>)> = PENDING.with(|pending| {
            pending
                .iter()
                .map(|(&key, entry)| (key, entry.compiled.custom_items.clone()))
                .collect()
        });
        if candidates.is_empty() {
            return;
        }

        let mut ready_keys = Vec::new();
        for (key, custom_items) in candidates {
            if crate::species::registered(key.0)
                && custom_items.iter().all(|&id| crate::item::registered(id))
            {
                ready_keys.push(key);
            }
        }
        if ready_keys.is_empty() {
            return;
        }

        let mut activated_any = false;
        for key in ready_keys {
            let Some(pending) = PENDING.with(|map| map.remove(&key)) else {
                continue;
            };
            let inserted = ROWS.with(|rows| {
                if rows.contains_key(&key) {
                    return false;
                }
                rows.insert(key, pending.compiled.row);
                true
            });
            if inserted {
                activated_any = true;
            } else {
                forge::log::prelude::warn!(
                    "Ignoring duplicate monster reward ({:#06x}, rank {}) from {}: already active",
                    key.0.0,
                    key.1,
                    pending.source
                );
            }
        }
        if activated_any {
            ensure_hook();
        }
    }

    unsafe extern "C" fn register(raw: *const Registration) -> i32 {
        if !mhgu_sdk::service::on_game_thread() || raw.is_null() {
            return 2;
        }
        let reg = unsafe { &*raw };
        if !crate::species::registered(reg.species)
            || reg.count == 0
            || usize::from(reg.count) > MAX_GROUPS
            || reg.groups.is_null()
        {
            return 2;
        }

        let raw_groups = unsafe { core::slice::from_raw_parts(reg.groups, reg.count as usize) };
        let mut slices = Vec::with_capacity(raw_groups.len());
        for group in raw_groups {
            if group.count == 0 || group.entries.is_null() {
                return 2;
            }
            let entries = unsafe { core::slice::from_raw_parts(group.entries, group.count as usize) };
            for entry in entries {
                if !item_available(entry.item) {
                    return 2;
                }
            }
            slices.push((group.condition, entries));
        }

        let Ok(compiled) = compile_row(reg.species, reg.rank, &slices) else {
            return 2;
        };
        let key = (compiled.species, compiled.rank);
        let result = ROWS.with(|rows| {
            if rows.contains_key(&key) {
                return 1;
            }
            rows.insert(key, compiled.row);
            0
        });
        if result == 0 {
            if let Some(dropped) = PENDING.with(|pending| pending.remove(&key)) {
                forge::log::prelude::warn!(
                    "Dropping pending monster reward ({:#06x}, rank {}) from {}: superseded by MRW1 registration",
                    key.0.0,
                    key.1,
                    dropped.source
                );
            }
            ensure_hook();
        }
        result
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

    fn commit_manifest_row(compiled: CompiledRewardRow, source: &str) {
        if crate::species::is_retail(compiled.species) {
            forge::log::prelude::warn!(
                "Rejecting protected retail species {:#06x} in monster reward manifest {source}",
                compiled.species.0
            );
            return;
        }
        let key = (compiled.species, compiled.rank);
        let already_active = ROWS.with(|rows| rows.contains_key(&key));
        if already_active {
            forge::log::prelude::warn!(
                "Ignoring duplicate monster reward ({:#06x}, rank {}) from {source}: already active",
                key.0.0,
                key.1
            );
            return;
        }
        let inserted = PENDING.with(|pending| {
            if pending.contains_key(&key) {
                return false;
            }
            pending.insert(
                key,
                PendingReward {
                    compiled,
                    source: String::from(source),
                },
            );
            true
        });
        if !inserted {
            forge::log::prelude::warn!(
                "Ignoring duplicate pending monster reward ({:#06x}, rank {}) from {source}",
                key.0.0,
                key.1
            );
        }
    }

    /// Scan `app:/nativeNX/table/monster_reward/**/*.json` once per file, stage
    /// validated rows, and activate any whose species and custom items are ready.
    pub(crate) fn scan_romfs() {
        let mut files = Vec::new();
        collect_json_files(REWARD_DIR_REL, 0, &mut files);
        let mut staged = false;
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
                Ok(rows) => {
                    for row in rows {
                        commit_manifest_row(row, &rel);
                        staged = true;
                    }
                }
                Err(err) => {
                    forge::log::prelude::warn!("Invalid monster reward manifest {rel}: {err}");
                }
            }
        }
        if staged {
            try_activate_pending();
        }
    }

    static SERVICE: Service = Service { register };

    pub(crate) fn install() {
        unsafe {
            publish(&SERVICE);
        }
    }
}

#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub(crate) use runtime::{install, scan_romfs, try_activate_pending};
