//! Runtime service (`mhgu::EquipmentEffectV1`), preset resolution, target lifecycle,
//! and lazy GU part hooks for newly added equipment.

use super::{
    builtin,
    schema::{
        ParsedEffectBinding, ParsedEffectRef, PresetStore, StoredPreset,
        validate_and_compile_params,
    },
};
use alloc::{
    collections::BTreeMap,
    ffi::CString,
    string::String,
    vec::Vec,
};
use core::{
    ffi::{CStr, c_char},
    sync::atomic::{AtomicBool, Ordering},
};
use mhgu_sdk::{
    armor::{ArmorPart, NATIVE_ARMOR_SERIES_COUNT},
    equipment_effect::{
        EffectTemplate, EquipmentTarget, EquipmentTargetKind, InstanceHandle, PartUpdateContext,
        ServiceV1, StateProviderFn, TemplateId, native_state, publish,
    },
    service::on_game_thread,
    sync::Shared,
    weapon::{
        EquipmentId, WeaponId, WeaponKind,
        native::is_valid_extended_index,
    },
};

#[derive(Clone, Copy)]
struct TemplateEntry {
    id: TemplateId,
    descriptor: &'static EffectTemplate,
}

#[derive(Default)]
struct TemplateStore {
    by_name: BTreeMap<String, TemplateEntry>,
    by_id: Vec<&'static EffectTemplate>,
}

#[derive(Clone, Copy)]
struct BoundInstance {
    target: EquipmentTarget,
    template_id: TemplateId,
    descriptor: &'static EffectTemplate,
    handle: InstanceHandle,
}

#[derive(Default)]
struct EffectState {
    templates: TemplateStore,
    presets: PresetStore,
    pending: Vec<(EquipmentTarget, ParsedEffectBinding)>,
    instances: Vec<BoundInstance>,
    by_target: BTreeMap<(u8, u8, u16), Vec<usize>>,
    arc_instances: Vec<usize>,
    state_providers: BTreeMap<u16, StateProviderFn>,
    attached_parts: BTreeMap<(u32, u32), Vec<usize>>,
    part_states: BTreeMap<(u32, u32), u64>,
}

static STATE: Shared<EffectState> = Shared::new(EffectState {
    templates: TemplateStore {
        by_name: BTreeMap::new(),
        by_id: Vec::new(),
    },
    presets: PresetStore::new(),
    pending: Vec::new(),
    instances: Vec::new(),
    by_target: BTreeMap::new(),
    arc_instances: Vec::new(),
    state_providers: BTreeMap::new(),
    attached_parts: BTreeMap::new(),
    part_states: BTreeMap::new(),
});

static INSTALLED: AtomicBool = AtomicBool::new(false);
static HAS_BINDINGS: AtomicBool = AtomicBool::new(false);
static HAS_PART_HOOKS: AtomicBool = AtomicBool::new(false);
static HAS_ARC_HOOKS: AtomicBool = AtomicBool::new(false);

unsafe fn read<T: Copy>(addr: u32) -> T {
    unsafe { (addr as *const T).read_unaligned() }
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
            if let Some(model_id) = crate::equipment::is_registered_native_weapon(kind, target.id)
            {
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
    descriptor: &EffectTemplate,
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
                mhgu_sdk::equipment_effect::ParamType::Int if field.min_i64 > field.max_i64 => {
                    return Err(2);
                }
                mhgu_sdk::equipment_effect::ParamType::Float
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
    descriptor: &'static EffectTemplate,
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

pub(super) fn register_builtin_template(descriptor: &'static EffectTemplate) -> Result<u32, i32> {
    register_template_inner(descriptor, true)
}

fn ensure_part_hooks_installed() {
    if !HAS_PART_HOOKS.swap(true, Ordering::AcqRel) {
        let base = forge::mem::text_addr();
        forge::install_hook!(base, native_weapon_gimmick_update);
        forge::install_hook!(base, armor_part_update);
        forge::install_hook!(base, part_bind);
        forge::install_hook!(base, part_exit);
    }
}

fn ensure_arc_hooks_installed() {
    if !HAS_ARC_HOOKS.swap(true, Ordering::AcqRel) {
        crate::stage::install_arc_path_hook();
    }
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
                "Effect target is not a registered newly added equipment entry",
            ));
        }
    };

    let resolved = STATE.with(|s| {
        let resolved_preset = s.presets.resolve(binding)?;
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
        return InstantiateOutcome::Failed(String::from("Effect template rejected parameters"));
    }
    InstantiateOutcome::Installed(BoundInstance {
        target: canonical_target,
        template_id: tpl_entry.id,
        descriptor,
        handle,
    })
}

