//! Native weapon & armor 3D model, chain, and ARC resolution (Option A: `0x288D10` + `0x152960` + `0x15339C`).

use alloc::{collections::BTreeMap, ffi::CString, format, vec::Vec};
use core::{
    ffi::{CStr, c_char},
    fmt::Write,
    sync::atomic::{AtomicBool, Ordering},
};
use mhgu_sdk::{
    armor::{ArmorPart, NATIVE_ARMOR_MODEL_LIMIT},
    stage::path_hash,
    sync::Shared,
    weapon::{WeaponKind, native::native_model_limit},
};

/// Distinct from `species::custom`'s `0x40000000` prefix.
pub(super) const RESOURCE_PREFIX: u32 = 0x5000_0000;
const KIND_MOD: u32 = 0x58a1_5856;
const KIND_CHN: u32 = 0x535d_969f;

const ARMOR_SLOT_NAMES: [&str; 5] = ["body", "arm", "wst", "leg", "helm"];

pub(super) fn gu_weapon_native_model_limit(kind: u8) -> u32 {
    WeaponKind::from_gu(kind).map_or(200, |k| u32::from(native_model_limit(k)))
}

/// Format GU's default `.mod` resource path for `(kind, part_slot, model_id)`.
pub(super) fn default_weapon_model_path(kind: u8, part_slot: u32, model_id: u32) -> Option<alloc::string::String> {
    let m = model_id;
    match (kind, part_slot) {
        (0, 0) => Some(format!("weapon\\w00\\two{m:03}\\two{m:03}")),
        (1, 0) => Some(format!("weapon\\w01\\one{m:03}\\one{m:03}")),
        (1, 1) => Some(format!("weapon\\w01\\one{m:03}\\sld{m:03}")),
        (2, 0) => Some(format!("weapon\\w02\\ham{m:03}\\ham{m:03}")),
        (3, 0) => Some(format!("weapon\\w03\\lan{m:03}\\lan{m:03}")),
        (3, 1) => Some(format!("weapon\\w03\\lan{m:03}\\sld{m:03}")),
        (4, 0) => Some(format!("weapon\\w04\\hbg{m:03}\\hbg{m:03}")),
        (6, 0) => Some(format!("weapon\\w06\\lbg{m:03}\\lbg{m:03}")),
        (7, 0) => Some(format!("weapon\\w07\\swo{m:03}\\ken{m:03}")),
        (7, 1) => Some(format!("weapon\\w07\\swo{m:03}\\saya{m:03}")),
        (8, 0) => Some(format!("weapon\\w08\\axe{m:03}\\axe{m:03}")),
        (9, 0) => Some(format!("weapon\\w09\\gun{m:03}\\gun{m:03}")),
        (9, 1) => Some(format!("weapon\\w09\\gun{m:03}\\sld{m:03}")),
        (10, 0) => Some(format!("weapon\\w10\\bow{m:03}\\bow{m:03}")),
        (10, 1) => Some(format!("weapon\\w10\\bow{m:03}\\ya{m:03}")),
        (11, 0) => Some(format!("weapon\\w11\\sou{m:03}\\sou_l{m:03}")),
        (11, 1) => Some(format!("weapon\\w11\\sou{m:03}\\sou_r{m:03}")),
        (12, 0) => Some(format!("weapon\\w12\\hue{m:03}\\hue{m:03}")),
        (13, 0) => Some(format!("weapon\\w13\\rod{m:03}\\rod{m:03}")),
        (14, 0) => Some(format!("weapon\\w14\\gaxe{m:03}\\blade{m:03}")),
        (14, 1) => Some(format!("weapon\\w14\\gaxe{m:03}\\sld{m:03}")),
        _ => None,
    }
}

/// Format GU's default armor `.mod` / `.chn` resource path (`model_slot`: `0=body..4=helm`).
pub(super) fn default_armor_model_path(gender: u32, model_slot: u32, model_id: u32) -> Option<alloc::string::String> {
    let g = match gender {
        0 => 'm',
        1 => 'f',
        _ => return None,
    };
    let slot_name = *ARMOR_SLOT_NAMES.get(model_slot as usize)?;
    Some(format!("player\\mod\\{g}\\pl{model_id:03}\\{g}_{slot_name}{model_id:03}"))
}

