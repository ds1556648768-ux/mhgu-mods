//! Runtime service (`mhgu::EquipmentTraitV1`), preset resolution, actual-equipment
//! resolution (never transmog), and lazy combat/stat hooks for newly added equipment.

use super::builtin;
use crate::equipment::effects::schema::{
    ParsedEffectBinding, ParsedEffectRef, PresetStore, StoredPreset, validate_and_compile_params,
};
use alloc::{collections::BTreeMap, string::String, vec::Vec};
use core::ffi::{CStr, c_char};
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use mhgu_sdk::{
    armor::{ArmorPart, NATIVE_ARMOR_SERIES_COUNT},
    equipment_trait::{
        ArtGaugeSource, EquipmentTarget, EquipmentTargetKind, InstanceHandle, ServiceV1,
        TemplateId, TraitArtGaugeContext, TraitCritContext, TraitEvadeContext, TraitStatsContext,
        TraitTemplate, combat_fx, publish,
    },
    service::on_game_thread,
    sync::Shared,
    weapon::{EquipmentId, WeaponKind, native::is_valid_extended_index},
};

const fn placeholder_target() -> EquipmentTarget {
    EquipmentTarget::native_weapon(WeaponKind::from_gu(0).unwrap(), 0, 0)
}

#[derive(Clone, Copy)]
struct TemplateEntry {
    id: TemplateId,
    descriptor: &'static TraitTemplate,
}

#[derive(Default)]
struct TemplateStore {
    by_name: BTreeMap<String, TemplateEntry>,
    by_id: Vec<&'static TraitTemplate>,
}

#[derive(Clone, Copy)]
struct BoundInstance {
    target: EquipmentTarget,
    template_id: TemplateId,
    descriptor: &'static TraitTemplate,
    handle: InstanceHandle,
    profile: u32,
}

#[derive(Default)]
struct TraitState {
    templates: TemplateStore,
    presets: PresetStore,
    pending: Vec<(EquipmentTarget, ParsedEffectBinding)>,
    instances: Vec<BoundInstance>,
    by_target: BTreeMap<(u8, u8, u16), Vec<usize>>,
}

static STATE: Shared<TraitState> = Shared::new(TraitState {
    templates: TemplateStore {
        by_name: BTreeMap::new(),
        by_id: Vec::new(),
    },
    presets: PresetStore::new(),
    pending: Vec::new(),
    instances: Vec::new(),
    by_target: BTreeMap::new(),
});

static INSTALLED: AtomicBool = AtomicBool::new(false);
static HAS_BINDINGS: AtomicBool = AtomicBool::new(false);
static HAS_EVADE_HOOKS: AtomicBool = AtomicBool::new(false);
static HAS_ART_GAUGE_HOOKS: AtomicBool = AtomicBool::new(false);
static HAS_STATS_HOOKS: AtomicBool = AtomicBool::new(false);
static HAS_CHAOTIC_HOOKS: AtomicBool = AtomicBool::new(false);
static HAS_NAMED_HOOKS: AtomicBool = AtomicBool::new(false);
static HAS_CRIT_HOOKS: AtomicBool = AtomicBool::new(false);

static IN_HIT_ART_GAUGE_PLAYER: AtomicU32 = AtomicU32::new(0);
static SUPPRESS_TRAIT_NAMED_PLAYER: AtomicU32 = AtomicU32::new(0);
static IN_ART_GAUGE_DISPATCH: AtomicU32 = AtomicU32::new(0);

unsafe fn read<T: Copy>(addr: u32) -> T {
    unsafe { (addr as *const T).read_unaligned() }
}

unsafe fn write<T>(addr: u32, value: T) {
    unsafe { (addr as *mut T).write_unaligned(value) }
}

macro_rules! gu {
    ($off:expr, $($arg:expr),+) => {{
        let f: unsafe extern "C" fn($(gu!(@word $arg)),+) -> u32 =
            core::mem::transmute(forge::mem::text_addr() + $off);
        f($($arg),+)
    }};
    (@word $arg:expr) => {u32};
}

enum TargetReadiness {
    Rejected(i32),
    Wait,
    Ready(EquipmentTarget),
}

fn check_target(mut target: EquipmentTarget) -> TargetReadiness {
    match target.kind {
        EquipmentTargetKind::NativeWeapon => {
            let kind = target.sub_kind;
            if WeaponKind::from_gu(kind).is_none_or(|wk| !is_valid_extended_index(wk, target.id)) {
                return TargetReadiness::Rejected(2);
            }
            if let Some(model_id) = crate::equipment::is_registered_native_weapon(kind, target.id) {
                target.model_id = model_id;
                TargetReadiness::Ready(target)
            } else if crate::equipment::native_weapon_table_loaded(kind) {
                TargetReadiness::Rejected(2)
            } else if crate::equipment::has_pending_native_weapon(kind, target.id) {
                TargetReadiness::Wait
            } else {
                TargetReadiness::Rejected(3)
            }
        }
        EquipmentTargetKind::ArmorPart => {
            if u32::from(target.id) < NATIVE_ARMOR_SERIES_COUNT {
                return TargetReadiness::Rejected(2);
            }
            if target.sub_kind != 0xFF && target.sub_kind > 4 {
                return TargetReadiness::Rejected(2);
            }
            if let Some(model_id) =
                crate::equipment::is_registered_armor_series(u32::from(target.id))
            {
                target.model_id = model_id;
                TargetReadiness::Ready(target)
            } else if crate::equipment::armor_table_loaded() {
                TargetReadiness::Rejected(3)
            } else if crate::equipment::has_pending_armor_series(u32::from(target.id)) {
                TargetReadiness::Wait
            } else {
                TargetReadiness::Rejected(3)
            }
        }
        EquipmentTargetKind::ExtendedWeapon => {
            if EquipmentId::new(target.id).is_none() {
                return TargetReadiness::Rejected(2);
            }
            if crate::weapon::inventory::is_equipment_registered(target.id) {
                TargetReadiness::Ready(target)
            } else {
                TargetReadiness::Rejected(3)
            }
        }
    }
}

