//! Runtime stage (map) registration service (`mhgu::Stage`).
//!
//! Custom maps (`28..=99`) register only their own `MapId`, `area_count`
//! (`1..=13`), and localized quest-board names—no retail template map or
//! resource-override list is required. All stage ARC paths (`0x15339c`) and
//! `sResource` lookups (`0x152960`) are synthesized directly from `(id, area,
//! is_night)` while GU's fixed 28-entry engine tables are indexed safely via
//! an internal carrier slot selected from `area_count`.
use alloc::{collections::BTreeMap, ffi::CString};
use core::{
    ffi::CStr,
    fmt::Write,
    sync::atomic::{AtomicBool, Ordering},
};
use mhgu_sdk::{
    scene::Scene,
    stage::{
        LANGUAGE_SLOTS, MAX_STAGE_AREAS, MapId, Service, StageRegistration, UpdateService,
        path_hash,
    },
    sync::Shared,
};

#[derive(Clone, PartialEq, Eq)]
struct StageEntry {
    area_count: u8,
    names: [Option<CString>; LANGUAGE_SLOTS],
}

impl StageEntry {
    /// Internal safe 28-entry carrier slot for GU's fixed static tables.
    /// Maps with `<= 2` areas use slot 16 (2-area plain stage, `flags = 0x0100`);
    /// larger maps use slot 2 (13-area stage) and suppress `area >= area_count`.
    const fn carrier_slot(&self) -> u8 {
        if self.area_count <= 2 { 16 } else { 2 }
    }

    fn localized_name(&self, lang: usize) -> Option<&CStr> {
        self.names
            .get(lang)
            .and_then(|n| n.as_deref())
            .or_else(|| self.names[1].as_deref())
            .or_else(|| self.names.iter().find_map(|n| n.as_deref()))
    }
}

static STAGES: Shared<BTreeMap<u8, StageEntry>> = Shared::new(BTreeMap::new());
static STAGE_TICKS: Shared<BTreeMap<u8, extern "C" fn(u8)>> = Shared::new(BTreeMap::new());
static HOOKS_INSTALLED: AtomicBool = AtomicBool::new(false);
static ARC_HOOK_INSTALLED: AtomicBool = AtomicBool::new(false);
static TICK_HOOK_INSTALLED: AtomicBool = AtomicBool::new(false);

pub(crate) fn install_arc_path_hook() {
    if !ARC_HOOK_INSTALLED.swap(true, Ordering::AcqRel) {
        forge::install_hook!(forge::mem::text_addr(), arc_path_builder);
    }
}

fn map_base_and_night(raw: u8) -> Option<(u8, bool)> {
    if raw == 0 || raw >= 200 {
        return None;
    }
    if raw >= 100 {
        Some((raw - 100, true))
    } else {
        Some((raw, false))
    }
}

fn active_stage_info(id: u8) -> Option<(u8, u8)> {
    STAGES.with(|stages| {
        let e = stages.get(&id)?;
        Some((e.area_count, e.carrier_slot()))
    })
}

fn quest_board_desc(mgr: u32) -> u32 {
    if mgr == 0 {
        return 0;
    }
    let base = forge::mem::text_addr();
    let quest_id = unsafe { *((mgr + 3432) as *const u32) };
    let find_res: unsafe extern "C" fn(u32, u32) -> u32 =
        unsafe { core::mem::transmute(base + 0x3ba50c) };
    let res = unsafe { find_res(mgr, quest_id) };
    if res == 0 {
        return 0;
    }
    let get_desc: unsafe extern "C" fn(u32, u32) -> u32 =
        unsafe { core::mem::transmute(base + 0x39b848) };
    unsafe { get_desc(res, 0) }
}