#[derive(Clone, Default)]
pub(super) struct WeaponModelOverride {
    pub archive: Option<CString>,
    pub primary_model: Option<CString>,
    pub secondary_model: Option<CString>,
}

#[derive(Clone, Default)]
pub(super) struct ArmorModelOverride {
    pub archive: Option<CString>,
    pub model: Option<CString>,
    pub chain: Option<CString>,
}

#[derive(Default)]
struct ModelStore {
    has_extensions: bool,
    weapon_overrides: BTreeMap<(u8, u16), WeaponModelOverride>,
    /// Keyed by `(gender 0/1, model_slot 0..4, model_id)` (`model_slot` follows `off_173E650`).
    armor_overrides: BTreeMap<(u8, u8, u16), ArmorModelOverride>,
    resources: Vec<(u32, u32)>,
    resource_index: BTreeMap<(u32, u32), u32>,
}

static MODELS: Shared<ModelStore> = Shared::new(ModelStore {
    has_extensions: false,
    weapon_overrides: BTreeMap::new(),
    armor_overrides: BTreeMap::new(),
    resources: Vec::new(),
    resource_index: BTreeMap::new(),
});
static HAS_CUSTOM_ARCHIVES: AtomicBool = AtomicBool::new(false);

pub(super) fn mark_extensions_active() {
    MODELS.with(|m| m.has_extensions = true);
}

pub(super) fn register_weapon_model_override(kind: u8, model_id: u16, ov: WeaponModelOverride) {
    if u32::from(model_id) < gu_weapon_native_model_limit(kind) {
        return;
    }
    if ov.archive.is_some() {
        HAS_CUSTOM_ARCHIVES.store(true, Ordering::Release);
    }
    MODELS.with(|m| {
        m.has_extensions = true;
        // A later high-ID registration may reuse a low row's model slot.
        m.weapon_overrides.entry((kind, model_id)).or_insert(ov);
    });
}

pub(super) fn register_armor_model_override(
    gender: u8,
    part: ArmorPart,
    model_id: u16,
    ov: ArmorModelOverride,
) {
    if model_id < NATIVE_ARMOR_MODEL_LIMIT {
        return;
    }
    if ov.archive.is_some() {
        HAS_CUSTOM_ARCHIVES.store(true, Ordering::Release);
    }
    let model_slot = part.model_slot();
    MODELS.with(|m| {
        m.has_extensions = true;
        m.armor_overrides.insert((gender, model_slot, model_id), ov);
    });
}

pub(crate) fn is_model_archive(path: &CStr) -> bool {
    if !HAS_CUSTOM_ARCHIVES.load(Ordering::Acquire) {
        return false;
    }
    let stripped = strip_arc_prefix(path);
    MODELS.with(|m| {
        m.weapon_overrides
            .values()
            .filter_map(|v| v.archive.as_deref())
            .chain(
                m.armor_overrides
                    .values()
                    .filter_map(|v| v.archive.as_deref()),
            )
            .any(|arch| strip_arc_prefix(arch) == stripped)
    })
}

fn synthetic_key(path: &str, kind: u32) -> u32 {
    let hash = path_hash(path.as_bytes());
    MODELS.with(|m| {
        if let Some(&key) = m.resource_index.get(&(hash, kind)) {
            return key;
        }
        let idx = m.resources.len() as u32;
        if idx >= 0x0FFF_FFFF {
            return 0;
        }
        m.resources.push((hash, kind));
        let key = RESOURCE_PREFIX | idx;
        m.resource_index.insert((hash, kind), key);
        key
    })
}