fn validate_template_descriptor(
    descriptor: &TraitTemplate,
    allow_builtin: bool,
) -> Result<&'static str, i32> {
    if descriptor.name.is_null() {
        return Err(2);
    }
    let name = unsafe { CStr::from_ptr(descriptor.name) }
        .to_str()
        .map_err(|_| 2)?;
    if name.is_empty() || name.len() >= 128 {
        return Err(2);
    }
    if !allow_builtin && name.starts_with("mhgu:") {
        return Err(2);
    }
    if descriptor.schema_len > 0 && descriptor.schema.is_null() {
        return Err(2);
    }
    let schema = if descriptor.schema_len == 0 {
        &[]
    } else {
        unsafe { core::slice::from_raw_parts(descriptor.schema, descriptor.schema_len) }
    };
    let mut seen: Vec<&str> = Vec::with_capacity(schema.len());
    for field in schema {
        if field.name.is_null() {
            return Err(2);
        }
        let fname = unsafe { CStr::from_ptr(field.name) }
            .to_str()
            .map_err(|_| 2)?;
        if fname.is_empty() || seen.contains(&fname) {
            return Err(2);
        }
        if field.has_min && field.has_max {
            match field.ty {
                mhgu_sdk::equipment_trait::ParamType::Int if field.min_i64 > field.max_i64 => {
                    return Err(2);
                }
                mhgu_sdk::equipment_trait::ParamType::Float
                    if !field.min_f32.is_finite()
                        || !field.max_f32.is_finite()
                        || field.min_f32 > field.max_f32 =>
                {
                    return Err(2);
                }
                _ => {}
            }
        }
        seen.push(fname);
    }
    Ok(name)
}

fn register_template_inner(
    descriptor: &'static TraitTemplate,
    allow_builtin: bool,
) -> Result<u32, i32> {
    let name = validate_template_descriptor(descriptor, allow_builtin)?;
    STATE.with(|s| {
        if s.templates.by_name.contains_key(name) {
            return Err(1);
        }
        let raw_id = (s.templates.by_id.len() + 1) as u32;
        let id = TemplateId::new(raw_id).ok_or(2)?;
        s.templates.by_id.push(descriptor);
        s.templates
            .by_name
            .insert(String::from(name), TemplateEntry { id, descriptor });
        Ok(raw_id)
    })
}

pub(super) fn register_builtin_template(descriptor: &'static TraitTemplate) -> Result<u32, i32> {
    register_template_inner(descriptor, true)
}

enum InstantiateOutcome {
    Deferred,
    Installed(BoundInstance),
    Failed(String),
}

fn try_instantiate_one(
    target: EquipmentTarget,
    binding: &ParsedEffectBinding,
) -> InstantiateOutcome {
    let canonical_target = match check_target(target) {
        TargetReadiness::Ready(t) => t,
        TargetReadiness::Wait => return InstantiateOutcome::Deferred,
        TargetReadiness::Rejected(_) => {
            return InstantiateOutcome::Failed(String::from(
                "Trait target is not a registered newly added equipment entry",
            ));
        }
    };

    let resolved = STATE.with(|s| {
        let resolved_preset = s
            .presets
            .resolve_with_templates(binding, |name| s.templates.by_name.contains_key(name))?;
        let Some((template_name, merged)) = resolved_preset else {
            return Ok(None);
        };
        let Some(entry) = s.templates.by_name.get(&template_name).copied() else {
            return Ok(None);
        };
        Ok(Some((entry, merged)))
    });

    let (tpl_entry, merged) = match resolved {
        Ok(Some(pair)) => pair,
        Ok(None) => return InstantiateOutcome::Deferred,
        Err(err) => return InstantiateOutcome::Failed(err),
    };

    let descriptor = tpl_entry.descriptor;
    let schema = if descriptor.schema_len == 0 {
        &[]
    } else {
        unsafe { core::slice::from_raw_parts(descriptor.schema, descriptor.schema_len) }
    };
    let compiled = match validate_and_compile_params(
        schema,
        descriptor.allow_unknown_fields,
        &merged,
    ) {
        Ok(c) => c,
        Err(err) => return InstantiateOutcome::Failed(err),
    };
    let view = compiled.as_param_view();
    let handle = unsafe { (descriptor.instantiate)(canonical_target, &view) };
    if handle == 0 {
        return InstantiateOutcome::Failed(String::from("Trait template rejected parameters"));
    }
    InstantiateOutcome::Installed(BoundInstance {
        target: canonical_target,
        template_id: tpl_entry.id,
        descriptor,
        handle,
        // Include the resolved template and parameters, never plugin-local IDs or addresses.
        profile: if canonical_target.kind == EquipmentTargetKind::ExtendedWeapon {
            let name = unsafe { CStr::from_ptr(descriptor.name) }.to_bytes_with_nul();
            let params = serde_json::to_vec(&merged).unwrap_or_default();
            name.iter().chain(&params).fold(0, |h, &v| crate::equipment::wide::mix(h, u32::from(v)))
        } else { 0 },
    })
}

