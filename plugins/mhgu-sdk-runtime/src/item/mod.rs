//! Append-only custom item / material registration (`mhgu::ItemRegistry`, `ITM1`),
//! convention-directory JSON scanning (`app:/nativeNX/table/item/**/*.json`),
//! and character-sidecar persistence for the item box and pouch.

pub mod manifest;
mod pages;
pub(crate) use pages::{Extra, valid_extra};
#[cfg(all(target_arch = "arm", target_endian = "little"))]
mod expanded;

#[cfg(all(target_arch = "arm", target_endian = "little"))]
mod facility;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
mod sort;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
mod storage;

#[cfg(all(target_arch = "arm", target_endian = "little"))]
mod runtime {
    use super::manifest::{LocalizedItemText, ParsedItem, parse_manifest_bytes};
    use crate::save::fs;
    use alloc::{
        collections::{BTreeMap, BTreeSet},
        ffi::CString,
        format,
        string::String,
        vec::Vec,
    };
    use core::{
        ffi::CStr,
        ptr,
        sync::atomic::{AtomicBool, Ordering},
    };
    use mhgu_sdk::{
        item::{
            ItemRegistration, ItemRowData, LANGUAGE_SLOTS, NATIVE_ITEM_COUNT, Service,
            is_valid_custom_item_id,
        },
        sync::Shared,
    };

    const ITEM_DIR_REL: &str = "nativeNX/table/item";
    const MAX_SCAN_DEPTH: usize = 3;
    const MAX_MANIFEST_BYTES: usize = 4 * 1024 * 1024;
    const ITEM_ROW_SIZE: usize = 56;

    #[derive(Clone, PartialEq, Eq)]
    struct CustomItem {
        data: ItemRowData,
        name: LocalizedItemText,
        description: LocalizedItemText,
    }

    struct ExtendedTable {
        /// Backing 16-byte-aligned-enough storage: 8-byte header `[56, count]` + `count * 56` rows.
        storage: Vec<u64>,
        r_item_data: u32,
        orig_count: u32,
        orig_rows: u32,
        rows_ptr: u32,
        new_count: u32,
    }

    impl ExtendedTable {
        const EMPTY: Self = Self {
            storage: Vec::new(),
            r_item_data: 0,
            orig_count: 0,
            orig_rows: 0,
            rows_ptr: 0,
            new_count: 0,
        };
    }

    static ITEMS: Shared<BTreeMap<u16, CustomItem>> = Shared::new(BTreeMap::new());
    // Only IDs actually owned by the active character. These rows provide GUI
    // data and exact-ID material access without registering a definition.
    static MISSING: Shared<BTreeMap<u16, CString>> = Shared::new(BTreeMap::new());
    static ACQUIRED_CUSTOM: Shared<BTreeSet<u16>> = Shared::new(BTreeSet::new());
    static EXTENDED_TABLE: Shared<ExtendedTable> = Shared::new(ExtendedTable::EMPTY);
    static SCANNED_FILES: Shared<BTreeSet<String>> = Shared::new(BTreeSet::new());
    static HOOKS_INSTALLED: AtomicBool = AtomicBool::new(false);


    /// Write one 56-byte `rItemData` row matching GU's `0x184960` + `0x185694` layout.
    unsafe fn write_item_row(dst: *mut u8, vtable: u32, d: &ItemRowData) {
        unsafe {
            ptr::write_bytes(dst, 0, ITEM_ROW_SIZE);
            (dst as *mut u32).write_unaligned(vtable);
            *dst.add(4) = u8::from(d.chougou);
            (dst.add(8) as *mut u32).write_unaligned(u32::from(d.id));
            *dst.add(12) = d.item_type;
            *dst.add(13) = d.rarity;
            *dst.add(14) = d.max_carry;
            (dst.add(16) as *mut u16).write_unaligned(d.sort_id);
            *dst.add(18) = u8::from(d.account);
            *dst.add(19) = u8::from(d.supply);
            *dst.add(20) = u8::from(d.eatable);
            *dst.add(21) = u8::from(d.show_window);
            *dst.add(22) = u8::from(d.appraise);
            *dst.add(23) = u8::from(d.infinity);
            *dst.add(24) = d.icon_type;
            *dst.add(25) = d.icon_color;
            *dst.add(26) = d.se_type;
            (dst.add(28) as *mut u32).write_unaligned(d.sell_price);
            (dst.add(32) as *mut u32).write_unaligned(d.buy_price);
            *dst.add(36) = d.category_value;
            for (i, &cat) in d.category_types.iter().enumerate() {
                (dst.add(38 + 2 * i) as *mut u16).write_unaligned(cat);
            }
        }
    }