/// Returns `(custom_id, area_count, carrier_slot, is_night)` when a registered
/// custom map is active in the current quest or loading from the quest board.
fn active_custom_map() -> Option<(u8, u8, u8, bool)> {
    let base = forge::mem::text_addr();
    let quest_mgr = unsafe { *((base + 0x188ad90) as *const u32) };
    let mut desc = if quest_mgr != 0 {
        unsafe { *((quest_mgr + 164) as *const u32) }
    } else {
        0
    };
    if desc == 0 {
        let sys = unsafe { *((base + 0x188ca48) as *const u32) };
        let stage_id = if sys != 0 {
            unsafe { *((sys + 72) as *const u8) }
        } else {
            0xff
        };
        if stage_id != 0xff && stage_id != 0 {
            let board_mgr = unsafe { *((base + 0x188ae38) as *const u32) };
            desc = quest_board_desc(board_mgr);
        }
    }
    if desc == 0 {
        return None;
    }
    let raw = unsafe { *((desc + 16) as *const u8) };
    let (id, night) = map_base_and_night(raw)?;
    let (area_count, carrier) = active_stage_info(id)?;
    Some((id, area_count, carrier, night))
}

struct StackBuf {
    buf: [u8; 96],
    len: usize,
}

impl StackBuf {
    const fn new() -> Self {
        Self {
            buf: [0; 96],
            len: 0,
        }
    }
    fn as_bytes(&self) -> &[u8] {
        &self.buf[..self.len]
    }
}

impl Write for StackBuf {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let b = s.as_bytes();
        if self.len + b.len() > self.buf.len() {
            return Err(core::fmt::Error);
        }
        self.buf[self.len..self.len + b.len()].copy_from_slice(b);
        self.len += b.len();
        Ok(())
    }
}

enum StageLookup {
    Asset {
        crc: u32,
        day_fallback_crc: Option<u32>,
        kind: u32,
    },
    Suppress,
    Passthrough,
}

fn hash_fmt(f: impl FnOnce(&mut StackBuf) -> core::fmt::Result) -> u32 {
    let mut buf = StackBuf::new();
    let _ = f(&mut buf);
    path_hash(buf.as_bytes())
}

