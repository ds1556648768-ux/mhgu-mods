//! One template lifecycle for visual effects and gameplay traits. Descriptors
//! and instances live as long as their NRO. Never call a plugin under a lock.
use super::{Key, Loadout, TargetReadiness, actor_keys, canonical, check_target, keys};
use crate::equipment::{
    effects,
    schema::{Binding, BindingRef, PresetStore, validate_and_compile_params},
    traits,
    wide::mix,
};
use alloc::{boxed::Box, collections::BTreeMap, string::String, vec::Vec};
use core::{
    ffi::{CStr, c_char},
    sync::atomic::{AtomicBool, Ordering},
};
use mhgu_sdk::{
    equipment::effects::EffectTemplate,
    equipment::traits::TraitTemplate,
    equipment::{
        EquipmentTarget, EquipmentTargetKind, InstanceHandle, ParamField, ParamType, ParamView,
        TemplateId, TemplateService,
    },
    service::on_game_thread,
    sync::Shared,
};

pub(in crate::equipment) struct Instance<T: 'static> {
    pub target: EquipmentTarget,
    pub descriptor: &'static T,
    pub handle: InstanceHandle,
    template_id: TemplateId,
    profile: u32,
}

pub(in crate::equipment) struct Descriptor {
    name: *const c_char,
    schema: *const ParamField,
    schema_len: usize,
    allow_unknown_fields: bool,
    instantiate: unsafe extern "C" fn(EquipmentTarget, *const ParamView) -> InstanceHandle,
}

impl Descriptor {
    fn fields(&self) -> &'static [ParamField] {
        if self.schema_len == 0 {
            &[]
        } else {
            // Registered schemas are checked before insertion and live for the process.
            unsafe { core::slice::from_raw_parts(self.schema, self.schema_len) }
        }
    }
}

pub(in crate::equipment) trait Template: Sized + Sync + 'static {
    const TRAIT: bool;
    fn descriptor(&'static self) -> Descriptor;
    fn bindings() -> &'static Bindings<Self>;
    fn activate(instance: &'static Instance<Self>);
}

// The two public ABI descriptors share the same fields but different callback
// tails. Read the typed fields directly, without casting between ABI structs.
macro_rules! templates {
    ($table:ident, $ty:ty, $is_trait:expr, $module:ident) => {
        pub(in crate::equipment) static $table: Bindings<$ty> = Bindings::new();
        impl Template for $ty {
            const TRAIT: bool = $is_trait;
            fn descriptor(&'static self) -> Descriptor {
                Descriptor {
                    name: self.name,
                    schema: self.schema,
                    schema_len: self.schema_len,
                    allow_unknown_fields: self.allow_unknown_fields,
                    instantiate: self.instantiate,
                }
            }
            fn bindings() -> &'static Bindings<Self> {
                &$table
            }
            fn activate(instance: &'static Instance<Self>) {
                $module::activate(instance)
            }
        }
    };
}
templates!(EFFECTS, EffectTemplate, false, effects);
templates!(TRAITS, TraitTemplate, true, traits);

struct Store<T: 'static> {
    templates: BTreeMap<&'static str, (TemplateId, &'static T)>,
    presets: PresetStore,
    pending: Vec<(EquipmentTarget, Binding)>,
    instances: BTreeMap<Key, Vec<&'static Instance<T>>>,
}

pub(in crate::equipment) struct Bindings<T: 'static> {
    store: Shared<Store<T>>,
    active: AtomicBool,
}

impl<T: Template> Bindings<T> {
    const fn new() -> Self {
        Self {
            store: Shared::new(Store {
                templates: BTreeMap::new(),
                presets: PresetStore::new(),
                pending: Vec::new(),
                instances: BTreeMap::new(),
            }),
            active: AtomicBool::new(false),
        }
    }

    pub(in crate::equipment) fn active(&self) -> bool {
        self.active.load(Ordering::Acquire)
    }

    fn register(&self, template: &'static T, builtin: bool) -> Result<u32, i32> {
        let name = validate_template_descriptor(&template.descriptor(), builtin)?;
        self.store.with(|s| {
            if s.templates.contains_key(name) {
                return Err(1);
            }
            let id = TemplateId::new(s.templates.len() as u32 + 1).ok_or(2)?;
            s.templates.insert(name, (id, template));
            Ok(id.get())
        })
    }

