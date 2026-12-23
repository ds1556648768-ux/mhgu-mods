//! Reference plugin demonstrating how an external ARM32 Forge NRO registers
//! custom equipment effects and traits through the equipment manager.

use core::sync::atomic::{AtomicU32, Ordering};
use mhgu_sdk::{
    equipment::effects::{EffectTemplate, PartUpdateContext, part_fx},
    equipment::traits::{
        ArtGaugeSource, TraitArtGaugeContext, TraitCritContext, TraitEvadeContext,
        TraitStatsContext, TraitTemplate, combat_fx,
    },
    equipment::{
        self, EquipmentManager, EquipmentTarget, InstanceHandle, ParamField, ParamType, ParamView,
    },
};

const EXTENDED_WEAPON_ID: u16 = 18;
static CUSTOM_STATE_BITS: AtomicU32 = AtomicU32::new(0);

// ----------------------------------------------------------------------------
// 1. Custom visual/sound effect template (`example:blade_pulse`)
// ----------------------------------------------------------------------------

const PULSE_SCHEMA: &[ParamField] = &[
    ParamField::required(c"group", ParamType::Int).with_int_range(0, 255),
    ParamField::optional(c"cue_id", ParamType::Int)
        .with_int_range(0, 255)
        .with_default_int(10),
];

extern "C" fn custom_weapon_states(_actor: u32) -> u32 {
    CUSTOM_STATE_BITS.load(Ordering::Relaxed)
}

unsafe extern "C" fn pulse_instantiate(
    _target: EquipmentTarget,
    raw_params: *const ParamView,
) -> InstanceHandle {
    let params = unsafe { &*raw_params };
    let Some(group) = params.get_int(c"group") else {
        return 0;
    };
    let cue = params.get_int(c"cue_id").unwrap_or(10);
    // Pack two small ints directly into the opaque non-zero handle.
    ((cue as usize) << 8) | (group as usize) | 0x1_0000
}

unsafe extern "C" fn pulse_on_update(handle: InstanceHandle, raw_ctx: *const PartUpdateContext) {
    let ctx = unsafe { &*raw_ctx };
    let group = (handle & 0xFF) as u8;
    let cue = ((handle >> 8) & 0xFF) as u32;
    let active = ctx.state_active(1) && (ctx.custom_states & 1) != 0;
    unsafe {
        part_fx::set_draw_group(ctx.part, group, active);
        if active && ctx.state_entered(1) {
            part_fx::play_native_weapon_se(ctx.actor, 2, cue, 0);
        }
    }
}

static TPL_BLADE_PULSE: EffectTemplate = {
    let mut tpl = EffectTemplate::new(c"example:blade_pulse", PULSE_SCHEMA, pulse_instantiate);
    tpl.on_part_update = Some(pulse_on_update);
    tpl
};

// ----------------------------------------------------------------------------
// 2. Custom combat/stat trait template (`example:frenzy_guard`)
// ----------------------------------------------------------------------------

const FRENZY_SCHEMA: &[ParamField] = &[
    ParamField::required(c"bonus_attack", ParamType::Int).with_int_range(1, 200),
    ParamField::optional(c"crit_multiplier", ParamType::Float)
        .with_float_range(1.0, 2.5)
        .with_default_float(1.35),
];

unsafe extern "C" fn frenzy_instantiate(
    _target: EquipmentTarget,
    raw_params: *const ParamView,
) -> InstanceHandle {
    let params = unsafe { &*raw_params };
    let Some(atk) = params.get_int(c"bonus_attack") else {
        return 0;
    };
    let crit_scaled = (params.get_f32(c"crit_multiplier").unwrap_or(1.35) * 100.0) as usize;
    ((crit_scaled & 0xFFFF) << 12) | ((atk as usize) & 0xFFF)
}

unsafe extern "C" fn frenzy_on_evade(handle: InstanceHandle, raw_ctx: *mut TraitEvadeContext) {
    let ctx = unsafe { &mut *raw_ctx };
    if ctx.drawn && handle != 0 && !unsafe { combat_fx::has_skill(ctx.player, 95) } {
        // Restore 3 sharpness without blocking GU's native skill handler.
        ctx.restore_sharpness = ctx.restore_sharpness.saturating_add(3);
        ctx.handled_native = false;
    }
}

unsafe extern "C" fn frenzy_on_art_gauge(
    _handle: InstanceHandle,
    raw_ctx: *mut TraitArtGaugeContext,
) {
    let ctx = unsafe { &mut *raw_ctx };
    if ctx.source == ArtGaugeSource::Hit as u8 {
        ctx.multiplier *= 1.1;
        ctx.flat_bonus += 5;
    }
}

unsafe extern "C" fn frenzy_on_crit_roll(handle: InstanceHandle, raw_ctx: *mut TraitCritContext) {
    let ctx = unsafe { &mut *raw_ctx };
    if ctx.crit_result == 2 {
        ctx.crit_multiplier = ((handle >> 12) & 0xFFFF) as f32 / 100.0;
    }
}

unsafe extern "C" fn frenzy_on_stats(handle: InstanceHandle, raw_ctx: *mut TraitStatsContext) {
    let ctx = unsafe { &mut *raw_ctx };
    ctx.attack = ctx.attack.saturating_add((handle & 0xFFF) as i16);
}

static TPL_FRENZY_GUARD: TraitTemplate = {
    let mut tpl = TraitTemplate::new(c"example:frenzy_guard", FRENZY_SCHEMA, frenzy_instantiate);
    tpl.on_evade = Some(frenzy_on_evade);
    tpl.on_art_gauge = Some(frenzy_on_art_gauge);
    tpl.on_crit_roll = Some(frenzy_on_crit_roll);
    tpl.on_stats = Some(frenzy_on_stats);
    tpl
};

pub fn init_custom_plugin() {
    equipment::when_ready(register);
}

extern "C" fn register() {
    let Some(manager) = EquipmentManager::current() else {
        return;
    };
    let effects = manager.effects();
    let _ = effects.register_template(&TPL_BLADE_PULSE);
    let _ = effects.bind_state_provider(EXTENDED_WEAPON_ID, custom_weapon_states);
    let _ = manager.traits().register_template(&TPL_FRENZY_GUARD);
}