pub(crate) fn weapon_profile(id: EquipmentId, expected: usize, hash: u32) -> Option<u32> {
    let target = EquipmentTarget::extended_weapon(id);
    STATE.with(|s| {
        let entries = s.by_target.get(&target.key()).map_or(&[][..], Vec::as_slice);
        if entries.len() < expected || s.pending.iter().any(|(t, _)| t.key() == target.key()) {
            return None;
        }
        Some(entries.iter().fold(hash, |h, &i| crate::equipment::wide::mix(h, s.instances[i].profile)))
    })
}

fn commit_instance(inst: BoundInstance) {
    let needs_evade = inst.descriptor.on_evade.is_some();
    let needs_art = inst.descriptor.on_art_gauge.is_some();
    let needs_stats = inst.descriptor.on_stats.is_some();
    let needs_chaotic = inst.descriptor.query_chaotic_affinity.is_some();
    let needs_named = inst.descriptor.query_named.is_some();
    let needs_crit = inst.descriptor.on_crit_roll.is_some();

    let mut set_native_chaotic: Option<(u8, u16)> = None;
    if let Some(q) = inst.descriptor.query_chaotic_affinity
        && inst.target.kind == EquipmentTargetKind::NativeWeapon
        && unsafe { q(inst.handle) } >= 0
    {
        set_native_chaotic = Some((inst.target.sub_kind, inst.target.id));
    }

    STATE.with(|s| {
        let idx = s.instances.len();
        s.instances.push(inst);
        s.by_target.entry(inst.target.key()).or_default().push(idx);
    });
    HAS_BINDINGS.store(true, Ordering::Release);

    if let Some((kind, idx)) = set_native_chaotic {
        crate::equipment::set_native_weapon_special_skill(kind, idx, 3);
    }

    let base = forge::mem::text_addr();
    if needs_evade && !HAS_EVADE_HOOKS.swap(true, Ordering::AcqRel) {
        forge::install_hook!(base, on_evade_hook);
    }
    if needs_art && !HAS_ART_GAUGE_HOOKS.swap(true, Ordering::AcqRel) {
        forge::install_hook!(base, on_hit_art_gauge_hook);
        forge::install_hook!(base, on_add_art_gauge_hook);
        forge::install_hook!(base, on_alchemy_art_gauge_hook);
    }
    if needs_stats && !HAS_STATS_HOOKS.swap(true, Ordering::AcqRel) {
        forge::install_hook!(base, on_stats_hook);
    }
    if needs_chaotic {
        HAS_CHAOTIC_HOOKS.store(true, Ordering::Release);
        static CHAOTIC_INSTALLED: AtomicBool = AtomicBool::new(false);
        if !CHAOTIC_INSTALLED.swap(true, Ordering::AcqRel) {
            forge::install_hook!(base, query_chaotic_neg_hook);
        }
    }
    if needs_named && !HAS_NAMED_HOOKS.swap(true, Ordering::AcqRel) {
        forge::install_hook!(base, query_named_hook);
    }
    if needs_crit {
        HAS_CRIT_HOOKS.store(true, Ordering::Release);
    }
}

pub(crate) fn register_preset(name: String, preset: StoredPreset) {
    let result = STATE.with(|s| s.presets.insert(name.clone(), preset));
    if let Err(err) = result {
        forge::log::prelude::warn!("Ignoring duplicate trait preset {name:?}: {err}");
    }
}

pub(crate) fn queue_binding(target: EquipmentTarget, binding: ParsedEffectBinding) {
    STATE.with(|s| s.pending.push((target, binding)));
}

pub(crate) fn flush_pending() {
    let items = STATE.with(|s| core::mem::take(&mut s.pending));
    if items.is_empty() {
        return;
    }
    let mut deferred = Vec::new();
    for (target, binding) in items {
        match try_instantiate_one(target, &binding) {
            InstantiateOutcome::Installed(inst) => commit_instance(inst),
            InstantiateOutcome::Deferred => deferred.push((target, binding)),
            InstantiateOutcome::Failed(reason) => {
                forge::log::prelude::warn!(
                    "Dropping invalid equipment trait binding for target {:?} ({}:{}): {reason}",
                    target.kind,
                    target.sub_kind,
                    target.id
                );
            }
        }
    }
    if !deferred.is_empty() {
        STATE.with(|s| {
            let newer = core::mem::take(&mut s.pending);
            s.pending = deferred;
            s.pending.extend(newer);
        });
    }
}

// ============================================================================
// Actual Equipment Target Resolution (NEVER transmog)
// ============================================================================