    fn install_lazy_hooks() {
        if HOOKS_INSTALLED.swap(true, Ordering::AcqRel) {
            return;
        }
        let base = forge::mem::text_addr();
        crate::equipment::text::ensure_installed(base);
        forge::install_hook!(base, r_item_data_dtor);
        forge::install_hook!(base, bitmap_set);
        forge::install_hook!(base, bitmap_clear);
        forge::install_hook!(base, bitmap_get);
        forge::install_hook!(base, bitmap_reset);
        super::facility::install(base);
        super::install_box_hooks(base);
        super::storage::install(base);
    }

    fn apply_table_extension() {
        let max_id = ITEMS.with(|map| map.keys().next_back().copied());
        let max_id = max_id.max(MISSING.with(|map| map.keys().next_back().copied()));
        if max_id.is_none() && EXTENDED_TABLE.with(|ext| ext.rows_ptr == 0) {
            return;
        }
        let base = forge::mem::text_addr();
        let mgr = unsafe { *((base + 0x18583A8) as *const u32) };
        if mgr == 0 {
            return;
        }
        let r_item = unsafe { *((mgr + 28) as *const u32) };
        if r_item == 0 {
            return;
        }
        let vtable = base + 0x173ED80;
        let needed_count = max_id.map_or(0, |id| u32::from(id) + 1);

        EXTENDED_TABLE.with(|ext| {
            let cur_count = unsafe { *((r_item + 100) as *const u32) };
            let cur_rows = unsafe { *((r_item + 108) as *const u32) };
            if cur_rows == 0 || cur_count == 0 {
                return;
            }
            // Capture retail buffer pointer if this is a fresh rItemData instance.
            if ext.r_item_data != r_item || cur_rows != ext.rows_ptr {
                ext.r_item_data = r_item;
                ext.orig_count = cur_count;
                ext.orig_rows = cur_rows;
            }
            if needed_count == 0 {
                unsafe {
                    *((r_item + 100) as *mut u32) = ext.orig_count;
                    *((r_item + 108) as *mut u32) = ext.orig_rows;
                }
                *ext = ExtendedTable::EMPTY;
                return;
            }
            let target_count = needed_count.max(ext.orig_count);
            let total_bytes = 8 + (target_count as usize) * ITEM_ROW_SIZE;
            let words = total_bytes.div_ceil(8);
            let mut storage = alloc::vec![0u64; words];
            let base_ptr = storage.as_mut_ptr() as *mut u8;
            unsafe {
                (base_ptr as *mut u32).write(ITEM_ROW_SIZE as u32);
                (base_ptr.add(4) as *mut u32).write(target_count);
                let rows_dst = base_ptr.add(8);
                // Preserve retail rows verbatim.
                ptr::copy_nonoverlapping(
                    ext.orig_rows as *const u8,
                    rows_dst,
                    (ext.orig_count as usize) * ITEM_ROW_SIZE,
                );
                // Initialize extended holes with default vtable so any stray lookup stays safe.
                for idx in (ext.orig_count as usize)..(target_count as usize) {
                    let row = rows_dst.add(idx * ITEM_ROW_SIZE);
                    (row as *mut u32).write_unaligned(vtable);
                }
                MISSING.with(|map| {
                    for &id in map.keys() {
                        let dst = rows_dst.add(usize::from(id) * ITEM_ROW_SIZE);
                        if dst.add(8).cast::<u32>().read_unaligned() == 0 {
                            // GU 19C58C uses max_carry for pouch transfers.
                            // 71C02C confirms a zero-price discard separately.
                            let mut row = ItemRowData::material(id, 1, 0, 12, 3);
                            row.max_carry = 0;
                            row.sort_id = u16::MAX;
                            write_item_row(dst, vtable, &row);
                        }
                    }
                });
                // Populate registered custom items.
                ITEMS.with(|map| {
                    for (&id, item) in map.iter() {
                        if u32::from(id) >= ext.orig_count && u32::from(id) < target_count {
                            write_item_row(
                                rows_dst.add((id as usize) * ITEM_ROW_SIZE),
                                vtable,
                                &item.data,
                            );
                        }
                    }
                });
                let new_rows_ptr = rows_dst as u32;
                *((r_item + 100) as *mut u32) = target_count;
                *((r_item + 108) as *mut u32) = new_rows_ptr;
                ext.storage = storage;
                ext.rows_ptr = new_rows_ptr;
                ext.new_count = target_count;
            }
        });
    }