pub(crate) fn resolve_resource(key: u32) -> Option<u32> {
    if key & 0xF000_0000 != RESOURCE_PREFIX {
        return None;
    }
    let idx = (key & 0x0FFF_FFFF) as usize;
    let (hash, kind) = MODELS.with(|m| m.resources.get(idx).copied())?;
    let base = forge::mem::text_addr();
    let cache = unsafe { *((base + 0x2126A64) as *const u32) };
    if cache == 0 {
        return Some(0);
    }
    let lookup = unsafe { *(*(cache as *const *const u32)).add(14) };
    let lookup_fn: unsafe extern "C" fn(u32, u32, u32, u32) -> u32 =
        unsafe { core::mem::transmute(lookup) };
    Some(unsafe { lookup_fn(cache, lookup, hash, kind) })
}

fn strip_arc_prefix(raw: &CStr) -> &CStr {
    let bytes = raw.to_bytes();
    if bytes.len() > 4 && bytes[..4].eq_ignore_ascii_case(b"arc\\") {
        // Safe because `raw` is NUL-terminated at its end and `raw.to_bytes().len() > 4`.
        return unsafe { CStr::from_ptr(raw.as_ptr().add(4)) };
    }
    raw
}

/// Called from the unified `0x15339C` hook (`stage::arc_path_builder`).
pub(crate) unsafe fn rewrite_arc_path(out_mt_str: u32, case_id: u32, arg4: u32, arg5: u32) -> bool {
    let override_path: Option<CString> = match case_id {
        34 => {
            if arg5 < gu_weapon_native_model_limit(arg4 as u8) {
                return false;
            }
            MODELS.with(|m| {
                m.weapon_overrides
                    .get(&(arg4 as u8, arg5 as u16))
                    .and_then(|ov| ov.archive.clone())
            })
        }
        42 | 44 => {
            if arg5 < u32::from(NATIVE_ARMOR_MODEL_LIMIT) {
                return false;
            }
            let gender = if case_id == 42 { 0u8 } else { 1u8 };
            MODELS.with(|m| {
                m.armor_overrides
                    .get(&(gender, arg4 as u8, arg5 as u16))
                    .and_then(|ov| ov.archive.clone())
            })
        }
        _ => None,
    }
    .or_else(|| {
        matches!(case_id, 35 | 38 | 40)
            .then(|| unsafe { super::effects::resolve_arc_path(case_id, arg4, arg5) })
            .flatten()
    });
    let Some(path) = override_path else {
        return false;
    };
    let rel = strip_arc_prefix(&path);
    let fmt_mt_str: unsafe extern "C" fn(u32, *const c_char, ...) -> u32 =
        unsafe { core::mem::transmute(forge::mem::text_addr() + 0x7C8CE0) };
    let existing = unsafe { read::<u32>(out_mt_str) };
    if existing != 0 {
        unsafe {
            fmt_mt_str(
                out_mt_str,
                c"%s%s".as_ptr(),
                (existing + 8) as *const c_char,
                rel.as_ptr(),
            );
        }
    } else {
        unsafe { fmt_mt_str(out_mt_str, c"%s".as_ptr(), rel.as_ptr()) };
    }
    true
}

unsafe fn read<T: Copy>(addr: u32) -> T {
    unsafe { (addr as *const T).read_unaligned() }
}

unsafe fn write<T>(addr: u32, val: T) {
    unsafe { (addr as *mut T).write_unaligned(val) };
}

macro_rules! gu {
    ($off:expr, $($arg:expr),+) => {{
        let f: unsafe extern "C" fn($(gu!(@word $arg)),+) -> u32 =
            core::mem::transmute(forge::mem::text_addr() + $off);
        f($($arg),+)
    }};
    (@word $arg:expr) => {u32};
}