unsafe fn weapon_target_for_actor(actor: u32) -> Option<EquipmentTarget> {
    if actor == 0 {
        return None;
    }
    if let Some((raw_id, _)) = unsafe { crate::weapon::model::active_extended_equipment(actor) }
        && let Some(eid) = EquipmentId::new(raw_id)
    {
        return Some(EquipmentTarget::extended_weapon(eid));
    }
    let prowler = unsafe { read::<u8>(actor + 5068) } & 8 != 0;
    if prowler {
        return None;
    }
    let equip = unsafe { read::<u32>(actor + 5060) };
    if equip == 0 {
        return None;
    }
    unsafe { resolve_record_target(equip + 24) }
}

unsafe fn resolve_record_target(record: u32) -> Option<EquipmentTarget> {
    if record == 0 {
        return None;
    }
    if let Some((eid, _)) = unsafe { crate::weapon::records::extended_equipment_info(record) } {
        return Some(EquipmentTarget::extended_weapon(eid));
    }
    let cat = (unsafe { read::<u16>(record + 4) } & 0x1F) as u8;
    let raw_id = unsafe { read::<u16>(record + 6) };
    if (7..=21).contains(&cat) {
        let kind = cat - 7;
        let wk = WeaponKind::from_gu(kind)?;
        let model_id = crate::equipment::is_registered_native_weapon(kind, raw_id)?;
        return Some(EquipmentTarget::native_weapon(wk, raw_id, model_id));
    }
    if (1..=5).contains(&cat) {
        let part = ArmorPart::from_table_index(usize::from(cat - 1))?;
        let model_id = crate::equipment::is_registered_armor_series(u32::from(raw_id))?;
        return Some(EquipmentTarget::armor_part(raw_id, Some(part), model_id));
    }
    None
}

unsafe fn collect_targets_from_records(
    weapon_target: Option<EquipmentTarget>,
    first_armor_record: u32,
) -> Vec<(u8, u8, u16)> {
    let mut keys = Vec::with_capacity(11);
    if let Some(wt) = weapon_target {
        keys.push(wt.key());
    }
    if first_armor_record != 0 {
        let mut seen_series = Vec::with_capacity(5);
        for part in ArmorPart::ALL {
            let rec = first_armor_record + 44 * (part.table_index() as u32);
            // Use `record + 6` (actual equipped armor series), NEVER `record + 8` (transmog).
            let series = unsafe { read::<u16>(rec + 6) };
            if crate::equipment::is_registered_armor_series(u32::from(series)).is_some() {
                keys.push((EquipmentTargetKind::ArmorPart as u8, part as u8, series));
                if !seen_series.contains(&series) {
                    seen_series.push(series);
                    keys.push((EquipmentTargetKind::ArmorPart as u8, 0xFF, series));
                }
            }
        }
    }
    keys
}

unsafe fn collect_actor_trait_indices(actor: u32) -> Vec<usize> {
    if actor == 0 || !HAS_BINDINGS.load(Ordering::Acquire) {
        return Vec::new();
    }
    let prowler = unsafe { read::<u8>(actor + 5068) } & 8 != 0;
    if prowler {
        return Vec::new();
    }
    let weapon_target = unsafe { weapon_target_for_actor(actor) };
    let equip = unsafe { read::<u32>(actor + 5060) };
    let first_armor = if equip != 0 { equip + 24 + 44 } else { 0 };
    let keys = unsafe { collect_targets_from_records(weapon_target, first_armor) };
    collect_indices_for_keys(&keys)
}

unsafe fn collect_calc_trait_indices(calc: u32) -> Vec<usize> {
    if calc == 0 || !HAS_BINDINGS.load(Ordering::Acquire) {
        return Vec::new();
    }
    if unsafe { read::<u32>(calc + 328) } == 15 {
        return Vec::new();
    }
    let weapon_target = unsafe { resolve_record_target(calc + 20) };
    let first_armor = calc + 20 + 44;
    let keys = unsafe { collect_targets_from_records(weapon_target, first_armor) };
    collect_indices_for_keys(&keys)
}

fn collect_indices_for_keys(keys: &[(u8, u8, u16)]) -> Vec<usize> {
    if keys.is_empty() {
        return Vec::new();
    }
    STATE.with(|s| {
        let mut out = Vec::new();
        for key in keys {
            if let Some(indices) = s.by_target.get(key) {
                for &idx in indices {
                    if !out.contains(&idx) {
                        out.push(idx);
                    }
                }
            }
        }
        out
    })
}

fn collect_indices_for_record(record: u32) -> Vec<usize> {
    let Some(target) = (unsafe { resolve_record_target(record) }) else {
        return Vec::new();
    };
    let mut keys = Vec::with_capacity(2);
    keys.push(target.key());
    if target.kind == EquipmentTargetKind::ArmorPart && target.sub_kind <= 4 {
        keys.push((target.kind as u8, 0xFF, target.id));
    }
    collect_indices_for_keys(&keys)
}

// ============================================================================
// Lazy Combat / Stat Hooks
// ============================================================================