fn resolve_stage_key(
    key: u32,
    id: u8,
    area_count: u8,
    carrier: u8,
    night: bool,
) -> StageLookup {
    let c = u32::from(carrier);
    let ac = u32::from(area_count);
    let carrier_areas: u32 = if carrier == 16 { 2 } else { 13 };
    let tod = if night { 'n' } else { 'd' };

    let make = |kind: u32, fmt: fn(&mut StackBuf, u8, u8, char) -> core::fmt::Result, area: u8| {
        let crc = hash_fmt(|b| fmt(b, id, area, tod));
        let day_fallback_crc = if night {
            Some(hash_fmt(|b| fmt(b, id, area, 'd')))
        } else {
            None
        };
        StageLookup::Asset {
            crc,
            day_fallback_crc,
            kind,
        }
    };

    // Per-area 13-stride tables: check `base + 13*c .. base + 13*c + 13`.
    let area_slot = |base: u32| -> Option<u32> {
        let start = base + 13 * c;
        if key >= start && key < start + 13 {
            Some(key - start)
        } else {
            None
        }
    };

    // Packed per-area tables (point_pos, way_point, gui_area).
    let packed_slot = |base_c16: u32, base_c2: u32| -> Option<u32> {
        let start = if carrier == 16 { base_c16 } else { base_c2 };
        if key >= start && key < start + carrier_areas {
            Some(key - start)
        } else {
            None
        }
    };

    // Collision SBCs (g00, w00, g00-shell, w00-shell, cam)
    if let Some(a) = area_slot(41513) {
        if a >= ac {
            return StageLookup::Suppress;
        }
        return make(0x51fc779f, |b, m, a, t| {
            write!(b, "stage\\m{m:02}{t}\\m{m:02}a{a:02}{t}\\collision\\m{m:02}a{a:02}{t}-a-g00")
        }, a as u8);
    }
    if let Some(a) = area_slot(41877) {
        if a >= ac {
            return StageLookup::Suppress;
        }
        return make(0x51fc779f, |b, m, a, t| {
            write!(b, "stage\\m{m:02}{t}\\m{m:02}a{a:02}{t}\\collision\\m{m:02}a{a:02}{t}-a-w00")
        }, a as u8);
    }
    if let Some(a) = area_slot(42241) {
        if a >= ac {
            return StageLookup::Suppress;
        }
        return make(0x51fc779f, |b, m, a, t| {
            write!(b, "stage\\m{m:02}{t}\\m{m:02}a{a:02}{t}\\collision\\m{m:02}a{a:02}{t}-a-g00-shell")
        }, a as u8);
    }
    if let Some(a) = area_slot(42605) {
        if a >= ac {
            return StageLookup::Suppress;
        }
        return make(0x51fc779f, |b, m, a, t| {
            write!(b, "stage\\m{m:02}{t}\\m{m:02}a{a:02}{t}\\collision\\m{m:02}a{a:02}{t}-a-w00-shell")
        }, a as u8);
    }
    if let Some(a) = area_slot(42969) {
        if a >= ac {
            return StageLookup::Suppress;
        }
        return make(0x51fc779f, |b, m, a, t| {
            write!(b, "stage\\m{m:02}{t}\\m{m:02}a{a:02}{t}\\collision\\m{m:02}a{a:02}{t}-a-cam")
        }, a as u8);
    }

    // Area SIS info
    if let Some(a) = area_slot(43333) {
        if a >= ac {
            return StageLookup::Suppress;
        }
        return make(0x065375d5, |b, m, a, t| {
            write!(b, "stage\\m{m:02}{t}\\m{m:02}a{a:02}{t}\\m{m:02}a{a:02}{t}-info")
        }, a as u8);
    }

    // Stage descriptor (`0x6ff78212`)
    if key == 43697 + c {
        return make(0x6ff78212, |b, m, _, t| {
            write!(b, "stage\\m{m:02}{t}\\m{m:02}{t}")
        }, 0);
    }

    // Base lighting SDL (`-f`, day/night)
    if let Some(a) = area_slot(43725).or_else(|| area_slot(44089)) {
        if a >= ac {
            return StageLookup::Suppress;
        }
        return make(0x4c0db839, |b, m, a, t| {
            write!(b, "stage\\m{m:02}{t}\\m{m:02}a{a:02}{t}\\sdl\\m{m:02}a{a:02}{t}-f")
        }, a as u8);
    }

    // 4FE4C0 asks for five optional area schedulers after the lighting pass.
    // Look only in the registered map, never borrow a carrier's scene objects.
    for base in [44455u32, 46275] {
        let start = base + 65 * c;
        if (start..start + 65).contains(&key) {
            let area = (key - start) / 5;
            if area >= ac {
                return StageLookup::Suppress;
            }
            let slot = (key - start) % 5;
            let hash = |t: char| hash_fmt(|b| {
                write!(b, "stage\\m{id:02}{t}\\m{id:02}a{area:02}{t}\\sdl\\m{id:02}a{area:02}{t}-a{slot:02}")
            });
            return StageLookup::Asset {
                kind: 0x4c0db839,
                crc: hash(tod),
                day_fallback_crc: night.then(|| hash('d')),
            };
        }
    }
    if (44453..48095).contains(&key) {
        return StageLookup::Suppress;
    }

    // Per-area `-k01`..`-k04` SDLs (52 slots per map, day and night)
    for base in [48095u32, 49551u32] {
        let start = base + 52 * c;
        if key >= start && key < start + 52 {
            let rel = key - start;
            let a = rel / 4;
            let k = (rel % 4) + 1;
            if a >= ac {
                return StageLookup::Suppress;
            }
            let crc = hash_fmt(|b| {
                write!(b, "stage\\m{id:02}{tod}\\m{id:02}a{a:02}{tod}\\sdl\\m{id:02}a{a:02}{tod}-k{k:02}")
            });
            let day_fallback_crc = if night {
                Some(hash_fmt(|b| {
                    write!(b, "stage\\m{id:02}d\\m{id:02}a{a:02}d\\sdl\\m{id:02}a{a:02}d-k{k:02}")
                }))
            } else {
                None
            };
            return StageLookup::Asset {
                crc,
                day_fallback_crc,
                kind: 0x4c0db839,
            };
        }
    }

    // Synthetic keys for extra per-area `-k05`..`-k16` destructible SDLs on custom stages.
    if key >= EXTRA_KOWARE_KEY_BASE
        && key < EXTRA_KOWARE_KEY_BASE + u32::from(MAX_STAGE_AREAS) * MAX_EXTRA_KOWARE_SLOT
    {
        let rel = key - EXTRA_KOWARE_KEY_BASE;
        let a = rel / MAX_EXTRA_KOWARE_SLOT;
        let k = (rel % MAX_EXTRA_KOWARE_SLOT) + 1;
        if a >= ac {
            return StageLookup::Suppress;
        }
        let crc = hash_fmt(|b| {
            write!(b, "stage\\m{id:02}{tod}\\m{id:02}a{a:02}{tod}\\sdl\\m{id:02}a{a:02}{tod}-k{k:02}")
        });
        let day_fallback_crc = if night {
            Some(hash_fmt(|b| {
                write!(b, "stage\\m{id:02}d\\m{id:02}a{a:02}d\\sdl\\m{id:02}a{a:02}d-k{k:02}")
            }))
        } else {
            None
        };
        return StageLookup::Asset {
            crc,
            day_fallback_crc,
            kind: 0x4c0db839,
        };
    }

    // Stage terrain MOD (day and night)
    if let Some(a) = area_slot(51007).or_else(|| area_slot(51371)) {
        if a >= ac {
            return StageLookup::Suppress;
        }
        return make(0x58a15856, |b, m, a, t| {
            write!(b, "stage\\m{m:02}{t}\\m{m:02}a{a:02}{t}\\m{m:02}a{a:02}{t}")
        }, a as u8);
    }

    // Map-level item model, sound, BGM, effect, and table resources
    if key == 51735 + c {
        return make(0x58a15856, |b, m, _, t| {
            write!(b, "stage\\m{m:02}{t}\\m{m:02}{t}-item\\m{m:02}{t}-item")
        }, 0);
    }
    if key == 51790 + c {
        return make(0x58072136, |b, m, _, _| write!(b, "table\\snd_fs_ase{m:02}"), 0);
    }
    if key == 51817 + c {
        return make(0x232e228c, |b, m, _, t| {
            write!(b, "sound\\se\\map\\m{m:02}{t}\\snd_m{m:02}{t}")
        }, 0);
    }
    if key == 51848 + c {
        return make(0x2b40ae8f, |b, m, _, t| {
            write!(b, "sound\\se\\map\\m{m:02}{t}\\snd_m{m:02}{t}")
        }, 0);
    }
    if key == 51880 + c {
        return make(0x167dbbff, |b, m, _, t| {
            write!(b, "sound\\bgm\\map\\m{m:02}{t}\\bgm_m{m:02}{t}")
        }, 0);
    }
    if key == 51912 + c {
        return make(0x6fcc7ad4, |b, m, _, t| {
            write!(b, "effect\\pec\\pec_m{m:02}{t}")
        }, 0);
    }
    if key == 51968 + c {
        return make(0x5a525c16, |b, m, _, _| write!(b, "effect\\pel\\st\\m{m:02}_000"), 0);
    }
    if let Some(a) = area_slot(51996) {
        if a >= ac {
            return StageLookup::Suppress;
        }
        return make(0x2543b93e, |b, m, a, t| {
            write!(b, "sound\\call\\map\\m{m:02}{t}\\m{m:02}a{a:02}{t}")
        }, a as u8);
    }
    if let Some(a) = area_slot(52724) {
        if a >= ac {
            return StageLookup::Suppress;
        }
        return make(0x1bcc4966, |b, m, a, t| {
            write!(b, "sound\\se\\map\\m{m:02}{t}\\m{m:02}a{a:02}{t}\\snd_m{m:02}a{a:02}{t}")
        }, a as u8);
    }
    if let Some(a) = area_slot(53452) {
        if a >= ac {
            return StageLookup::Suppress;
        }
        return make(0x6b41a2f9, |b, m, a, t| {
            write!(b, "stage\\m{m:02}{t}\\m{m:02}a{a:02}{t}\\etc\\m{m:02}a{a:02}{t}-cam")
        }, a as u8);
    }
    if key == 53816 + c {
        return make(0x5a525c16, |b, m, _, _| write!(b, "effect\\pel\\st\\m{m:02}_100"), 0);
    }
    if key == 53844 + c {
        return make(0x0c6d4399, |b, m, _, t| {
            write!(b, "table\\stage\\setItemData\\m{m:02}{t}")
        }, 0);
    }
    if let Some(a) = area_slot(53872) {
        if a >= ac {
            return StageLookup::Suppress;
        }
        return make(0x1e329efc, |b, m, a, _| {
            write!(b, "relation\\m{m:02}\\m{m:02}a{a:02}")
        }, a as u8);
    }
    if key == 54244 + c {
        return make(0x02dd067f, |b, m, _, t| {
            write!(b, "table\\stage\\kowareObjData\\m{m:02}{t}")
        }, 0);
    }
    if let Some(a) = packed_slot(54465, 54337) {
        if a >= ac {
            return StageLookup::Suppress;
        }
        return make(0x450a16e3, |b, m, a, _| {
            write!(b, "stage\\_point_pos\\map{m:02}\\m{m:02}a{a:02}")
        }, a as u8);
    }
    if let Some(a) = packed_slot(54659, 54531) {
        if a >= ac {
            return StageLookup::Suppress;
        }
        return make(0x5f36b659, |b, m, a, _| {
            write!(b, "stage\\_way_point\\map{m:02}\\m{m:02}a{a:02}")
        }, a as u8);
    }

    // Gather/rank tables (low / high / g)
    let rank_base = 54712 + 10 * c;
    if key == rank_base - 1 || key == rank_base {
        return make(0x25fd693f, |b, m, _, t| {
            write!(b, "stage\\m{m:02}{t}\\m{m:02}{t}_low")
        }, 0);
    }
    if key == rank_base + 1 {
        return make(0x25fd693f, |b, m, _, t| {
            write!(b, "stage\\m{m:02}{t}\\m{m:02}{t}_high")
        }, 0);
    }
    if key == rank_base + 8 {
        return make(0x25fd693f, |b, m, _, t| {
            write!(b, "stage\\m{m:02}{t}\\m{m:02}{t}_g")
        }, 0);
    }

    if key == 54991 + c || key == 55019 + c || key == 55047 + c {
        return make(0x52776ab1, |b, m, _, t| {
            write!(b, "stage\\m{m:02}{t}\\m{m:02}{t}")
        }, 0);
    }
    if key == 55075 + c {
        return make(0x0947f3c8, |b, m, _, _| {
            write!(b, "enemy\\area_patrol\\_map{m:02}")
        }, 0);
    }
    if key == 55103 + c {
        return make(0x15e98d21, |b, m, _, _| {
            write!(b, "enemy\\area_select\\_map{m:02}")
        }, 0);
    }
    if key == 55132 + c {
        return make(0x22948394, |b, m, _, _| {
            write!(b, "eng\\GUI\\01_quest\\map\\m{m:02}\\map{m:02}dn")
        }, 0);
    }
    if let Some(a) = packed_slot(55496, 55369) {
        if a >= ac {
            return StageLookup::Suppress;
        }
        return make(0x22948394, |b, m, a, _| {
            write!(b, "eng\\GUI\\01_quest\\map\\m{m:02}\\m{m:02}a{a:02}dn")
        }, a as u8);
    }

    StageLookup::Passthrough
}

