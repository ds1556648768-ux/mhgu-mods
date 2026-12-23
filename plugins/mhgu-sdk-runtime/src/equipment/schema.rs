//! Equipment preset resolution, parameter schema validation, and C-ABI view compilation.

use alloc::{
    boxed::Box,
    collections::BTreeMap,
    ffi::CString,
    format,
    string::String,
    vec::Vec,
};
use core::ffi::{CStr, c_char};
use mhgu_sdk::equipment::{ParamField, ParamType, ParamValue, ParamView};

pub(crate) const MAX_PRESET_DEPTH: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum BindingRef {
    Template(String),
    Preset(String),
    /// Bare-string shorthand (`"mhgu:bladescale"` or `"my_preset"`): resolves to a
    /// preset if registered, otherwise to a matching template name.
    Auto(String),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Binding {
    pub target_ref: BindingRef,
    pub params: serde_json::Map<String, serde_json::Value>,
}

#[derive(Default)]
pub(crate) struct PresetStore {
    presets: BTreeMap<String, Binding>,
}

fn merge_param_map(
    dst: &mut serde_json::Map<String, serde_json::Value>,
    src: &serde_json::Map<String, serde_json::Value>,
) {
    for (k, v) in src {
        if v.is_null() {
            dst.remove(k);
        } else {
            dst.insert(k.clone(), v.clone());
        }
    }
}

impl PresetStore {
    pub const fn new() -> Self {
        Self {
            presets: BTreeMap::new(),
        }
    }

    pub fn insert(&mut self, name: String, preset: Binding) -> Result<bool, String> {
        if let Some(existing) = self.presets.get(&name) {
            if *existing == preset {
                return Ok(false);
            }
            return Err(format!("Conflicting duplicate effect preset {name:?}"));
        }
        self.presets.insert(name, preset);
        Ok(true)
    }

    #[allow(dead_code)]
    pub fn contains(&self, name: &str) -> bool {
        self.presets.contains_key(name)
    }

    /// Resolve a binding's preset chain into `(template_name, merged_params)`.
    /// Returns `Ok(None)` if any preset in the chain is not yet registered.
    #[cfg(test)]
    pub fn resolve(
        &self,
        binding: &Binding,
    ) -> Result<Option<(String, serde_json::Map<String, serde_json::Value>)>, String> {
        self.resolve_with_templates(binding, |_| false)
    }

    /// Resolve a binding's preset/auto chain into `(template_name, merged_params)`
    /// while consulting `has_template` for bare-string [`BindingRef::Auto`] refs.
    pub fn resolve_with_templates(
        &self,
        binding: &Binding,
        has_template: impl Fn(&str) -> bool,
    ) -> Result<Option<(String, serde_json::Map<String, serde_json::Value>)>, String> {
        let mut chain: Vec<(&str, &Binding)> = Vec::new();
        let mut current = &binding.target_ref;
        let template_name = loop {
            match current {
                BindingRef::Template(tpl) => break tpl.clone(),
                BindingRef::Preset(name) => {
                    if chain.len() >= MAX_PRESET_DEPTH {
                        return Err(format!(
                            "Effect preset chain exceeds max depth {MAX_PRESET_DEPTH} at {name:?}"
                        ));
                    }
                    if chain.iter().any(|(seen, _)| *seen == name.as_str()) {
                        return Err(format!("Cyclic effect preset reference involving {name:?}"));
                    }
                    let Some(preset) = self.presets.get(name.as_str()) else {
                        return Ok(None);
                    };
                    chain.push((name.as_str(), preset));
                    current = &preset.target_ref;
                }
                BindingRef::Auto(name) => {
                    if let Some(preset) = self.presets.get(name.as_str()) {
                        if chain.len() >= MAX_PRESET_DEPTH {
                            return Err(format!(
                                "Effect preset chain exceeds max depth {MAX_PRESET_DEPTH} at {name:?}"
                            ));
                        }
                        if chain.iter().any(|(seen, _)| *seen == name.as_str()) {
                            return Err(format!("Cyclic effect preset reference involving {name:?}"));
                        }
                        chain.push((name.as_str(), preset));
                        current = &preset.target_ref;
                    } else if has_template(name.as_str()) {
                        break name.clone();
                    } else {
                        return Ok(None);
                    }
                }
            }
        };

        let mut merged = serde_json::Map::new();
        for &(_, preset) in chain.iter().rev() {
            merge_param_map(&mut merged, &preset.params);
        }
        merge_param_map(&mut merged, &binding.params);
        Ok(Some((template_name, merged)))
    }
}

pub(crate) struct CompiledParams {
    _cstrings: Vec<CString>,
    _int_arrays: Vec<Box<[i32]>>,
    _float_arrays: Vec<Box<[f32]>>,
    _str_arrays: Vec<Box<[*const c_char]>>,
    _byte_arrays: Vec<Box<[u8]>>,
    raw_json: Vec<u8>,
    values: Vec<ParamValue>,
}

impl CompiledParams {
    pub fn as_param_view(&self) -> ParamView {
        ParamView {
            values: if self.values.is_empty() {
                core::ptr::null()
            } else {
                self.values.as_ptr()
            },
            count: self.values.len(),
            raw_json_ptr: if self.raw_json.is_empty() {
                core::ptr::null()
            } else {
                self.raw_json.as_ptr()
            },
            raw_json_len: self.raw_json.len(),
        }
    }
}

fn empty_param_value(name: *const c_char, ty: ParamType) -> ParamValue {
    ParamValue {
        name,
        ty,
        present: false,
        _pad: [0; 2],
        bool_val: false,
        _pad2: [0; 3],
        int_val: 0,
        float_val: 0.0,
        str_val: core::ptr::null(),
        ptr: core::ptr::null(),
        len: 0,
    }
}

fn validate_resource_path(raw: &str, field_name: &str) -> Result<CString, String> {
    if raw.is_empty() || raw.len() >= 128 || !raw.is_ascii() {
        return Err(format!(
            "Invalid ASCII resource path {raw:?} for parameter {field_name:?}"
        ));
    }
    CString::new(raw)
        .map_err(|_| format!("NUL byte in resource path {raw:?} for parameter {field_name:?}"))
}

pub(crate) fn validate_and_compile_params(
    fields: &[ParamField],
    allow_unknown: bool,
    params: &serde_json::Map<String, serde_json::Value>,
) -> Result<CompiledParams, String> {
    let mut field_names = Vec::with_capacity(fields.len());
    for field in fields {
        if field.name.is_null() {
            return Err(String::from("Effect template schema contains a null field name"));
        }
        let name = unsafe { CStr::from_ptr(field.name) }
            .to_str()
            .map_err(|_| String::from("Effect template schema field name is not valid UTF-8"))?;
        if name.is_empty() {
            return Err(String::from("Effect template schema contains an empty field name"));
        }
        if field_names.contains(&name) {
            return Err(format!("Duplicate schema field {name:?}"));
        }
        field_names.push(name);
    }

    if !allow_unknown {
        for key in params.keys() {
            if !field_names.contains(&key.as_str()) {
                return Err(format!("Unknown parameter {key:?}"));
            }
        }
    }

    let mut cstrings = Vec::new();
    let mut int_arrays = Vec::new();
    let mut float_arrays = Vec::new();
    let mut str_arrays = Vec::new();
    let mut byte_arrays = Vec::new();
    let mut values = Vec::with_capacity(fields.len());

    for (field, &field_name) in fields.iter().zip(field_names.iter()) {
        let mut entry = empty_param_value(field.name, field.ty);
        let Some(raw_val) = params.get(field_name) else {
            if field.required {
                return Err(format!("Missing required parameter {field_name:?}"));
            }
            if field.has_default {
                match field.ty {
                    ParamType::Bool => {
                        entry.present = true;
                        entry.bool_val = field.default_bool;
                    }
                    ParamType::Int => {
                        entry.present = true;
                        entry.int_val = field.default_i64;
                    }
                    ParamType::Float => {
                        entry.present = true;
                        entry.float_val = field.default_f32;
                    }
                    ParamType::Str | ParamType::ResourcePath => {
                        if !field.default_str.is_null() {
                            entry.present = true;
                            entry.str_val = field.default_str;
                        }
                    }
                    ParamType::IntArray
                    | ParamType::FloatArray
                    | ParamType::StrArray
                    | ParamType::RawJson => {}
                }
            }
            values.push(entry);
            continue;
        };

        entry.present = true;
        match field.ty {
            ParamType::Bool => {
                entry.bool_val = raw_val
                    .as_bool()
                    .ok_or_else(|| format!("Parameter {field_name:?} must be a boolean"))?;
            }
            ParamType::Int => {
                let v = raw_val
                    .as_i64()
                    .ok_or_else(|| format!("Parameter {field_name:?} must be an integer"))?;
                if field.has_min && v < field.min_i64 {
                    return Err(format!(
                        "Parameter {field_name:?} value {v} < min {}",
                        field.min_i64
                    ));
                }
                if field.has_max && v > field.max_i64 {
                    return Err(format!(
                        "Parameter {field_name:?} value {v} > max {}",
                        field.max_i64
                    ));
                }
                entry.int_val = v;
            }
            ParamType::Float => {
                let num = raw_val
                    .as_f64()
                    .ok_or_else(|| format!("Parameter {field_name:?} must be a number"))?;
                let v = num as f32;
                if !num.is_finite() || !v.is_finite() {
                    return Err(format!("Parameter {field_name:?} must be a finite float"));
                }
                if field.has_min && v < field.min_f32 {
                    return Err(format!(
                        "Parameter {field_name:?} value {v} < min {}",
                        field.min_f32
                    ));
                }
                if field.has_max && v > field.max_f32 {
                    return Err(format!(
                        "Parameter {field_name:?} value {v} > max {}",
                        field.max_f32
                    ));
                }
                entry.float_val = v;
            }
            ParamType::Str => {
                let s = raw_val
                    .as_str()
                    .ok_or_else(|| format!("Parameter {field_name:?} must be a string"))?;
                let c = CString::new(s)
                    .map_err(|_| format!("NUL byte in string parameter {field_name:?}"))?;
                entry.str_val = c.as_ptr();
                cstrings.push(c);
            }
            ParamType::ResourcePath => {
                let s = raw_val
                    .as_str()
                    .ok_or_else(|| format!("Parameter {field_name:?} must be a resource path string"))?;
                let c = validate_resource_path(s, field_name)?;
                entry.str_val = c.as_ptr();
                cstrings.push(c);
            }
            ParamType::IntArray => {
                let arr = raw_val
                    .as_array()
                    .ok_or_else(|| format!("Parameter {field_name:?} must be an integer array"))?;
                let mut out = Vec::with_capacity(arr.len());
                for item in arr {
                    let n = item
                        .as_i64()
                        .and_then(|v| i32::try_from(v).ok())
                        .ok_or_else(|| {
                            format!("Parameter {field_name:?} contains non-i32 array element")
                        })?;
                    out.push(n);
                }
                let boxed = out.into_boxed_slice();
                entry.len = boxed.len();
                entry.ptr = if boxed.is_empty() {
                    core::ptr::null()
                } else {
                    boxed.as_ptr().cast()
                };
                int_arrays.push(boxed);
            }
            ParamType::FloatArray => {
                let arr = raw_val
                    .as_array()
                    .ok_or_else(|| format!("Parameter {field_name:?} must be a float array"))?;
                let mut out = Vec::with_capacity(arr.len());
                for item in arr {
                    let num = item.as_f64().ok_or_else(|| {
                        format!("Parameter {field_name:?} contains non-numeric array element")
                    })?;
                    let v = num as f32;
                    if !num.is_finite() || !v.is_finite() {
                        return Err(format!(
                            "Parameter {field_name:?} contains non-finite float element"
                        ));
                    }
                    out.push(v);
                }
                let boxed = out.into_boxed_slice();
                entry.len = boxed.len();
                entry.ptr = if boxed.is_empty() {
                    core::ptr::null()
                } else {
                    boxed.as_ptr().cast()
                };
                float_arrays.push(boxed);
            }
            ParamType::StrArray => {
                let arr = raw_val
                    .as_array()
                    .ok_or_else(|| format!("Parameter {field_name:?} must be a string array"))?;
                let mut ptrs = Vec::with_capacity(arr.len());
                for item in arr {
                    let s = item.as_str().ok_or_else(|| {
                        format!("Parameter {field_name:?} contains non-string array element")
                    })?;
                    let c = CString::new(s).map_err(|_| {
                        format!("NUL byte in string array parameter {field_name:?}")
                    })?;
                    ptrs.push(c.as_ptr());
                    cstrings.push(c);
                }
                let boxed = ptrs.into_boxed_slice();
                entry.len = boxed.len();
                entry.ptr = if boxed.is_empty() {
                    core::ptr::null()
                } else {
                    boxed.as_ptr().cast()
                };
                str_arrays.push(boxed);
            }
            ParamType::RawJson => {
                let encoded = serde_json::to_vec(raw_val).map_err(|e| {
                    format!("Failed serializing RawJson parameter {field_name:?}: {e}")
                })?;
                let boxed = encoded.into_boxed_slice();
                entry.len = boxed.len();
                entry.ptr = if boxed.is_empty() {
                    core::ptr::null()
                } else {
                    boxed.as_ptr().cast()
                };
                byte_arrays.push(boxed);
            }
        }
        values.push(entry);
    }

    let raw_json = serde_json::to_vec(params)
        .map_err(|e| format!("Failed serializing effect params object: {e}"))?;

    Ok(CompiledParams {
        _cstrings: cstrings,
        _int_arrays: int_arrays,
        _float_arrays: float_arrays,
        _str_arrays: str_arrays,
        _byte_arrays: byte_arrays,
        raw_json,
        values,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn validates_all_param_types_defaults_and_ranges() {
        static SCHEMA: &[ParamField] = &[
            ParamField::optional(c"enabled", ParamType::Bool).with_default_bool(true),
            ParamField::required(c"level", ParamType::Int).with_int_range(1, 3),
            ParamField::optional(c"scale", ParamType::Float)
                .with_float_range(0.1, 10.0)
                .with_default_float(1.5),
            ParamField::optional(c"label", ParamType::Str).with_default_str(c"default_lbl"),
            ParamField::required(c"bank", ParamType::ResourcePath),
            ParamField::optional(c"groups", ParamType::IntArray),
            ParamField::optional(c"offset", ParamType::FloatArray),
            ParamField::optional(c"tags", ParamType::StrArray),
            ParamField::optional(c"extra", ParamType::RawJson),
        ];

        let obj = json!({
            "level": 3,
            "bank": "sound\\se\\pl\\custom\\trial",
            "groups": [1, 2, 4],
            "offset": [10, -2.5, 0.0],
            "tags": ["fire", "charge"],
            "extra": {"nested": [1, true, null]}
        })
        .as_object()
        .unwrap()
        .clone();

        let compiled = validate_and_compile_params(SCHEMA, false, &obj).unwrap();
        let view = compiled.as_param_view();
        assert_eq!(view.get_bool(c"enabled"), Some(true));
        assert_eq!(view.get_int(c"level"), Some(3));
        assert_eq!(view.get_f32(c"scale"), Some(1.5));
        assert_eq!(view.get_cstr(c"label"), Some(c"default_lbl"));
        assert_eq!(view.get_cstr(c"bank"), Some(c"sound\\se\\pl\\custom\\trial"));
        assert_eq!(view.get_i32_slice(c"groups"), Some(&[1, 2, 4][..]));
        assert_eq!(view.get_f32_slice(c"offset"), Some(&[10.0, -2.5, 0.0][..]));
        let tags = view.get_str_slice(c"tags").unwrap();
        assert_eq!(tags.len(), 2);
        assert_eq!(unsafe { CStr::from_ptr(tags[0]) }, c"fire");
        assert_eq!(unsafe { CStr::from_ptr(tags[1]) }, c"charge");
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(view.get_raw_json_field(c"extra").unwrap())
                .unwrap(),
            json!({"nested": [1, true, null]})
        );
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(view.raw_json()).unwrap(),
            serde_json::Value::Object(obj)
        );
    }

    #[test]
    fn rejects_invalid_types_ranges_unknown_and_paths() {
        static SCHEMA: &[ParamField] = &[
            ParamField::required(c"lv", ParamType::Int).with_int_range(1, 3),
            ParamField::optional(c"ratio", ParamType::Float).with_float_range(0.0, 1.0),
            ParamField::optional(c"path", ParamType::ResourcePath),
        ];

        let bad_missing = json!({}).as_object().unwrap().clone();
        assert!(validate_and_compile_params(SCHEMA, false, &bad_missing).is_err());

        let bad_float_as_int = json!({"lv": 2.0}).as_object().unwrap().clone();
        assert!(validate_and_compile_params(SCHEMA, false, &bad_float_as_int).is_err());

        let bad_int_range = json!({"lv": 4}).as_object().unwrap().clone();
        assert!(validate_and_compile_params(SCHEMA, false, &bad_int_range).is_err());

        let bad_float_range = json!({"lv": 1, "ratio": 1.5}).as_object().unwrap().clone();
        assert!(validate_and_compile_params(SCHEMA, false, &bad_float_range).is_err());

        let bad_unknown = json!({"lv": 1, "extra": 123}).as_object().unwrap().clone();
        assert!(validate_and_compile_params(SCHEMA, false, &bad_unknown).is_err());
        assert!(validate_and_compile_params(SCHEMA, true, &bad_unknown).is_ok());

        let bad_empty_path = json!({"lv": 1, "path": ""}).as_object().unwrap().clone();
        assert!(validate_and_compile_params(SCHEMA, false, &bad_empty_path).is_err());

        let bad_non_ascii_path = json!({"lv": 1, "path": "sfx/中文"}).as_object().unwrap().clone();
        assert!(validate_and_compile_params(SCHEMA, false, &bad_non_ascii_path).is_err());

        let long_path = "a".repeat(128);
        let bad_long_path = json!({"lv": 1, "path": long_path}).as_object().unwrap().clone();
        assert!(validate_and_compile_params(SCHEMA, false, &bad_long_path).is_err());
    }

    #[test]
    fn resolves_chained_presets_with_overrides_null_clear_and_cycles() {
        let mut store = PresetStore::default();
        assert!(
            store
                .insert(
                    String::from("base"),
                    Binding {
                        target_ref: BindingRef::Template(String::from("my:tpl")),
                        params: json!({"a": 1, "b": "base", "opt": 99})
                            .as_object()
                            .unwrap()
                            .clone(),
                    }
                )
                .unwrap()
        );
        // Identical duplicate is idempotent (false), conflicting duplicate errors.
        assert!(
            !store
                .insert(
                    String::from("base"),
                    Binding {
                        target_ref: BindingRef::Template(String::from("my:tpl")),
                        params: json!({"a": 1, "b": "base", "opt": 99})
                            .as_object()
                            .unwrap()
                            .clone(),
                    }
                )
                .unwrap()
        );
        assert!(
            store
                .insert(
                    String::from("base"),
                    Binding {
                        target_ref: BindingRef::Template(String::from("my:tpl")),
                        params: json!({"a": 2}).as_object().unwrap().clone(),
                    }
                )
                .is_err()
        );

        // Chained preset inserted before its parent ("child" -> "future" not yet inserted).
        store
            .insert(
                String::from("child"),
                Binding {
                    target_ref: BindingRef::Preset(String::from("future")),
                    params: json!({"b": "child", "c": true}).as_object().unwrap().clone(),
                },
            )
            .unwrap();

        let binding = Binding {
            target_ref: BindingRef::Preset(String::from("child")),
            params: json!({"opt": null, "d": 5}).as_object().unwrap().clone(),
        };
        // Missing "future" returns Ok(None) for deferred resolution.
        assert_eq!(store.resolve(&binding).unwrap(), None);

        store
            .insert(
                String::from("future"),
                Binding {
                    target_ref: BindingRef::Preset(String::from("base")),
                    params: json!({"a": 2}).as_object().unwrap().clone(),
                },
            )
            .unwrap();

        let (tpl, merged) = store.resolve(&binding).unwrap().unwrap();
        assert_eq!(tpl, "my:tpl");
        assert_eq!(
            serde_json::Value::Object(merged),
            json!({"a": 2, "b": "child", "c": true, "d": 5})
        );

        // Cycle check.
        store
            .insert(
                String::from("cyc1"),
                Binding {
                    target_ref: BindingRef::Preset(String::from("cyc2")),
                    params: serde_json::Map::new(),
                },
            )
            .unwrap();
        store
            .insert(
                String::from("cyc2"),
                Binding {
                    target_ref: BindingRef::Preset(String::from("cyc1")),
                    params: serde_json::Map::new(),
                },
            )
            .unwrap();
        let cyc_binding = Binding {
            target_ref: BindingRef::Preset(String::from("cyc1")),
            params: serde_json::Map::new(),
        };
        assert!(store.resolve(&cyc_binding).is_err());

        // Depth limit check (> 8).
        for i in 0..9 {
            let next = if i == 0 {
                BindingRef::Template(String::from("my:tpl"))
            } else {
                BindingRef::Preset(format!("d{}", i - 1))
            };
            store
                .insert(
                    format!("d{i}"),
                    Binding {
                        target_ref: next,
                        params: serde_json::Map::new(),
                    },
                )
                .unwrap();
        }
        let deep_binding = Binding {
            target_ref: BindingRef::Preset(String::from("d8")),
            params: serde_json::Map::new(),
        };
        assert!(store.resolve(&deep_binding).is_err());

        // Auto shorthand: matches registered preset first, else registered template, else None.
        let auto_tpl = Binding {
            target_ref: BindingRef::Auto(String::from("mhgu:bladescale")),
            params: json!({"restore": 8}).as_object().unwrap().clone(),
        };
        assert_eq!(store.resolve_with_templates(&auto_tpl, |_| false).unwrap(), None);
        let (tpl_name, params) = store
            .resolve_with_templates(&auto_tpl, |n| n == "mhgu:bladescale")
            .unwrap()
            .unwrap();
        assert_eq!(tpl_name, "mhgu:bladescale");
        assert_eq!(serde_json::Value::Object(params), json!({"restore": 8}));

        let auto_preset = Binding {
            target_ref: BindingRef::Auto(String::from("base")),
            params: json!({"b": "auto"}).as_object().unwrap().clone(),
        };
        let (tpl_name, params) = store
            .resolve_with_templates(&auto_preset, |_| true)
            .unwrap()
            .unwrap();
        assert_eq!(tpl_name, "my:tpl");
        assert_eq!(
            serde_json::Value::Object(params),
            json!({"a": 1, "b": "auto", "opt": 99})
        );
    }
}