#[forge::hook(offset = 0x2DF9D0)]
unsafe fn on_evade_hook(player: u32, evade_type: u32) -> u32 {
    if !HAS_EVADE_HOOKS.load(Ordering::Acquire) || player == 0 {
        return original!(player, evade_type);
    }
    let indices = unsafe { collect_actor_trait_indices(player) };
    let cbs: Vec<_> = STATE.with(|s| {
        indices
            .iter()
            .filter_map(|&idx| {
                let inst = s.instances.get(idx)?;
                inst.descriptor
                    .on_evade
                    .map(|cb| (cb, inst.handle, inst.target))
            })
            .collect()
    });
    if cbs.is_empty() {
        return original!(player, evade_type);
    }

    if unsafe { gu!(0x27BCD0, player) } != 1 {
        return original!(player, evade_type);
    }
    let vt = unsafe { read::<u32>(player) };
    let drawn = if vt != 0 {
        let fn_ptr = unsafe { read::<u32>(vt + 376) };
        if fn_ptr != 0 {
            let get_drawn: unsafe extern "C" fn(u32) -> u32 =
                unsafe { core::mem::transmute(fn_ptr) };
            unsafe { get_drawn(player) == 1 }
        } else {
            false
        }
    } else {
        false
    };

    let equip = unsafe { read::<u32>(player + 5060) };
    let raw_kind = if equip != 0 {
        unsafe { read::<u8>(equip + 1236) }
    } else {
        0
    };
    let effective_kind = if let Some((eid, _)) =
        unsafe { crate::weapon::model::active_extended_equipment(player) }
    {
        if crate::weapon::inventory::is_ranged_equipment(eid) == Some(false)
            && matches!(raw_kind, 4..=6 | 10)
        {
            0
        } else {
            raw_kind
        }
    } else if equip != 0
        && let Some((_, ranged)) =
            unsafe { crate::weapon::records::extended_equipment_info(equip + 24) }
        && !ranged
        && matches!(raw_kind, 4..=6 | 10)
    {
        0
    } else {
        raw_kind
    };

    let mut ctx = TraitEvadeContext {
        player,
        target: placeholder_target(),
        weapon_kind: effective_kind,
        evade_type: evade_type as u8,
        drawn,
        has_bladescale_skill: unsafe {
            combat_fx::has_skill(player, 95) || combat_fx::has_skill(player, 297)
        },
        sharpness: unsafe { read::<i32>(player + 2525 * 4) },
        max_sharpness: unsafe { read::<i32>(player + 2526 * 4) },
        restore_sharpness: 0,
        reload_ammo: 0,
        bladescale_sound_id: 0,
        reload_sound_mode: 0,
        handled_native: false,
    };

    for (cb, handle, target) in cbs {
        ctx.target = target;
        unsafe { cb(handle, &mut ctx) };
    }

    if ctx.restore_sharpness > 0 {
        unsafe { combat_fx::restore_sharpness(player, ctx.restore_sharpness) };
        if ctx.bladescale_sound_id != 0 {
            unsafe { combat_fx::play_bladescale_se(player, ctx.bladescale_sound_id) };
        }
    }
    if ctx.reload_ammo > 0 {
        let reloaded = unsafe { combat_fx::reload_bowgun_ammo(player, ctx.reload_ammo as u32) };
        if reloaded && ctx.reload_sound_mode != 0 {
            unsafe { combat_fx::play_reload_feedback(player, ctx.reload_sound_mode) };
        }
    }

    if ctx.handled_native {
        0
    } else {
        original!(player, evade_type)
    }
}

fn dispatch_art_gauge(
    player: u32,
    source: ArtGaugeSource,
    alchemy_kind: u8,
    base_amount: i32,
) -> i32 {
    if !HAS_ART_GAUGE_HOOKS.load(Ordering::Acquire)
        || player == 0
        || IN_ART_GAUGE_DISPATCH.load(Ordering::Acquire) == player
    {
        return base_amount;
    }
    let indices = unsafe { collect_actor_trait_indices(player) };
    let cbs: Vec<_> = STATE.with(|s| {
        indices
            .iter()
            .filter_map(|&idx| {
                let inst = s.instances.get(idx)?;
                inst.descriptor
                    .on_art_gauge
                    .map(|cb| (cb, inst.handle, inst.target))
            })
            .collect()
    });
    if cbs.is_empty() {
        return base_amount;
    }

    let mut ctx = TraitArtGaugeContext {
        player,
        target: placeholder_target(),
        source: source as u8,
        alchemy_kind,
        _pad: [0; 2],
        base_amount,
        multiplier: 1.0,
        flat_bonus: 0,
    };
    let prev = IN_ART_GAUGE_DISPATCH.swap(player, Ordering::AcqRel);
    for (cb, handle, target) in cbs {
        ctx.target = target;
        unsafe { cb(handle, &mut ctx) };
    }
    IN_ART_GAUGE_DISPATCH.store(prev, Ordering::Release);

    (((base_amount as f32) * ctx.multiplier) as i32)
        .saturating_add(ctx.flat_bonus)
        .max(0)
}