/// Called from the shared `0x152960` resource-lookup hook.
pub(crate) fn resolve_resource(key: u32) -> Option<u32> {
    let (id, area_count, carrier, night) = active_custom_map()?;
    match resolve_stage_key(key, id, area_count, carrier, night) {
        StageLookup::Passthrough => None,
        StageLookup::Suppress => Some(0),
        StageLookup::Asset {
            crc,
            day_fallback_crc,
            kind,
        } => {
            let cache = unsafe { *((forge::mem::text_addr() + 0x2126a64) as *const u32) };
            if cache == 0 {
                return Some(0);
            }
            let lookup = unsafe { *(*(cache as *const *const u32)).add(14) };
            let lookup_fn: unsafe extern "C" fn(u32, u32, u32, u32) -> u32 =
                unsafe { core::mem::transmute(lookup) };
            let hit = unsafe { lookup_fn(cache, lookup, crc, kind) };
            if hit != 0 {
                return Some(hit);
            }
            if let Some(day_crc) = day_fallback_crc {
                return Some(unsafe { lookup_fn(cache, lookup, day_crc, kind) });
            }
            Some(0)
        }
    }
}

fn with_carrier_desc<R>(desc: u32, f: impl FnOnce() -> R) -> (Option<u8>, R) {
    if desc == 0 {
        return (None, f());
    }
    let slot = (desc + 16) as *mut u8;
    let raw = unsafe { *slot };
    let Some((id, night)) = map_base_and_night(raw) else {
        return (None, f());
    };
    let Some((_, carrier)) = active_stage_info(id) else {
        return (None, f());
    };
    let replacement = if night { carrier + 100 } else { carrier };
    unsafe { *slot = replacement };
    let ret = f();
    unsafe { *slot = raw };
    (Some(id), ret)
}