/// Revised Plan Option A: handle native weapon (`7..=8`) and armor (`0..=4`)
/// part preparation directly inside the existing `0x288D10` (`parts::prepare`)
/// hook whenever a model override OR extended `model_id` is used.
pub(crate) unsafe fn prepare_native_part(actor: u32, slot: u32, part: u32) -> Option<u32> {
    if actor == 0 || part == 0 || !MODELS.with(|m| m.has_extensions) {
        return None;
    }
    let prowler = unsafe { read::<u8>(actor + 5068) } & 8 != 0;
    if prowler {
        return None;
    }
    let model_id = unsafe { read::<u32>(part + 4988) };
    if model_id == u32::MAX {
        return None;
    }

    if slot <= 4 {
        if model_id < u32::from(NATIVE_ARMOR_MODEL_LIMIT) {
            return None;
        }
        let get_gender: unsafe extern "C" fn(u32) -> u32 =
            unsafe { core::mem::transmute(read::<u32>(read::<u32>(actor) + 356)) };
        let gender = unsafe { get_gender(actor) };
        let ov = MODELS.with(|m| {
            m.armor_overrides
                .get(&(gender as u8, slot as u8, model_id as u16))
                .cloned()
        });
        let custom_mod = ov
            .as_ref()
            .and_then(|o| o.model.as_ref())
            .and_then(|c| c.to_str().ok())
            .map(alloc::string::String::from);
        let custom_chn = ov
            .as_ref()
            .and_then(|o| o.chain.as_ref())
            .and_then(|c| c.to_str().ok())
            .map(alloc::string::String::from);
        let mod_path = custom_mod
            .or_else(|| default_armor_model_path(gender, slot, model_id))?;
        let mod_key = synthetic_key(&mod_path, KIND_MOD);
        let chn_key = if let Some(path) = custom_chn {
            Some(synthetic_key(&path, KIND_CHN))
        } else if slot != 3 && model_id != 0 {
            default_armor_model_path(gender, slot, model_id).map(|p| synthetic_key(&p, KIND_CHN))
        } else {
            None
        };

        unsafe {
            let res_mgr = read::<u32>(forge::mem::text_addr() + 0x18571E8);
            let mod_res = if mod_key != 0 { gu!(0x152960, res_mgr, mod_key) } else { 0 };
            gu!(0x3071F8, part, mod_res);
            if mod_res != 0 {
                gu!(0x887660, mod_res);
            }
            let chn_res = chn_key.map_or(0, |k| gu!(0x152960, res_mgr, k));
            gu!(0x307238, part, chn_res);
            if chn_res != 0 {
                gu!(0x887660, chn_res);
            }
            gu!(0x307278, part, 0);
            if slot == 4 {
                // Prevent overflowing sub_286960's 800-entry static table on helm slot.
                let old_2282 = read::<u32>(actor + 9128);
                if old_2282 != 0 {
                    gu!(0x887660, old_2282);
                    write::<u32>(actor + 9128, 0);
                }
                let default_2283_key = gu!(0x286960, actor, gender, 4, 0);
                let res_2283 = gu!(0x152960, res_mgr, default_2283_key);
                let old_2283 = read::<u32>(actor + 9132);
                if old_2283 != 0 {
                    gu!(0x887660, old_2283);
                    write::<u32>(actor + 9132, 0);
                }
                if res_2283 != 0 {
                    write::<u32>(actor + 9132, res_2283);
                    gu!(0x887648, res_2283);
                    gu!(0x887660, res_2283);
                }
            }
            for track in 0..4 {
                gu!(0x3072B8, part, 0, track);
            }
            gu!(0x3072F8, part, 0);
            return Some(gu!(0x306E98, part, 4));
        }
    }

    if !(7..=8).contains(&slot) {
        return None;
    }
    let equip = unsafe { read::<u32>(actor + 5060) };
    if equip == 0 {
        return None;
    }
    let kind = unsafe { read::<u8>(equip + 1236) };
    if model_id < gu_weapon_native_model_limit(kind) {
        return None;
    }
    let part_slot = slot - 7;
    if kind == 13 && part_slot == 1 {
        return None;
    }
    let ov = MODELS.with(|m| m.weapon_overrides.get(&(kind, model_id as u16)).cloned());
    let custom_mod = ov.as_ref().and_then(|o| {
        if part_slot == 0 {
            o.primary_model.as_ref()
        } else {
            o.secondary_model.as_ref()
        }
    });
    let mod_path = if let Some(c) = custom_mod {
        alloc::string::String::from(c.to_str().ok()?)
    } else if model_id >= gu_weapon_native_model_limit(kind) {
        default_weapon_model_path(kind, part_slot, model_id)?
    } else {
        return None;
    };

    let mod_key = synthetic_key(&mod_path, KIND_MOD);
    unsafe {
        let res_mgr = read::<u32>(forge::mem::text_addr() + 0x18571E8);
        let mesh = if mod_key != 0 {
            gu!(0x152960, res_mgr, mod_key)
        } else {
            0
        };
        let resources = WeaponResources::load(actor, kind, part_slot, model_id, None);
        resources.prepare(part, mesh);
        if mesh != 0 {
            gu!(0x887660, mesh);
        }
        Some(gu!(0x306E98, part, 4))
    }
}