    pub(in crate::equipment) fn register_builtin(&self, template: &'static T) -> Result<u32, i32> {
        self.register(template, true)
    }

    pub(in crate::equipment) fn register_preset(
        &self,
        name: String,
        preset: Binding,
    ) -> Result<(), i32> {
        self.store
            .with(|s| s.presets.insert(name, preset))
            .map(|_| ())
            .map_err(|err| {
                forge::log::prelude::warn!("Ignoring equipment preset: {err}");
                1
            })
    }

    pub(in crate::equipment) fn queue(
        &self,
        items: impl IntoIterator<Item = (EquipmentTarget, Binding)>,
    ) {
        self.store.with(|s| s.pending.extend(items));
    }

    // Ok(false) is a real dependency (model, template or preset) still pending.
    fn instantiate(&self, target: EquipmentTarget, binding: &Binding) -> Result<bool, String> {
        let target = match check_target(target) {
            TargetReadiness::Ready(target) => target,
            TargetReadiness::Wait => return Ok(false),
            TargetReadiness::Rejected(_) => return Err(String::from("unregistered equipment")),
        };
        let Some(((template_id, descriptor), merged)) = self.store.with(|s| {
            let resolved = s
                .presets
                .resolve_with_templates(binding, |n| s.templates.contains_key(n))?;
            Ok::<_, String>(
                resolved
                    .and_then(|(name, params)| Some((*s.templates.get(name.as_str())?, params))),
            )
        })?
        else {
            return Ok(false);
        };

        let spec = descriptor.descriptor();
        let compiled =
            validate_and_compile_params(spec.fields(), spec.allow_unknown_fields, &merged)?;
        let handle = unsafe { (spec.instantiate)(target, &compiled.as_param_view()) };
        if handle == 0 {
            return Err(String::from("template rejected parameters"));
        }
        // Multiplayer compares resolved gameplay data, never addresses, local IDs or visuals.
        let profile = if T::TRAIT && target.kind != EquipmentTargetKind::ArmorPart {
            let name = unsafe { CStr::from_ptr(spec.name) }.to_bytes_with_nul();
            let params = serde_json::to_vec(&merged).unwrap_or_default();
            name.iter()
                .chain(&params)
                .fold(0, |h, &v| mix(h, u32::from(v)))
        } else {
            0
        };
        let inst = Box::leak(Box::new(Instance {
            target,
            descriptor,
            handle,
            template_id,
            profile,
        }));
        self.store
            .with(|s| s.instances.entry(target.key()).or_default().push(inst));
        self.active.store(true, Ordering::Release);
        T::activate(inst);
        Ok(true)
    }

    pub(in crate::equipment) fn flush_pending(&self) {
        let items = self.store.with(|s| core::mem::take(&mut s.pending));
        let mut deferred = Vec::new();
        for (target, binding) in items {
            match self.instantiate(target, &binding) {
                Ok(true) => {}
                Ok(false) => deferred.push((target, binding)),
                Err(reason) => forge::log::prelude::warn!(
                    "Dropping invalid equipment {} binding for {:?}: {reason}",
                    if T::TRAIT { "trait" } else { "effect" },
                    target.key()
                ),
            }
        }
        if !deferred.is_empty() {
            self.store.with(|s| {
                deferred.append(&mut s.pending);
                s.pending = deferred;
            });
        }
    }

    pub(in crate::equipment) fn instances(
        &self,
        keys: impl IntoIterator<Item = Key>,
    ) -> Vec<&'static Instance<T>> {
        self.store.with(|s| {
            keys.into_iter()
                .filter_map(|key| s.instances.get(&key))
                .flatten()
                .copied()
                .collect()
        })
    }

    pub(in crate::equipment) fn for_target(
        &self,
        target: EquipmentTarget,
    ) -> Vec<&'static Instance<T>> {
        self.instances(keys(target))
    }

    fn lookup(&self, keys: impl IntoIterator<Item = Key>, id: u32) -> InstanceHandle {
        self.store.with(|s| {
            keys.into_iter()
                .filter_map(|key| s.instances.get(&key))
                .flatten()
                .find(|inst| inst.template_id.get() == id)
                .map_or(0, |inst| inst.handle)
        })
    }
}