#[forge::hook(offset = 0x3a30f4)]
unsafe fn quest_map_id(quest: u32) -> u32 {
    let desc = unsafe { *((quest + 164) as *const u32) };
    if desc != 0 {
        let raw = unsafe { *((desc + 16) as *const u8) };
        if let Some((id, _)) = map_base_and_night(raw)
            && let Some((_, carrier)) = active_stage_info(id)
        {
            return u32::from(carrier);
        }
    }
    original!(quest)
}

#[forge::hook(offset = 0x3bd2a8)]
unsafe fn quest_entry_map_id(mgr: u32) -> u32 {
    let desc = quest_board_desc(mgr);
    if desc != 0 {
        let raw = unsafe { *((desc + 16) as *const u8) };
        if let Some((id, _)) = map_base_and_night(raw)
            && let Some((_, carrier)) = active_stage_info(id)
        {
            return u32::from(carrier);
        }
    }
    original!(mgr)
}

#[forge::hook(offset = 0x3ad988)]
unsafe fn quest_spawn_table(a1: u32, desc: u32) -> u32 {
    if desc != 0 {
        let raw = unsafe { *((desc + 16) as *const u8) };
        if let Some((id, _)) = map_base_and_night(raw)
            && let Some((area_count, _)) = active_stage_info(id)
        {
            let quest_id = unsafe { *((desc + 8) as *const u32) };
            if let Some(area) = crate::quest::player_start_area(quest_id, id, area_count) {
                return u32::from(area);
            }
            // Spawn in camp (area 0) by default; for secret/arena start (type 2),
            // spawn in area 1 when present.
            let start_type = unsafe { *((desc + 17) as *const i8) };
            return if start_type == 2 && area_count > 1 { 1 } else { 0 };
        }
    }
    original!(a1, desc)
}

