//! Built-in GU 1.4 combat/stat trait templates exposed under the reserved `"mhgu:"` namespace.

use crate::equipment::manager::TRAITS;
use alloc::{boxed::Box, collections::BTreeMap};
use mhgu_sdk::{
    equipment::{
        EquipmentTarget, EquipmentTargetKind, InstanceHandle, ParamField, ParamType, ParamView,
        traits::{ArtGaugeSource, TraitArtGaugeContext, TraitEvadeContext, TraitStatsContext, TraitTemplate},
    },
    sync::Shared,
};

/// GU 1.4 `dword_1628EF0[0..9]`: Bladescale points added per `evade_type`.
const NATIVE_EVADE_POINTS: [u32; 9] = [7, 15, 5, 5, 5, 7, 9, 7, 5];

/// GU 1.4 `dword_1628F14[0..15]`: Bladescale trigger threshold per `WeaponKind`.
const NATIVE_THRESHOLDS: [u32; 15] = [35, 35, 35, 45, 0, 0, 0, 35, 35, 25, 0, 35, 35, 35, 35];

// ============================================================================
// 1. mhgu:bladescale
// ============================================================================

#[derive(Clone, Copy)]
struct BladescaleConfig {
    threshold: u32,
    restore: i32,
    restore_with_skill: i32,
    evade_points: Option<&'static [u32]>,
    play_sound: bool,
    sound_id: u16,
}

static BLADESCALE_CONFIGS: Shared<BTreeMap<InstanceHandle, BladescaleConfig>> =
    Shared::new(BTreeMap::new());
static BLADESCALE_COUNTERS: Shared<BTreeMap<(u32, InstanceHandle), u32>> =
    Shared::new(BTreeMap::new());
static mut NEXT_HANDLE: InstanceHandle = 1;

fn alloc_handle() -> InstanceHandle {
    unsafe {
        let h = NEXT_HANDLE;
        NEXT_HANDLE = NEXT_HANDLE.wrapping_add(1).max(1);
        h
    }
}

const BLADESCALE_SCHEMA: &[ParamField] = &[
    ParamField::optional(c"threshold", ParamType::Int)
        .with_int_range(0, 1000)
        .with_default_int(0),
    ParamField::optional(c"restore", ParamType::Int)
        .with_int_range(1, 255)
        .with_default_int(5),
    ParamField::optional(c"restore_with_skill", ParamType::Int)
        .with_int_range(1, 255)
        .with_default_int(7),
    ParamField::optional(c"evade_points", ParamType::IntArray),
    ParamField::optional(c"play_sound", ParamType::Bool).with_default_bool(true),
    ParamField::optional(c"sound_id", ParamType::Int)
        .with_int_range(0, 65535)
        .with_default_int(129),
];

unsafe extern "C" fn bladescale_instantiate(
    _target: EquipmentTarget,
    raw_params: *const ParamView,
) -> InstanceHandle {
    let params = unsafe { &*raw_params };
    let threshold = params.get_int(c"threshold").unwrap_or(0) as u32;
    let restore = params.get_int(c"restore").unwrap_or(5) as i32;
    let restore_with_skill = params.get_int(c"restore_with_skill").unwrap_or(7) as i32;
    let play_sound = params.get_bool(c"play_sound").unwrap_or(true);
    let sound_id = params.get_int(c"sound_id").unwrap_or(129) as u16;

    let evade_points = if let Some(slice) = params.get_i32_slice(c"evade_points") {
        let mut pts = alloc::vec::Vec::with_capacity(slice.len());
        for &v in slice {
            if !(0..=1000).contains(&v) {
                return 0;
            }
            pts.push(v as u32);
        }
        Some(&*Box::leak(pts.into_boxed_slice()))
    } else {
        None
    };

    let handle = alloc_handle();
    BLADESCALE_CONFIGS.with(|m| {
        m.insert(
            handle,
            BladescaleConfig {
                threshold,
                restore,
                restore_with_skill,
                evade_points,
                play_sound,
                sound_id,
            },
        );
    });
    handle
}