/// The eight non-mesh fields that GU 289670 passes to 307F18. Both
/// appended table rows and SDK instances use the same native motion banks.
/// Each 152960 lookup owns one reference, even when keys repeat.
pub(crate) struct WeaponResources {
    pub pwl: [u32; 3],
    pub handles: [u32; 5],
}

impl WeaponResources {
    pub(crate) unsafe fn load(
        actor: u32,
        kind: u8,
        hand: u32,
        model: u32,
        declared: Option<mhgu_sdk::weapon::native::NativePlayerWeaponListEntry>,
    ) -> Self {
        unsafe {
            let tables = read::<u32>(forge::mem::text_addr() + 0x1856b18);
            let manager = read::<u32>(forge::mem::text_addr() + 0x18571e8);
            let kind = u32::from(kind);
            let pwl = match declared {
                Some(row) => [row.gmk_mot_no, row.disp_type, row.carry_type],
                None if tables != 0 => [
                    gu!(0x13f554, tables, kind, model),
                    gu!(0x13f594, tables, kind, model),
                    gu!(0x13f5d4, tables, kind, model),
                ],
                None => [0; 3],
            };
            let mut handles = [0; 5];
            if manager != 0 {
                let keys = [
                    gu!(0x286c2c, actor, kind, 0, hand),
                    gu!(0x286c2c, actor, kind, pwl[0], hand),
                    gu!(0x286e28, actor, kind, 0, hand),
                    gu!(0x286e28, actor, kind, pwl[0], hand),
                    gu!(0x287024, actor, kind, pwl[1]),
                ];
                handles = keys.map(|key| {
                    if key == 0 {
                        0
                    } else {
                        gu!(0x152960, manager, key)
                    }
                });
            }
            Self { pwl, handles }
        }
    }

    pub(crate) unsafe fn prepare(&self, part: u32, mesh: u32) {
        unsafe {
            gu!(0x3071f8, part, mesh);
            gu!(0x307238, part, 0);
            gu!(0x307278, part, 0);
            write(part + 5028, self.pwl);
            for (track, &handle) in self.handles[..4].iter().enumerate() {
                gu!(0x3072b8, part, handle, track as u32);
            }
            gu!(0x3072f8, part, self.handles[4]);
        }
    }
}

impl Drop for WeaponResources {
    fn drop(&mut self) {
        for handle in self.handles {
            if handle != 0 {
                unsafe { gu!(0x887660, handle) };
            }
        }
    }
}

static HOOKS_INSTALLED: AtomicBool = AtomicBool::new(false);

pub(super) fn install() {
    if !HOOKS_INSTALLED.swap(true, Ordering::AcqRel) {
        crate::species::install_resource_hook();
        crate::stage::install_arc_path_hook();
    }
}

pub(super) fn check_path_valid(ptr: *const c_char) -> Option<Option<CString>> {
    if ptr.is_null() {
        return Some(None);
    }
    let cs = unsafe { CStr::from_ptr(ptr) };
    let bytes = cs.to_bytes();
    if bytes.is_empty() || bytes.len() >= 128 || !bytes.is_ascii() {
        return None;
    }
    Some(Some(cs.into()))
}

// Unused helper check to silence dead-code if no formatting helper calls `Write`.
#[allow(dead_code)]
fn _assert_write(_: &mut dyn Write) {}