#[forge::hook(offset = 0x15339c)]
unsafe fn arc_path_builder(a1: u32, a2: u32, a3: u32, a4: u32, a5: u32) -> u32 {
    if matches!(a3, 49 | 54 | 55 | 56 | 57 | 58 | 59)
        && let Some((custom_id, _, carrier, _)) = active_custom_map()
        && a4 == u32::from(carrier)
    {
        return original!(a1, a2, a3, u32::from(custom_id), a5);
    }
    if unsafe { crate::equipment::rewrite_arc_path(a2, a3, a4, a5) } {
        return 1;
    }
    original!(a1, a2, a3, a4, a5)
}

/// Wrap GU's quest-board row draw (`0x61225C`, hooked once in `quest::board`)
/// with the active quest descriptor when custom stages are registered.
pub(crate) unsafe fn with_board_row_carrier<R>(a3: u32, a4: u32, body: impl FnOnce() -> R) -> R {
    if !HOOKS_INSTALLED.load(Ordering::Acquire) {
        return body();
    }
    let desc = if a4 != 0 && unsafe { *((a4 + 10328 * a3) as *const u32) } != 0 {
        let base = forge::mem::text_addr();
        let mgr = unsafe { *((base + 0x188ae38) as *const u32) };
        if mgr != 0 {
            let f1: unsafe extern "C" fn(u32, u32) -> u32 =
                unsafe { core::mem::transmute(base + 0x3bf718) };
            let f2: unsafe extern "C" fn(u32, u32) -> u32 =
                unsafe { core::mem::transmute(base + 0x3b9fd4) };
            let idx = unsafe { f1(mgr, a3 & 0xffff) };
            unsafe { f2(mgr, idx) }
        } else {
            0
        }
    } else {
        0
    };
    with_carrier_desc(desc, body).1
}