unsafe extern "C" fn bladescale_on_evade(handle: InstanceHandle, raw_ctx: *mut TraitEvadeContext) {
    let Some(ctx) = (unsafe { raw_ctx.as_mut() }) else {
        return;
    };
    if !ctx.drawn {
        return;
    }
    let Some(cfg) = BLADESCALE_CONFIGS.with(|m| m.get(&handle).copied()) else {
        return;
    };
    let threshold = if cfg.threshold > 0 {
        cfg.threshold
    } else {
        let native = NATIVE_THRESHOLDS
            .get(usize::from(ctx.weapon_kind))
            .copied()
            .unwrap_or(0);
        if native == 0 {
            return;
        }
        native
    };
    ctx.handled_native = true;
    if ctx.sharpness >= ctx.max_sharpness {
        return;
    }
    let pts = cfg
        .evade_points
        .and_then(|arr| arr.get(usize::from(ctx.evade_type)).copied())
        .unwrap_or_else(|| {
            NATIVE_EVADE_POINTS
                .get(usize::from(ctx.evade_type))
                .copied()
                .unwrap_or(0)
        });
    if pts == 0 {
        return;
    }
    let triggered = BLADESCALE_COUNTERS.with(|counters| {
        let entry = counters.entry((ctx.player, handle)).or_insert(0);
        *entry = entry.saturating_add(pts);
        if *entry >= threshold {
            *entry = 0;
            true
        } else {
            false
        }
    });
    if triggered {
        let amount = if ctx.has_bladescale_skill {
            cfg.restore_with_skill
        } else {
            cfg.restore
        };
        ctx.restore_sharpness = ctx.restore_sharpness.saturating_add(amount);
        if cfg.play_sound {
            ctx.bladescale_sound_id = cfg.sound_id;
        }
    }
}

static TPL_BLADESCALE: TraitTemplate = TraitTemplate {
    on_evade: Some(bladescale_on_evade),
    ..TraitTemplate::new(c"mhgu:bladescale", BLADESCALE_SCHEMA, bladescale_instantiate)
};

// ============================================================================
// 2. mhgu:evade_reload
// ============================================================================

#[derive(Clone, Copy)]
struct EvadeReloadConfig {
    reload_count: i32,
    reload_count_with_skill: i32,
    chance: u32,
    play_sound: bool,
}

static EVADE_RELOAD_CONFIGS: Shared<BTreeMap<InstanceHandle, EvadeReloadConfig>> =
    Shared::new(BTreeMap::new());

const EVADE_RELOAD_SCHEMA: &[ParamField] = &[
    ParamField::optional(c"reload_count", ParamType::Int)
        .with_int_range(1, 20)
        .with_default_int(1),
    ParamField::optional(c"reload_count_with_skill", ParamType::Int)
        .with_int_range(1, 20)
        .with_default_int(2),
    ParamField::optional(c"chance", ParamType::Int)
        .with_int_range(1, 100)
        .with_default_int(100),
    ParamField::optional(c"play_sound", ParamType::Bool).with_default_bool(true),
];

unsafe extern "C" fn evade_reload_instantiate(
    _target: EquipmentTarget,
    raw_params: *const ParamView,
) -> InstanceHandle {
    let params = unsafe { &*raw_params };
    let handle = alloc_handle();
    EVADE_RELOAD_CONFIGS.with(|m| {
        m.insert(
            handle,
            EvadeReloadConfig {
                reload_count: params.get_int(c"reload_count").unwrap_or(1) as i32,
                reload_count_with_skill: params.get_int(c"reload_count_with_skill").unwrap_or(2)
                    as i32,
                chance: params.get_int(c"chance").unwrap_or(100) as u32,
                play_sound: params.get_bool(c"play_sound").unwrap_or(true),
            },
        );
    });
    handle
}

unsafe fn gu_rand() -> u32 {
    let rng: unsafe extern "C" fn() -> u32 =
        unsafe { core::mem::transmute(forge::mem::text_addr() + 0x27C8F8) };
    unsafe { rng() }
}