impl Bindings<TraitTemplate> {
    pub(super) fn profile(
        &self,
        target: EquipmentTarget,
        expected: usize,
        hash: u32,
    ) -> Option<u32> {
        self.store.with(|s| {
            let key = target.key();
            let entries = s.instances.get(&key).map_or(&[][..], Vec::as_slice);
            if entries.len() < expected || s.pending.iter().any(|(t, _)| t.key() == key) {
                return None;
            }
            Some(entries.iter().fold(hash, |h, inst| mix(h, inst.profile)))
        })
    }
}

fn validate_template_descriptor(
    descriptor: &Descriptor,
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
    let schema = descriptor.fields();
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
                ParamType::Int if field.min_i64 > field.max_i64 => {
                    return Err(2);
                }
                ParamType::Float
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

fn parse_binding(
    name: *const c_char,
    params: *const u8,
    len: usize,
    preset: bool,
) -> Result<Binding, i32> {
    let name = parse_cstr_ident(name)?;
    let target_ref = if preset {
        BindingRef::Preset(name)
    } else {
        BindingRef::Template(name)
    };
    Ok(Binding {
        target_ref,
        params: parse_json_object(params, len)?,
    })
}

unsafe extern "C" fn register<T: Template>(raw: *const T, out_id: *mut u32) -> i32 {
    if !on_game_thread() || raw.is_null() {
        return 2;
    }
    let table = T::bindings();
    let id = match table.register(unsafe { &*raw }, false) {
        Ok(id) => id,
        Err(code) => return code,
    };
    if !out_id.is_null() {
        unsafe { out_id.write(id) };
    }
    table.flush_pending();
    0
}

unsafe extern "C" fn resolve_for_actor<T: Template>(actor: u32, id: u32) -> InstanceHandle {
    let table = T::bindings();
    if !on_game_thread() || actor == 0 || id == 0 || !table.active() {
        return 0;
    }
    let mode = if T::TRAIT {
        Loadout::Actual
    } else {
        Loadout::Displayed
    };
    table.lookup(unsafe { actor_keys(actor, mode) }, id)
}

unsafe extern "C" fn resolve_for_target<T: Template>(
    target: EquipmentTarget,
    id: u32,
) -> InstanceHandle {
    let table = T::bindings();
    if !on_game_thread() || id == 0 || !table.active() {
        return 0;
    }
    table.lookup(keys(canonical(target)), id)
}

unsafe extern "C" fn attach<T: Template>(
    target: EquipmentTarget,
    name: *const c_char,
    params: *const u8,
    len: usize,
    preset: bool,
) -> i32 {
    if !on_game_thread() {
        return 2;
    }
    let target = canonical(target);
    if let TargetReadiness::Rejected(code) = check_target(target) {
        return code;
    }
    let Ok(binding) = parse_binding(name, params, len, preset) else {
        return 2;
    };
    let table = T::bindings();
    match table.instantiate(target, &binding) {
        Ok(true) => 0,
        Ok(false) => {
            table.queue([(target, binding)]);
            0
        }
        Err(_) => 2,
    }
}

unsafe extern "C" fn register_preset<T: Template>(
    name: *const c_char,
    reference: *const c_char,
    params: *const u8,
    len: usize,
    preset: bool,
) -> i32 {
    if !on_game_thread() {
        return 2;
    }
    let Ok(name) = parse_cstr_ident(name) else {
        return 2;
    };
    let Ok(binding) = parse_binding(reference, params, len, preset) else {
        return 2;
    };
    let table = T::bindings();
    if let Err(code) = table.register_preset(name, binding) {
        return code;
    }
    table.flush_pending();
    0
}

pub(super) const fn service<T: Template>() -> TemplateService<T> {
    TemplateService {
        register_template: register::<T>,
        resolve_for_actor: resolve_for_actor::<T>,
        resolve_for_target: resolve_for_target::<T>,
        attach_json: attach::<T>,
        register_preset_json: register_preset::<T>,
    }
}