    fn insert_custom_item(item: CustomItem) -> i32 {
        let id = item.data.id;
        if !is_valid_custom_item_id(id)
            || item.data.max_carry == 0
            || item.data.max_carry > 99
        {
            return 2;
        }
        let rc = ITEMS.with(|map| {
            if let Some(existing) = map.get(&id) {
                return i32::from(existing != &item);
            }
            map.insert(id, item);
            0
        });
        if rc == 0 {
            if MISSING.with(|map| map.remove(&id).is_some()) {
                mark_acquired(id);
            }
            install_lazy_hooks();
            apply_table_extension();
            crate::monster_rewards::try_activate_pending();
        }
        rc
    }

    unsafe fn parse_c_text(ptrs: &[*const core::ffi::c_char; LANGUAGE_SLOTS]) -> Option<LocalizedItemText> {
        let mut slots: [Option<CString>; LANGUAGE_SLOTS] = Default::default();
        let mut any = false;
        for (dst, &ptr) in slots.iter_mut().zip(ptrs.iter()) {
            if ptr.is_null() {
                continue;
            }
            let s = unsafe { CStr::from_ptr(ptr) };
            if s.is_empty() || s.to_str().is_err() {
                return None;
            }
            *dst = Some(s.into());
            any = true;
        }
        any.then_some(LocalizedItemText { slots })
    }

    unsafe extern "C" fn register_abi(raw: *const ItemRegistration) -> i32 {
        if !mhgu_sdk::service::on_game_thread() || raw.is_null() {
            return 2;
        }
        let reg = unsafe { &*raw };
        if !is_valid_custom_item_id(reg.data.id) {
            return if reg.data.id >= 1 && reg.data.id < NATIVE_ITEM_COUNT {
                1
            } else {
                2
            };
        }
        let Some(name) = (unsafe { parse_c_text(&reg.names) }) else {
            return 2;
        };
        let Some(description) = (unsafe { parse_c_text(&reg.descriptions) }) else {
            return 2;
        };
        insert_custom_item(CustomItem {
            data: reg.data,
            name,
            description,
        })
    }

    extern "C" fn is_native_item(id: u16) -> bool {
        mhgu_sdk::service::on_game_thread() && id >= 1 && id < NATIVE_ITEM_COUNT
    }

    extern "C" fn is_registered_item(id: u16) -> bool {
        mhgu_sdk::service::on_game_thread() && registered(id)
    }