unsafe extern "C" fn evade_reload_on_evade(handle: InstanceHandle, raw_ctx: *mut TraitEvadeContext) {
    let Some(ctx) = (unsafe { raw_ctx.as_mut() }) else {
        return;
    };
    if !ctx.drawn {
        return;
    }
    let Some(cfg) = EVADE_RELOAD_CONFIGS.with(|m| m.get(&handle).copied()) else {
        return;
    };
    ctx.handled_native = true;
    if cfg.chance < 100 && (unsafe { gu_rand() } % 100) >= cfg.chance {
        return;
    }
    let skill_bonus = ctx.has_bladescale_skill && (unsafe { gu_rand() } % 100 > 49);
    if skill_bonus {
        ctx.reload_ammo = ctx.reload_ammo.saturating_add(cfg.reload_count_with_skill);
        if cfg.play_sound {
            ctx.reload_sound_mode = ctx.reload_sound_mode.max(3);
        }
    } else {
        ctx.reload_ammo = ctx.reload_ammo.saturating_add(cfg.reload_count);
        if cfg.play_sound {
            ctx.reload_sound_mode = ctx.reload_sound_mode.max(1);
        }
    }
}

static TPL_EVADE_RELOAD: TraitTemplate = TraitTemplate {
    on_evade: Some(evade_reload_on_evade),
    ..TraitTemplate::new(
        c"mhgu:evade_reload",
        EVADE_RELOAD_SCHEMA,
        evade_reload_instantiate,
    )
};

// ============================================================================
// 3. mhgu:chaotic_affinity
// ============================================================================

static CHAOTIC_CONFIGS: Shared<BTreeMap<InstanceHandle, i32>> = Shared::new(BTreeMap::new());

const CHAOTIC_SCHEMA: &[ParamField] = &[ParamField::optional(
    c"negative_affinity",
    ParamType::Int,
)
.with_int_range(0, 100)
.with_default_int(0)];

unsafe extern "C" fn chaotic_instantiate(
    target: EquipmentTarget,
    raw_params: *const ParamView,
) -> InstanceHandle {
    if target.kind == EquipmentTargetKind::ArmorPart {
        return 0;
    }
    let params = unsafe { &*raw_params };
    let neg = params.get_int(c"negative_affinity").unwrap_or(0) as i32;
    let handle = alloc_handle();
    CHAOTIC_CONFIGS.with(|m| m.insert(handle, neg));
    handle
}

unsafe extern "C" fn chaotic_query(handle: InstanceHandle) -> i32 {
    CHAOTIC_CONFIGS.with(|m| m.get(&handle).copied().unwrap_or(-1))
}

static TPL_CHAOTIC_AFFINITY: TraitTemplate = TraitTemplate {
    query_chaotic_affinity: Some(chaotic_query),
    ..TraitTemplate::new(
        c"mhgu:chaotic_affinity",
        CHAOTIC_SCHEMA,
        chaotic_instantiate,
    )
};

// ============================================================================
// 4. mhgu:deviant_gauge
// ============================================================================

#[derive(Clone, Copy)]
struct DeviantGaugeConfig {
    art_gauge_multiplier: f32,
    alchemy_multiplier: f32,
    mark_named: bool,
}

static DEVIANT_CONFIGS: Shared<BTreeMap<InstanceHandle, DeviantGaugeConfig>> =
    Shared::new(BTreeMap::new());

const DEVIANT_SCHEMA: &[ParamField] = &[
    ParamField::optional(c"art_gauge_multiplier", ParamType::Float)
        .with_float_range(0.1, 10.0)
        .with_default_float(1.2),
    ParamField::optional(c"alchemy_multiplier", ParamType::Float)
        .with_float_range(0.1, 10.0)
        .with_default_float(1.2),
    ParamField::optional(c"mark_named", ParamType::Bool).with_default_bool(true),
];