static BOARD_DETAIL_HOOK: AtomicBool = AtomicBool::new(false);

pub(crate) fn ensure_board_detail_hook() {
    if !BOARD_DETAIL_HOOK.swap(true, Ordering::AcqRel) {
        forge::install_hook!(forge::mem::text_addr(), board_detail);
    }
}

#[forge::hook(offset = 0x613170)]
unsafe fn board_detail(a1: u32, a2: u32, desc: u32, a4: u32) -> u32 {
    let (custom_id, ret) = crate::species::icon::with_quest_icons(&[desc], || {
        with_carrier_desc(desc, || original!(a1, a2, desc, a4))
    });
    if let Some(id) = custom_id {
        let base = forge::mem::text_addr();
        let sys = unsafe { *((base + 0x188ca48) as *const u32) };
        let lang = if sys != 0 {
            unsafe { *((sys + 165) as *const u8) as usize }
        } else {
            1
        };
        let name_ptr = STAGES.with(|stages| {
            stages
                .get(&id)
                .and_then(|e| e.localized_name(lang))
                .map(|s| s.as_ptr() as u32)
        });
        if let Some(ptr) = name_ptr {
            let set_text: unsafe extern "C" fn(u32, u32, u32, u32) -> u32 =
                unsafe { core::mem::transmute(base + 0x56ea08) };
            unsafe { set_text(a1, 3, 4, ptr) };
        }
    }
    ret
}

#[forge::hook(offset = 0x6135fc)]
unsafe fn board_icon(a1: u32, a2: u32, desc: u32, a4: u32, a5: u32) -> u32 {
    with_carrier_desc(desc, || original!(a1, a2, desc, a4, a5)).1
}

const EXTRA_KOWARE_KEY_BASE: u32 = 0x7f00_0000;
const MAX_EXTRA_KOWARE_SLOT: u32 = 16;

#[forge::hook(offset = 0x4fe9c0)]
unsafe fn load_stage_koware_sdls(stage: u32) -> u32 {
    let ret = original!(stage);
    if let Some((_, area_count, _, _)) = active_custom_map() {
        let base = forge::mem::text_addr();
        let load_sdl: unsafe extern "C" fn(u32, u32, u32, u32, u32, u32) -> u32 =
            unsafe { core::mem::transmute(base + 0x500bb4) };
        for area in 0..u32::from(area_count) {
            for k in 5..=MAX_EXTRA_KOWARE_SLOT {
                let key = EXTRA_KOWARE_KEY_BASE + area * MAX_EXTRA_KOWARE_SLOT + (k - 1);
                unsafe { load_sdl(stage, area, k, key, 1, 0) };
            }
        }
    }
    ret
}