#[forge::hook(offset = 0x1722C0)]
unsafe fn on_hit_art_gauge_hook(a1: u32, a2: u32, a3: u32, a4: u32, player: u32) -> u32 {
    if !HAS_ART_GAUGE_HOOKS.load(Ordering::Acquire) || player == 0 {
        return original!(a1, a2, a3, a4, player);
    }
    let prev_hit = IN_HIT_ART_GAUGE_PLAYER.swap(player, Ordering::AcqRel);
    let prev_sup = SUPPRESS_TRAIT_NAMED_PLAYER.swap(player, Ordering::AcqRel);
    let ret = original!(a1, a2, a3, a4, player);
    IN_HIT_ART_GAUGE_PLAYER.store(prev_hit, Ordering::Release);
    SUPPRESS_TRAIT_NAMED_PLAYER.store(prev_sup, Ordering::Release);
    ret
}

#[forge::hook(offset = 0x2A2720)]
unsafe fn on_add_art_gauge_hook(player: u32, amount: i32) -> u32 {
    let source = if IN_HIT_ART_GAUGE_PLAYER.load(Ordering::Acquire) == player && player != 0 {
        ArtGaugeSource::Hit
    } else {
        ArtGaugeSource::Other
    };
    let scaled = dispatch_art_gauge(player, source, 0, amount);
    original!(player, scaled)
}

#[forge::hook(offset = 0x11E3690)]
unsafe fn on_alchemy_art_gauge_hook(player: u32, amount: i32, kind: u32) -> u32 {
    if !HAS_ART_GAUGE_HOOKS.load(Ordering::Acquire) || player == 0 || kind >= 6 {
        return original!(player, amount, kind);
    }
    let prev_sup = SUPPRESS_TRAIT_NAMED_PLAYER.swap(player, Ordering::AcqRel);
    let scaled = dispatch_art_gauge(player, ArtGaugeSource::Alchemy, kind as u8, amount);
    let ret = original!(player, scaled, kind);
    SUPPRESS_TRAIT_NAMED_PLAYER.store(prev_sup, Ordering::Release);
    ret
}

#[forge::hook(offset = 0xDBB98)]
unsafe fn query_named_hook(record: u32) -> u32 {
    if HAS_NAMED_HOOKS.load(Ordering::Acquire) && record != 0 {
        let sup_player = SUPPRESS_TRAIT_NAMED_PLAYER.load(Ordering::Acquire);
        let suppressed = sup_player != 0
            && unsafe { read::<u32>(sup_player + 5060) }.checked_add(24) == Some(record);
        if !suppressed {
            let indices = collect_indices_for_record(record);
            let active = STATE.with(|s| {
                indices.iter().any(|&idx| {
                    s.instances.get(idx).is_some_and(|inst| {
                        inst.descriptor
                            .query_named
                            .is_some_and(|cb| unsafe { cb(inst.handle) })
                    })
                })
            });
            if active {
                return 1;
            }
        }
    }
    original!(record)
}

#[forge::hook(offset = 0xDE21C)]
unsafe fn query_chaotic_neg_hook(record: u32) -> u32 {
    if HAS_CHAOTIC_HOOKS.load(Ordering::Acquire) && record != 0 {
        let indices = collect_indices_for_record(record);
        let custom = STATE.with(|s| {
            for &idx in &indices {
                if let Some(inst) = s.instances.get(idx)
                    && let Some(cb) = inst.descriptor.query_chaotic_affinity
                {
                    let val = unsafe { cb(inst.handle) };
                    if val > 0 {
                        return Some(val as u32);
                    }
                }
            }
            None
        });
        if let Some(v) = custom {
            return v;
        }
    }
    original!(record)
}

pub(crate) fn has_chaotic_affinity(record: u32) -> bool {
    if !HAS_CHAOTIC_HOOKS.load(Ordering::Acquire) || record == 0 {
        return false;
    }
    let indices = collect_indices_for_record(record);
    STATE.with(|s| {
        indices.iter().any(|&idx| {
            s.instances.get(idx).is_some_and(|inst| {
                inst.descriptor
                    .query_chaotic_affinity
                    .is_some_and(|cb| unsafe { cb(inst.handle) } >= 0)
            })
        })
    })
}

pub(crate) unsafe fn on_crit_roll(
    actor: u32,
    monster: u32,
    hit_data: u32,
    part_data: u32,
    affinity_ptr: *mut f32,
    out_ret: &mut u32,
) {
    if !HAS_CRIT_HOOKS.load(Ordering::Acquire)
        || actor == 0
        || hit_data == 0
        || affinity_ptr.is_null()
    {
        return;
    }
    let indices = unsafe { collect_actor_trait_indices(actor) };
    let cbs: Vec<_> = STATE.with(|s| {
        indices
            .iter()
            .filter_map(|&idx| {
                let inst = s.instances.get(idx)?;
                inst.descriptor
                    .on_crit_roll
                    .map(|cb| (cb, inst.handle, inst.target))
            })
            .collect()
    });
    if cbs.is_empty() {
        return;
    }

    let orig_crit_result = unsafe { read::<u8>(hit_data + 84) };
    let orig_mult = unsafe { affinity_ptr.read() };
    let mut ctx = TraitCritContext {
        player: actor,
        monster,
        hit_data,
        part_data,
        target: placeholder_target(),
        affinity: unsafe { read::<i16>(hit_data + 144) },
        roll: (unsafe { read::<u16>(hit_data + 146) } % 100) as u8,
        crit_result: orig_crit_result,
        crit_multiplier: orig_mult,
    };

    for (cb, handle, target) in cbs {
        ctx.target = target;
        unsafe { cb(handle, &mut ctx) };
    }

    if ctx.crit_result != orig_crit_result {
        unsafe { write::<u8>(hit_data + 84, ctx.crit_result) };
        *out_ret = u32::from(ctx.crit_result);
    }
    if ctx.crit_multiplier != orig_mult {
        unsafe { affinity_ptr.write(ctx.crit_multiplier) };
    }
}