unsafe extern "C" fn deviant_instantiate(
    _target: EquipmentTarget,
    raw_params: *const ParamView,
) -> InstanceHandle {
    let params = unsafe { &*raw_params };
    let handle = alloc_handle();
    DEVIANT_CONFIGS.with(|m| {
        m.insert(
            handle,
            DeviantGaugeConfig {
                art_gauge_multiplier: params.get_f32(c"art_gauge_multiplier").unwrap_or(1.2),
                alchemy_multiplier: params.get_f32(c"alchemy_multiplier").unwrap_or(1.2),
                mark_named: params.get_bool(c"mark_named").unwrap_or(true),
            },
        );
    });
    handle
}

unsafe extern "C" fn deviant_on_art_gauge(
    handle: InstanceHandle,
    raw_ctx: *mut TraitArtGaugeContext,
) {
    let Some(ctx) = (unsafe { raw_ctx.as_mut() }) else {
        return;
    };
    let Some(cfg) = DEVIANT_CONFIGS.with(|m| m.get(&handle).copied()) else {
        return;
    };
    if ctx.source == ArtGaugeSource::Hit as u8 {
        ctx.multiplier *= cfg.art_gauge_multiplier;
    } else if ctx.source == ArtGaugeSource::Alchemy as u8 && ctx.alchemy_kind < 6 {
        ctx.multiplier *= cfg.alchemy_multiplier;
    }
}

unsafe extern "C" fn deviant_query_named(handle: InstanceHandle) -> bool {
    DEVIANT_CONFIGS.with(|m| m.get(&handle).is_some_and(|c| c.mark_named))
}

static TPL_DEVIANT_GAUGE: TraitTemplate = TraitTemplate {
    on_art_gauge: Some(deviant_on_art_gauge),
    query_named: Some(deviant_query_named),
    ..TraitTemplate::new(c"mhgu:deviant_gauge", DEVIANT_SCHEMA, deviant_instantiate)
};

// ============================================================================
// 5. mhgu:enhanced_close_coating
// ============================================================================

static CLOSE_COATING_CONFIGS: Shared<BTreeMap<InstanceHandle, bool>> =
    Shared::new(BTreeMap::new());

const CLOSE_COATING_SCHEMA: &[ParamField] =
    &[ParamField::optional(c"upgrade_existing_only", ParamType::Bool).with_default_bool(false)];

unsafe extern "C" fn close_coating_instantiate(
    _target: EquipmentTarget,
    raw_params: *const ParamView,
) -> InstanceHandle {
    let params = unsafe { &*raw_params };
    let upgrade_existing_only = params.get_bool(c"upgrade_existing_only").unwrap_or(false);
    let handle = alloc_handle();
    CLOSE_COATING_CONFIGS.with(|m| m.insert(handle, upgrade_existing_only));
    handle
}

unsafe extern "C" fn close_coating_on_stats(
    handle: InstanceHandle,
    raw_ctx: *mut TraitStatsContext,
) {
    let Some(ctx) = (unsafe { raw_ctx.as_mut() }) else {
        return;
    };
    if ctx.weapon_kind != 10 {
        return;
    }
    let Some(upgrade_existing_only) = CLOSE_COATING_CONFIGS.with(|m| m.get(&handle).copied())
    else {
        return;
    };
    if upgrade_existing_only {
        if (ctx.bow_close_coating & 1) != 0 {
            ctx.bow_close_coating |= (ctx.bow_close_coating & 2) + 2;
        }
    } else {
        ctx.bow_close_coating |= 1;
        ctx.bow_close_coating |= (ctx.bow_close_coating & 2) + 2;
    }
}

static TPL_ENHANCED_CLOSE_COATING: TraitTemplate = TraitTemplate {
    on_stats: Some(close_coating_on_stats),
    ..TraitTemplate::new(
        c"mhgu:enhanced_close_coating",
        CLOSE_COATING_SCHEMA,
        close_coating_instantiate,
    )
};

pub(in crate::equipment) fn register_all() {
    for tpl in [
        &TPL_BLADESCALE,
        &TPL_EVADE_RELOAD,
        &TPL_CHAOTIC_AFFINITY,
        &TPL_DEVIANT_GAUGE,
        &TPL_ENHANCED_CLOSE_COATING,
    ] {
        let _ = TRAITS.register_builtin(tpl);
    }
}