#[forge::hook(offset = 0x614778)]
unsafe fn board_info(a1: u32, desc: u32) -> u32 {
    with_carrier_desc(desc, || original!(a1, desc)).1
}

unsafe extern "C" fn register(raw: *const StageRegistration) -> i32 {
    if !mhgu_sdk::service::on_game_thread() || raw.is_null() {
        return 2;
    }
    let reg = unsafe { &*raw };
    let id = MapId(reg.id);
    if !id.is_custom() || reg.area_count == 0 || reg.area_count > MAX_STAGE_AREAS {
        return 2;
    }
    let mut names: [Option<CString>; LANGUAGE_SLOTS] = core::array::from_fn(|_| None);
    for (slot, &ptr) in names.iter_mut().zip(reg.names.iter()) {
        if !ptr.is_null() {
            let cs = unsafe { CStr::from_ptr(ptr) };
            if cs.to_str().is_err() {
                return 2;
            }
            *slot = Some(cs.into());
        }
    }

    let entry = StageEntry {
        area_count: reg.area_count,
        names,
    };

    let rc = STAGES.with(|stages| {
        if let Some(existing) = stages.get(&id.get()) {
            return i32::from(existing != &entry);
        }
        stages.insert(id.get(), entry);
        0
    });
    if rc == 0 && !HOOKS_INSTALLED.swap(true, Ordering::AcqRel) {
        let base = forge::mem::text_addr();
        crate::species::install_resource_hook();
        install_arc_path_hook();
        forge::install_hook!(base, quest_map_id);
        forge::install_hook!(base, quest_entry_map_id);
        forge::install_hook!(base, quest_spawn_table);
        ensure_board_detail_hook();
        forge::install_hook!(base, board_icon);
        forge::install_hook!(base, board_info);
        forge::install_hook!(base, load_stage_koware_sdls);
    }
    rc
}

extern "C" fn is_registered(id: MapId) -> bool {
    mhgu_sdk::service::on_game_thread() && STAGES.with(|stages| stages.contains_key(&id.get()))
}

#[forge::hook(offset = 0x518c08)]
unsafe fn stage_unit_move(unit: u32) -> u32 {
    let ret = original!(unit);
    if let Some((id, _, _, _)) = active_custom_map()
        && let Some(tick) = STAGE_TICKS.with(|ticks| ticks.get(&id).copied())
        && let Some(area) = Scene::active_area()
    {
        tick(area);
    }
    ret
}

unsafe extern "C" fn set_tick(id: MapId, tick: Option<extern "C" fn(u8)>) -> i32 {
    if !mhgu_sdk::service::on_game_thread() || !id.is_custom() {
        return 2;
    }
    let exists = STAGES.with(|stages| stages.contains_key(&id.get()));
    if !exists {
        return 2;
    }
    STAGE_TICKS.with(|ticks| {
        if let Some(cb) = tick {
            ticks.insert(id.get(), cb);
        } else {
            ticks.remove(&id.get());
        }
    });
    if tick.is_some() && !TICK_HOOK_INSTALLED.swap(true, Ordering::AcqRel) {
        forge::install_hook!(forge::mem::text_addr(), stage_unit_move);
    }
    0
}

static SERVICE: Service = Service {
    register,
    is_registered,
};

static UPDATE_SERVICE: UpdateService = UpdateService { set_tick };

pub(crate) fn install() {
    unsafe {
        mhgu_sdk::stage::publish(&SERVICE);
        mhgu_sdk::stage::publish_update(&UPDATE_SERVICE);
    }
}