fn color_flag(cur: i16, base: i16) -> u32 {
    if cur > base {
        1
    } else if cur < base {
        2
    } else {
        0
    }
}

#[forge::hook(offset = 0xE1FE4)]
unsafe fn on_stats_hook(calc: u32, player: u32, a3: u32, a4: u32, a5: u32) -> u32 {
    let ret = original!(calc, player, a3, a4, a5);
    if !HAS_STATS_HOOKS.load(Ordering::Acquire) || calc == 0 {
        return ret;
    }
    let indices = unsafe { collect_calc_trait_indices(calc) };
    let cbs: Vec<_> = STATE.with(|s| {
        indices
            .iter()
            .filter_map(|&idx| {
                let inst = s.instances.get(idx)?;
                inst.descriptor
                    .on_stats
                    .map(|cb| (cb, inst.handle, inst.target))
            })
            .collect()
    });
    if cbs.is_empty() {
        return ret;
    }

    let raw_kind = unsafe { read::<u32>(calc + 328) } as u8;
    let effective_kind = if let Some((_, ranged)) =
        unsafe { crate::weapon::records::extended_equipment_info(calc + 20) }
        && !ranged
        && matches!(raw_kind, 4..=6 | 10)
    {
        0
    } else {
        raw_kind
    };

    let orig_bow_coating = unsafe { read::<u16>(calc + 1148) };
    let orig_atk = unsafe { read::<i16>(calc + 826) };
    let orig_aff = unsafe { read::<i16>(calc + 828) };
    let orig_el1 = unsafe { read::<i16>(calc + 834) };
    let orig_el2 = unsafe { read::<i16>(calc + 836) };
    let orig_def = unsafe { read::<i16>(calc + 838) };
    let orig_res = [
        unsafe { read::<i16>(calc + 840) },
        unsafe { read::<i16>(calc + 842) },
        unsafe { read::<i16>(calc + 844) },
        unsafe { read::<i16>(calc + 846) },
        unsafe { read::<i16>(calc + 848) },
    ];

    let mut ctx = TraitStatsContext {
        equip_calc: calc,
        player,
        target: placeholder_target(),
        weapon_kind: effective_kind,
        _pad: 0,
        bow_close_coating: orig_bow_coating,
        attack: orig_atk,
        affinity: orig_aff,
        element_1: orig_el1,
        element_2: orig_el2,
        defense: orig_def,
        resistances: orig_res,
    };

    for (cb, handle, target) in cbs {
        ctx.target = target;
        unsafe { cb(handle, &mut ctx) };
    }

    if ctx.bow_close_coating != orig_bow_coating {
        unsafe { write::<u16>(calc + 1148, ctx.bow_close_coating) };
    }
    if ctx.attack != orig_atk {
        let clamped = ctx.attack.clamp(1, 1600);
        unsafe {
            write::<i16>(calc + 826, clamped);
            let base = read::<i16>(calc + 332);
            write::<u32>(calc + 944, color_flag(clamped, base));
        }
    }
    if ctx.affinity != orig_aff {
        let clamped = ctx.affinity.clamp(-100, 100);
        unsafe {
            write::<i16>(calc + 828, clamped);
            let base = read::<i16>(calc + 334);
            write::<u32>(calc + 948, color_flag(clamped, base));
        }
    }
    if ctx.element_1 != orig_el1 {
        let clamped = ctx.element_1.clamp(0, 128);
        unsafe {
            write::<i16>(calc + 834, clamped);
            let base = read::<i16>(calc + 342);
            write::<u32>(calc + 960, color_flag(clamped, base));
        }
    }
    if ctx.element_2 != orig_el2 {
        let clamped = ctx.element_2.clamp(0, 128);
        unsafe {
            write::<i16>(calc + 836, clamped);
            let base = read::<i16>(calc + 344);
            write::<u32>(calc + 964, color_flag(clamped, base));
        }
    }
    if ctx.defense != orig_def {
        let clamped = ctx.defense.max(1);
        unsafe {
            write::<i16>(calc + 838, clamped);
            let base = read::<i16>(calc + 346);
            write::<u32>(calc + 968, color_flag(clamped, base));
        }
    }
    for i in 0..5 {
        if ctx.resistances[i] != orig_res[i] {
            let clamped = ctx.resistances[i].clamp(-100, 100);
            unsafe {
                write::<i16>(calc + 840 + (i as u32) * 2, clamped);
                let base = read::<i16>(calc + 348 + (i as u32) * 2);
                write::<u32>(calc + 972 + (i as u32) * 4, color_flag(clamped, base));
            }
        }
    }

    ret
}

// ============================================================================
// C-ABI Service (`mhgu::EquipmentTraitV1` / `ETR1`)
// ============================================================================