    /// Lookup localized item name (`2 * id`) or description (`2 * id + 1`) for `0xB84114`.
    pub(crate) fn lookup_gmd(index: u32, lang: usize) -> Option<u32> {
        let id = u16::try_from(index / 2).ok()?;
        if !is_valid_custom_item_id(id) {
            return None;
        }
        let is_desc = (index & 1) != 0;
        if let Some(ptr) = MISSING.with(|map| map.get(&id).map(|name| name.as_ptr() as u32)) {
            if !is_desc {
                return Some(ptr);
            }
            let desc = match lang {
                7 => c"缺少道具資料，請檢查模組。\r\n可作指定素材。出售後無法恢復。",
                8 => c"缺少道具定义，请检查模组。\r\n可作指定素材。出售后无法恢复。",
                _ => c"Missing mod data. Usable in recipes\r\nby ID. Selling discards the item.",
            };
            return Some(desc.as_ptr() as u32);
        }
        ITEMS.with(|map| {
            let item = map.get(&id)?;
            let text = if is_desc {
                item.description.pick(lang)
            } else {
                item.name.pick(lang)
            }?;
            Some(text.as_ptr() as u32)
        })
    }

    pub(crate) fn registered(id: u16) -> bool {
        ITEMS.with(|items| items.contains_key(&id))
    }

    pub(super) fn placeholder(id: u16) -> bool {
        id >= NATIVE_ITEM_COUNT && MISSING.with(|items| items.contains_key(&id))
    }

    // Inspect the original table, not the SDK's placeholder rows from the
    // previous character. An earlier provider may already define this item.
    fn external_item(id: u16) -> bool {
        use crate::gu::read;
        unsafe {
            let manager = read::<u32>(forge::mem::text_addr(), 0x18583a8);
            if manager == 0 {
                return false;
            }
            let table = read::<u32>(manager, 28);
            if table == 0 {
                return false;
            }
            let current = read::<u32>(table, 108);
            let (rows, count) = EXTENDED_TABLE.with(|ext| {
                if table == ext.r_item_data && current == ext.rows_ptr {
                    (ext.orig_rows, ext.orig_count)
                } else {
                    (current, read::<u32>(table, 100))
                }
            });
            rows != 0
                && u32::from(id) < count
                && read::<u32>(rows, u32::from(id) * ITEM_ROW_SIZE as u32 + 8) == u32::from(id)
        }
    }

    pub(super) fn visible_in_box(id: u16) -> bool {
        registered(id) || placeholder(id) || external_item(id)
    }

    pub(super) fn prepare_box() {
        let mut missing = BTreeMap::new();
        crate::save::CHARACTER.with(|data| {
            let ids = data
                .custom_items
                .iter()
                .chain(&data.custom_pouch)
                .map(|e| e.item_id)
                .chain(data.item_box_extra.iter().map(|e| e[1]));
            for id in ids {
                if is_valid_custom_item_id(id) && !registered(id) && !external_item(id) {
                    missing
                        .entry(id)
                        .or_insert_with(|| CString::new(format!("Missing Item #{id}")).unwrap());
                }
            }
        });
        if MISSING.with(|map| *map == missing) {
            return;
        }
        if !missing.is_empty() {
            install_lazy_hooks();
        }
        MISSING.with(|map| *map = missing);
        apply_table_extension();
    }

    pub(super) fn mark_acquired(id: u16) {
        ACQUIRED_CUSTOM.with(|items| items.insert(id));
    }

    #[forge::hook(offset = 0x19355c)]
    unsafe fn s_item_data_init(mgr: u32) -> u32 {
        let ret = original!(mgr);
        scan_romfs();
        apply_table_extension();
        ret
    }

    #[forge::hook(offset = 0x19222c)]
    unsafe fn r_item_data_dtor(r_item: u32) -> u32 {
        EXTENDED_TABLE.with(|ext| {
            if ext.r_item_data == r_item && ext.rows_ptr != 0 {
                let cur = unsafe { *((r_item + 108) as *const u32) };
                if cur == ext.rows_ptr {
                    unsafe {
                        *((r_item + 100) as *mut u32) = ext.orig_count;
                        *((r_item + 108) as *mut u32) = ext.orig_rows;
                    }
                }
                ext.r_item_data = 0;
                ext.rows_ptr = 0;
                ext.orig_rows = 0;
                ext.orig_count = 0;
                ext.new_count = 0;
                ext.storage.clear();
            }
        });
        original!(r_item)
    }