fn commit_instance(inst: BoundInstance) {
    let needs_part_hooks = inst.descriptor.on_attach.is_some()
        || inst.descriptor.on_part_update.is_some()
        || inst.descriptor.on_detach.is_some();
    let needs_arc_hook = inst.descriptor.resolve_arc.is_some();

    STATE.with(|s| {
        let idx = s.instances.len();
        s.instances.push(inst);
        s.by_target.entry(inst.target.key()).or_default().push(idx);
        if needs_arc_hook {
            s.arc_instances.push(idx);
        }
    });
    HAS_BINDINGS.store(true, Ordering::Release);
    if needs_part_hooks {
        ensure_part_hooks_installed();
    }
    if needs_arc_hook {
        ensure_arc_hooks_installed();
    }
}

pub(crate) fn register_preset(name: String, preset: StoredPreset) {
    let result = STATE.with(|s| s.presets.insert(name.clone(), preset));
    if let Err(err) = result {
        forge::log::prelude::warn!("Ignoring duplicate effect preset {name:?}: {err}");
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
                    "Dropping invalid equipment effect binding for target {:?} ({}:{}): {reason}",
                    target.kind,
                    target.sub_kind,
                    target.id
                );
            }
        }
    }
    if !deferred.is_empty() {
        STATE.with(|s| {
            // Preserve ordering while appending any items queued concurrently.
            let newer = core::mem::take(&mut s.pending);
            s.pending = deferred;
            s.pending.extend(newer);
        });
    }
}

// ============================================================================
// C-ABI Service (`mhgu::EquipmentEffectV1` / `EEF1`)
// ============================================================================

unsafe extern "C" fn api_register_template(
    raw: *const EffectTemplate,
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

unsafe extern "C" fn api_bind_state_provider(
    weapon_id: u16,
    provider: StateProviderFn,
) -> i32 {
    if !on_game_thread() || !WeaponId::is_custom(weapon_id) {
        return 2;
    }
    STATE.with(|s| {
        if let Some(&existing) = s.state_providers.get(&weapon_id) {
            if core::ptr::fn_addr_eq(existing, provider) {
                return 0;
            }
            return 1;
        }
        s.state_providers.insert(weapon_id, provider);
        0
    })
}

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
    let kind_raw = unsafe { read::<u8>(equip + 1236) };
    let wk = WeaponKind::from_gu(kind_raw)?;
    let m_index = unsafe { read::<u16>(equip + 30) };
    let model_id = crate::equipment::is_registered_native_weapon(kind_raw, m_index)?;
    Some(EquipmentTarget::native_weapon(wk, m_index, model_id))
}