fn parse_cstr_ident(ptr: *const c_char) -> Result<String, i32> {
    if ptr.is_null() {
        return Err(2);
    }
    let s = unsafe { CStr::from_ptr(ptr) }.to_str().map_err(|_| 2)?;
    if s.is_empty() || s.len() >= 128 {
        return Err(2);
    }
    Ok(String::from(s))
}

fn parse_json_object(
    ptr: *const u8,
    len: usize,
) -> Result<serde_json::Map<String, serde_json::Value>, i32> {
    if len == 0 {
        return Ok(serde_json::Map::new());
    }
    if ptr.is_null() {
        return Err(2);
    }
    let slice = unsafe { core::slice::from_raw_parts(ptr, len) };
    let val: serde_json::Value = serde_json::from_slice(slice).map_err(|_| 2)?;
    match val {
        serde_json::Value::Object(map) => Ok(map),
        _ => Err(2),
    }
}

unsafe extern "C" fn api_register_template(
    raw: *const TraitTemplate,
    out_id: *mut u32,
) -> i32 {
    if !on_game_thread() || raw.is_null() {
        return 2;
    }
    let descriptor = unsafe { &*raw };
    match register_template_inner(descriptor, false) {
        Ok(id) => {
            if !out_id.is_null() {
                unsafe { out_id.write(id) };
            }
            flush_pending();
            0
        }
        Err(code) => code,
    }
}

unsafe extern "C" fn api_resolve_for_actor(actor: u32, raw_template_id: u32) -> InstanceHandle {
    if !on_game_thread()
        || actor == 0
        || raw_template_id == 0
        || !HAS_BINDINGS.load(Ordering::Acquire)
    {
        return 0;
    }
    let indices = unsafe { collect_actor_trait_indices(actor) };
    STATE.with(|s| {
        for &idx in &indices {
            let inst = &s.instances[idx];
            if inst.template_id.get() == raw_template_id {
                return inst.handle;
            }
        }
        0
    })
}

unsafe extern "C" fn api_resolve_for_target(
    target: EquipmentTarget,
    raw_template_id: u32,
) -> InstanceHandle {
    if !on_game_thread() || raw_template_id == 0 || !HAS_BINDINGS.load(Ordering::Acquire) {
        return 0;
    }
    STATE.with(|s| {
        if let Some(indices) = s.by_target.get(&target.key()) {
            for &idx in indices {
                let inst = &s.instances[idx];
                if inst.template_id.get() == raw_template_id {
                    return inst.handle;
                }
            }
        }
        if target.kind == EquipmentTargetKind::ArmorPart && target.sub_kind <= 4 {
            let series_key = (target.kind as u8, 0xFF, target.id);
            if let Some(indices) = s.by_target.get(&series_key) {
                for &idx in indices {
                    let inst = &s.instances[idx];
                    if inst.template_id.get() == raw_template_id {
                        return inst.handle;
                    }
                }
            }
        }
        0
    })
}

unsafe extern "C" fn api_attach_json(
    target: EquipmentTarget,
    template_or_preset: *const c_char,
    params_ptr: *const u8,
    params_len: usize,
    is_preset: bool,
) -> i32 {
    if !on_game_thread() {
        return 2;
    }
    if let TargetReadiness::Rejected(code) = check_target(target) {
        return code;
    }
    let Ok(name) = parse_cstr_ident(template_or_preset) else {
        return 2;
    };
    let Ok(params) = parse_json_object(params_ptr, params_len) else {
        return 2;
    };
    let target_ref = if is_preset {
        ParsedEffectRef::Preset(name)
    } else {
        ParsedEffectRef::Template(name)
    };
    let binding = ParsedEffectBinding { target_ref, params };
    match try_instantiate_one(target, &binding) {
        InstantiateOutcome::Installed(inst) => {
            commit_instance(inst);
            0
        }
        InstantiateOutcome::Deferred => {
            queue_binding(target, binding);
            0
        }
        InstantiateOutcome::Failed(_) => 2,
    }
}

unsafe extern "C" fn api_register_preset_json(
    preset_name: *const c_char,
    target_template_or_preset: *const c_char,
    params_ptr: *const u8,
    params_len: usize,
    target_is_preset: bool,
) -> i32 {
    if !on_game_thread() {
        return 2;
    }
    let Ok(name) = parse_cstr_ident(preset_name) else {
        return 2;
    };
    let Ok(target_name) = parse_cstr_ident(target_template_or_preset) else {
        return 2;
    };
    let Ok(params) = parse_json_object(params_ptr, params_len) else {
        return 2;
    };
    let target_ref = if target_is_preset {
        ParsedEffectRef::Preset(target_name)
    } else {
        ParsedEffectRef::Template(target_name)
    };
    let rc = STATE.with(|s| match s.presets.insert(name, StoredPreset { target_ref, params }) {
        Ok(_) => 0,
        Err(_) => 1,
    });
    if rc == 0 {
        flush_pending();
    }
    rc
}

static SERVICE: ServiceV1 = ServiceV1 {
    register_template: api_register_template,
    resolve_for_actor: api_resolve_for_actor,
    resolve_for_target: api_resolve_for_target,
    attach_json: api_attach_json,
    register_preset_json: api_register_preset_json,
};

pub(crate) fn install() {
    if !INSTALLED.swap(true, Ordering::AcqRel) {
        builtin::register_all();
        unsafe { publish(&SERVICE) };
    }
}