    #[forge::hook(offset = 0x1943d4)]
    unsafe fn bitmap_set(mgr: u32, id: u32) -> u32 {
        if let Ok(item_id) = u16::try_from(id)
            && is_valid_custom_item_id(item_id)
        {
            ACQUIRED_CUSTOM.with(|set| {
                set.insert(item_id);
            });
            return mgr;
        }
        original!(mgr, id)
    }

    #[forge::hook(offset = 0x194408)]
    unsafe fn bitmap_clear(mgr: u32, id: u32) -> u32 {
        if let Ok(item_id) = u16::try_from(id)
            && is_valid_custom_item_id(item_id)
        {
            ACQUIRED_CUSTOM.with(|set| {
                set.remove(&item_id);
            });
            return mgr;
        }
        original!(mgr, id)
    }

    #[forge::hook(offset = 0x19443c)]
    unsafe fn bitmap_get(mgr: u32, id: u32) -> u32 {
        if let Ok(item_id) = u16::try_from(id)
            && item_id >= NATIVE_ITEM_COUNT
        {
            // A saved stack also satisfies a smithy recipe's key-item test.
            return u32::from(
                placeholder(item_id) || ACQUIRED_CUSTOM.with(|set| set.contains(&item_id)),
            );
        }
        original!(mgr, id)
    }

    // 0x194460 is a 4-instruction tail call (`memset(mgr + 156, 0, 0x178)`).
    // Clear both the native bitmap and custom set directly to avoid relocating its tail branch.
    #[forge::hook(offset = 0x194460)]
    unsafe fn bitmap_reset(mgr: u32) -> u32 {
        ACQUIRED_CUSTOM.with(|set| set.clear());
        if mgr != 0 {
            unsafe { ptr::write_bytes((mgr + 156) as *mut u8, 0, 0x178) };
        }
        mgr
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

    fn commit_parsed(item: ParsedItem) {
        let id = item.data.id;
        let rc = insert_custom_item(CustomItem {
            data: item.data,
            name: item.name,
            description: item.description,
        });
        if rc != 0 {
            forge::log::prelude::warn!("Failed to register custom item {id} from JSON (rc={rc})");
        }
    }

    /// Scan `app:/nativeNX/table/item/**/*.json` once per file and register valid items.
    pub(crate) fn scan_romfs() {
        let mut files = Vec::new();
        collect_json_files(ITEM_DIR_REL, 0, &mut files);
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
                Ok(items) => {
                    for item in items {
                        commit_parsed(item);
                    }
                }
                Err(err) => {
                    forge::log::prelude::warn!("Invalid item manifest {rel}: {err}");
                }
            }
        }
    }

    pub(crate) fn install(base: u32) {
        static SERVICE: Service = Service {
            register: register_abi,
            is_native: is_native_item,
            is_registered: is_registered_item,
        };
        super::expanded::install(base);
        unsafe {
            mhgu_sdk::item::publish(&SERVICE);
        }
        forge::install_hook!(base, s_item_data_init);
    }
}

#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub(crate) use runtime::{install, lookup_gmd, registered, scan_romfs};

#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub(crate) use storage::{during_character_load, finish_character_load};
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub(crate) use expanded::{snapshot_box, start_new as start_new_box};

#[cfg(all(target_arch = "arm", target_endian = "little"))]
fn install_box_hooks(base: u32) {
    use core::sync::atomic::{AtomicBool, Ordering};
    static INSTALLED: AtomicBool = AtomicBool::new(false);
    if !INSTALLED.swap(true, Ordering::Relaxed) {
        sort::install(base);
        storage::install_box(base);
    }
}