unsafe extern "C" fn api_resolve_for_actor(actor: u32, raw_template_id: u32) -> InstanceHandle {
    if !on_game_thread()
        || actor == 0
        || raw_template_id == 0
        || !HAS_BINDINGS.load(Ordering::Acquire)
    {
        return 0;
    }
    let Some(target) = (unsafe { weapon_target_for_actor(actor) }) else {
        return 0;
    };
    STATE.with(|s| {
        let Some(indices) = s.by_target.get(&target.key()) else {
            return 0;
        };
        for &idx in indices {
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
    bind_state_provider: api_bind_state_provider,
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

// ============================================================================
// Runtime Dispatch & Lazy Part Hooks
// ============================================================================

pub(crate) unsafe fn on_quest_preload(actor: u32) {
    if !HAS_BINDINGS.load(Ordering::Acquire) || actor == 0 {
        return;
    }
    let mut keys: Vec<(u8, u8, u16)> = Vec::new();
    if let Some(weapon_target) = unsafe { weapon_target_for_actor(actor) } {
        keys.push(weapon_target.key());
    }
    let prowler = unsafe { read::<u8>(actor + 5068) } & 8 != 0;
    let equip = unsafe { read::<u32>(actor + 5060) };
    if equip != 0 && !prowler {
        let mut seen_series: Vec<u16> = Vec::with_capacity(5);
        for part in ArmorPart::ALL {
            let record = equip + 24 + 44 * (1 + part.table_index() as u32);
            let transmog = unsafe { read::<u16>(record + 8) };
            let series = if transmog != 0 {
                transmog
            } else {
                unsafe { read::<u16>(record + 6) }
            };
            if crate::equipment::is_registered_armor_series(u32::from(series)).is_some() {
                keys.push((EquipmentTargetKind::ArmorPart as u8, part as u8, series));
                if !seen_series.contains(&series) {
                    seen_series.push(series);
                    keys.push((EquipmentTargetKind::ArmorPart as u8, 0xFF, series));
                }
            }
        }
    }
    if keys.is_empty() {
        return;
    }

    let callbacks = STATE.with(|s| {
        let mut out: Vec<(unsafe extern "C" fn(InstanceHandle, u32), InstanceHandle)> = Vec::new();
        for key in keys {
            if let Some(indices) = s.by_target.get(&key) {
                for &idx in indices {
                    let inst = &s.instances[idx];
                    if let Some(cb) = inst.descriptor.on_preload {
                        out.push((cb, inst.handle));
                    }
                }
            }
        }
        out
    });
    for (cb, handle) in callbacks {
        unsafe { cb(handle, actor) };
    }
}

pub(crate) fn on_particle_release(unit: u32) {
    if unit == 0 || !HAS_BINDINGS.load(Ordering::Acquire) {
        return;
    }
    let callbacks = STATE.with(|s| {
        s.instances
            .iter()
            .filter_map(|inst| inst.descriptor.on_particle_release.map(|cb| (cb, inst.handle)))
            .collect::<Vec<_>>()
    });
    for (cb, handle) in callbacks {
        unsafe { cb(handle, unit) };
    }
}

fn detach_part_pair(actor: u32, part: u32) {
    let callbacks = STATE.with(|s| {
        s.part_states.remove(&(actor, part));
        let Some(indices) = s.attached_parts.remove(&(actor, part)) else {
            return Vec::new();
        };
        indices
            .into_iter()
            .filter_map(|idx| {
                let inst = s.instances.get(idx)?;
                inst.descriptor.on_detach.map(|cb| (cb, inst.handle))
            })
            .collect::<Vec<_>>()
    });
    for (cb, handle) in callbacks {
        unsafe { cb(handle, actor, part) };
    }
}

fn detach_by_part(part: u32) {
    let detached = STATE.with(|s| {
        let matching_keys: Vec<(u32, u32)> = s
            .attached_parts
            .keys()
            .copied()
            .filter(|&(_, p)| p == part)
            .collect();
        let state_keys: Vec<(u32, u32)> = s
            .part_states
            .keys()
            .copied()
            .filter(|&(_, p)| p == part)
            .collect();
        for key in state_keys {
            s.part_states.remove(&key);
        }
        let mut callbacks = Vec::new();
        for (actor, p) in matching_keys {
            if let Some(indices) = s.attached_parts.remove(&(actor, p)) {
                for idx in indices {
                    if let Some(inst) = s.instances.get(idx)
                        && let Some(cb) = inst.descriptor.on_detach
                    {
                        callbacks.push((cb, inst.handle, actor, p));
                    }
                }
            }
        }
        callbacks
    });
    for (cb, handle, actor, part) in detached {
        unsafe { cb(handle, actor, part) };
    }
}

fn collect_keys_for_part_indices(
    keys: &[(u8, u8, u16)],
) -> Vec<(usize, BoundInstance)> {
    STATE.with(|s| {
        let mut out = Vec::new();
        for key in keys {
            if let Some(indices) = s.by_target.get(key) {
                for &idx in indices {
                    out.push((idx, s.instances[idx]));
                }
            }
        }
        out
    })
}

fn sync_attached_and_run_attach(
    actor: u32,
    part: u32,
    part_slot: u8,
    matched: &[(usize, BoundInstance)],
) {
    let desired: Vec<usize> = matched.iter().map(|&(idx, _)| idx).collect();
    let (stale, added) = STATE.with(|s| {
        let needs_swap = s
            .attached_parts
            .get(&(actor, part))
            .is_none_or(|cur| cur != &desired);
        if !needs_swap {
            return (Vec::new(), Vec::new());
        }
        let stale_cbs = s
            .attached_parts
            .remove(&(actor, part))
            .map(|old| {
                old.into_iter()
                    .filter_map(|idx| {
                        let inst = s.instances.get(idx)?;
                        inst.descriptor.on_detach.map(|cb| (cb, inst.handle))
                    })
                    .collect()
            })
            .unwrap_or_default();
        if !desired.is_empty() {
            s.attached_parts.insert((actor, part), desired);
        } else {
            s.part_states.remove(&(actor, part));
        }
        let add_cbs = matched
            .iter()
            .filter_map(|&(_, inst)| {
                inst.descriptor
                    .on_attach
                    .map(|cb| (cb, inst.handle, inst.target))
            })
            .collect();
        (stale_cbs, add_cbs)
    });

    for (cb, handle) in stale {
        unsafe { cb(handle, actor, part) };
    }
    for (cb, handle, target) in added {
        unsafe { cb(handle, actor, part, target, part_slot) };
    }
}

unsafe fn sample_actor_state(actor: u32) -> (u8, bool, u32, bool) {
    if actor == 0 {
        return (0, false, 0, false);
    }
    let role: u8 = unsafe { read(actor + 5064) };
    let vtable: u32 = unsafe { read(actor) };
    let is_quest = if vtable != 0 && unsafe { read::<u32>(vtable + 20) } != 0 {
        unsafe { mhgu_sdk::hunter::is_quest(actor) }
    } else {
        false
    };
    let motion_id = if vtable != 0 && unsafe { read::<u32>(vtable + 192) } != 0 {
        unsafe { gu!(0x53a058, actor) }
    } else {
        u32::from(unsafe { read::<u16>(actor + 1204) })
    };
    let drawn = if vtable != 0 && unsafe { read::<u32>(vtable + 376) } != 0 {
        let query: unsafe extern "C" fn(u32) -> u32 =
            unsafe { core::mem::transmute(read::<u32>(vtable + 376)) };
        unsafe { query(actor) == 1 }
    } else {
        false
    };
    (role, is_quest, motion_id, drawn)
}

fn synthesize_native_states(role: u8, is_quest: bool, drawn: bool) -> u64 {
    let mut bits = 0u64;
    bits |= 1u64 << if drawn {
        native_state::DRAWN
    } else {
        native_state::SHEATHED
    };
    if role == 3 {
        bits |= 1u64 << native_state::PREVIEW;
    } else if !is_quest {
        bits |= 1u64 << native_state::LOBBY;
    }
    bits
}

fn dispatch_part_update(
    actor: u32,
    part: u32,
    part_slot: u8,
    keys: &[(u8, u8, u16)],
    custom_weapon_id: Option<u16>,
    native_states_override: Option<(u64, u64)>,
) {
    let matched = collect_keys_for_part_indices(keys);
    sync_attached_and_run_attach(actor, part, part_slot, &matched);
    if matched.is_empty() {
        return;
    }

    let (role, is_quest, motion_id, drawn) = unsafe { sample_actor_state(actor) };
    let delta_frames = unsafe { f32::from_bits(read::<u32>(part + 28)) }.max(0.0);
    let (native_states, prev_states) = match native_states_override {
        Some(pair) => pair,
        None => {
            let cur = synthesize_native_states(role, is_quest, drawn);
            let prev = STATE.with(|s| s.part_states.insert((actor, part), cur).unwrap_or(0));
            (cur, prev)
        }
    };
    let custom_states = custom_weapon_id
        .and_then(|wid| STATE.with(|s| s.state_providers.get(&wid).copied()))
        .map_or(0, |provider| provider(actor));

    for &(_, inst) in &matched {
        if let Some(cb) = inst.descriptor.on_part_update {
            let ctx = PartUpdateContext {
                actor,
                part,
                target: inst.target,
                part_slot,
                role,
                drawn,
                is_quest,
                native_states,
                prev_states,
                motion_id,
                delta_frames,
                custom_states,
            };
            unsafe { cb(inst.handle, &ctx) };
        }
    }
}

pub(crate) unsafe fn on_part_rebound(actor: u32, part: u32, part_slot: u8) {
    if !HAS_PART_HOOKS.load(Ordering::Acquire) || !on_game_thread() || actor == 0 || part == 0 {
        return;
    }
    detach_part_pair(actor, part);
    let Some((raw_id, _)) = (unsafe { crate::weapon::model::active_extended_equipment(actor) })
    else {
        return;
    };
    let Some(eid) = EquipmentId::new(raw_id) else {
        return;
    };
    let target = EquipmentTarget::extended_weapon(eid);
    let matched = collect_keys_for_part_indices(&[target.key()]);
    sync_attached_and_run_attach(actor, part, part_slot, &matched);
}

pub(crate) unsafe fn on_extended_weapon_part_update(part: u32, actor: u32) {
    if !HAS_PART_HOOKS.load(Ordering::Acquire) || !on_game_thread() || actor == 0 || part == 0 {
        return;
    }
    if unsafe { read::<u32>(part + 48) } != actor {
        return;
    }
    let part_slot = if unsafe { read::<u32>(actor + 9124) } == part {
        1u8
    } else {
        0u8
    };
    if let Some((raw_id, weapon_id)) = unsafe { crate::weapon::model::active_extended_equipment(actor) }
        && let Some(eid) = EquipmentId::new(raw_id)
    {
        let target = EquipmentTarget::extended_weapon(eid);
        dispatch_part_update(
            actor,
            part,
            part_slot,
            &[target.key()],
            Some(weapon_id),
            None,
        );
        return;
    }

    // Native weapons whose part+5081 flag is 0 skip `0x307B70`, so fall back here.
    if unsafe { read::<u8>(part + 5081) } == 0
        && (unsafe { read::<u8>(actor + 5068) } & 8) == 0
    {
        let equip = unsafe { read::<u32>(actor + 5060) };
        if equip != 0 {
            let kind_raw = unsafe { read::<u8>(equip + 1236) };
            let m_index = unsafe { read::<u16>(equip + 30) };
            if let Some(model_id) =
                crate::equipment::is_registered_native_weapon(kind_raw, m_index)
                && let Some(wk) = WeaponKind::from_gu(kind_raw)
            {
                let target = EquipmentTarget::native_weapon(wk, m_index, model_id);
                dispatch_part_update(actor, part, part_slot, &[target.key()], None, None);
            }
        }
    }
}

#[forge::hook(offset = 0x307b70)]
unsafe fn native_weapon_gimmick_update(part: u32, actor: u32, kind: u32) -> u32 {
    let result = original!(part, actor, kind);
    if !on_game_thread() || actor == 0 || part == 0 {
        return result;
    }
    if (unsafe { read::<u8>(actor + 5068) } & 8) != 0
        || unsafe { crate::weapon::model::active_extended_equipment(actor) }.is_some()
    {
        return result;
    }
    let equip = unsafe { read::<u32>(actor + 5060) };
    if equip == 0 {
        return result;
    }
    let kind_raw = unsafe { read::<u8>(equip + 1236) };
    let m_index = unsafe { read::<u16>(equip + 30) };
    if let Some(model_id) = crate::equipment::is_registered_native_weapon(kind_raw, m_index)
        && let Some(wk) = WeaponKind::from_gu(kind_raw)
    {
        let part_slot = if unsafe { read::<u32>(actor + 9124) } == part {
            1u8
        } else {
            0u8
        };
        let native_states = unsafe { read::<u64>(part + 5088) };
        let prev_states = unsafe { read::<u64>(part + 5096) };
        let target = EquipmentTarget::native_weapon(wk, m_index, model_id);
        dispatch_part_update(
            actor,
            part,
            part_slot,
            &[target.key()],
            None,
            Some((native_states, prev_states)),
        );
    }
    result
}

#[forge::hook(offset = 0x303790)]
unsafe fn armor_part_update(part: u32) -> u32 {
    let result = original!(part);
    if !on_game_thread() || part == 0 {
        return result;
    }
    let actor = unsafe { read::<u32>(part + 48) };
    if actor == 0 || (unsafe { read::<u8>(actor + 5068) } & 8) != 0 {
        return result;
    }
    let model_slot = unsafe { read::<u32>(part + 4980) };
    if model_slot > 4 || unsafe { read::<u32>(actor + 9092 + 4 * model_slot) } != part {
        return result;
    }
    let Some(armor_part) = ArmorPart::from_model_slot(model_slot as u8) else {
        return result;
    };
    let equip = unsafe { read::<u32>(actor + 5060) };
    if equip == 0 {
        return result;
    }
    let record = equip + 24 + 44 * (1 + armor_part.table_index() as u32);
    let transmog = unsafe { read::<u16>(record + 8) };
    let series = if transmog != 0 {
        transmog
    } else {
        unsafe { read::<u16>(record + 6) }
    };
    if crate::equipment::is_registered_armor_series(u32::from(series)).is_none() {
        return result;
    }
    let keys = [
        (EquipmentTargetKind::ArmorPart as u8, armor_part as u8, series),
        (EquipmentTargetKind::ArmorPart as u8, 0xFF, series),
    ];
    dispatch_part_update(actor, part, armor_part as u8, &keys, None, None);
    result
}

#[forge::hook(offset = 0x289670)]
unsafe fn part_bind(actor: u32, slot: u32, part: u32) -> u32 {
    let guard = HAS_PART_HOOKS.load(Ordering::Acquire) && on_game_thread();
    if guard && actor != 0 && part != 0 {
        detach_part_pair(actor, part);
        if slot == 7 {
            let other = unsafe { read::<u32>(actor + 9124) };
            if other != 0 {
                detach_part_pair(actor, other);
            }
        }
    }
    let result = original!(actor, slot, part);
    if !guard || actor == 0 || part == 0 {
        return result;
    }
    if unsafe { read::<i32>(part + 4992) } < 0 || (unsafe { read::<u8>(actor + 5068) } & 8) != 0 {
        return result;
    }
    let equip = unsafe { read::<u32>(actor + 5060) };
    if equip == 0 {
        return result;
    }
    if slot <= 4 {
        if let Some(armor_part) = ArmorPart::from_model_slot(slot as u8) {
            let record = equip + 24 + 44 * (1 + armor_part.table_index() as u32);
            let transmog = unsafe { read::<u16>(record + 8) };
            let series = if transmog != 0 {
                transmog
            } else {
                unsafe { read::<u16>(record + 6) }
            };
            if crate::equipment::is_registered_armor_series(u32::from(series)).is_some() {
                let keys = [
                    (EquipmentTargetKind::ArmorPart as u8, armor_part as u8, series),
                    (EquipmentTargetKind::ArmorPart as u8, 0xFF, series),
                ];
                let matched = collect_keys_for_part_indices(&keys);
                sync_attached_and_run_attach(actor, part, armor_part as u8, &matched);
            }
        }
    } else if matches!(slot, 7 | 8)
        && unsafe { crate::weapon::model::active_extended_equipment(actor) }.is_none()
    {
        let kind_raw = unsafe { read::<u8>(equip + 1236) };
        let m_index = unsafe { read::<u16>(equip + 30) };
        if let Some(model_id) = crate::equipment::is_registered_native_weapon(kind_raw, m_index)
            && let Some(wk) = WeaponKind::from_gu(kind_raw)
        {
            let target = EquipmentTarget::native_weapon(wk, m_index, model_id);
            let matched = collect_keys_for_part_indices(&[target.key()]);
            sync_attached_and_run_attach(actor, part, (slot - 7) as u8, &matched);
        }
    }
    result
}

#[forge::hook(offset = 0x303c10)]
unsafe fn part_exit(part: u32) -> u32 {
    if HAS_PART_HOOKS.load(Ordering::Acquire) && on_game_thread() && part != 0 {
        detach_by_part(part);
    }
    original!(part)
}

pub(crate) unsafe fn resolve_arc_path(case_id: u32, arg4: u32, arg5: u32) -> Option<CString> {
    if !HAS_ARC_HOOKS.load(Ordering::Acquire) {
        return None;
    }
    if case_id == 38 && arg5 < 200 {
        return None;
    }
    let candidates = STATE.with(|s| {
        s.arc_instances
            .iter()
            .filter_map(|&idx| {
                let inst = &s.instances[idx];
                inst.descriptor.resolve_arc.map(|cb| (cb, inst.handle))
            })
            .collect::<Vec<_>>()
    });
    for (cb, handle) in candidates {
        let ptr = unsafe { cb(handle, case_id, arg4, arg5) };
        if !ptr.is_null() {
            return Some(CString::from(unsafe { CStr::from_ptr(ptr) }));
        }
    }
    None
}
