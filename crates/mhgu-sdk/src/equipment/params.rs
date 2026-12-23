//! Parameter schemas and read-only views shared by both template types.
use core::{
    ffi::{CStr, c_char, c_void},
    slice,
};

/// Supported schema field types validated by `mhgu-sdk-runtime`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ParamType {
    Bool = 0,
    Int = 1,
    Float = 2,
    Str = 3,
    ResourcePath = 4,
    IntArray = 5,
    FloatArray = 6,
    StrArray = 7,
    RawJson = 8,
}

/// Static declaration of one template parameter field.
#[derive(Clone, Copy)]
#[repr(C)]
pub struct ParamField {
    pub name: *const c_char,
    pub ty: ParamType,
    pub required: bool,
    pub has_min: bool,
    pub has_max: bool,
    pub has_default: bool,
    pub _pad: [u8; 3],
    pub min_i64: i64,
    pub max_i64: i64,
    pub min_f32: f32,
    pub max_f32: f32,
    pub default_bool: bool,
    pub _pad2: [u8; 3],
    pub default_i64: i64,
    pub default_f32: f32,
    pub default_str: *const c_char,
}

// SAFETY: `ParamField` only contains static C string pointers and scalar POD metadata.
unsafe impl Sync for ParamField {}

impl ParamField {
    const fn base(name: &'static CStr, ty: ParamType, required: bool) -> Self {
        Self {
            name: name.as_ptr(),
            ty,
            required,
            has_min: false,
            has_max: false,
            has_default: false,
            _pad: [0; 3],
            min_i64: 0,
            max_i64: 0,
            min_f32: 0.0,
            max_f32: 0.0,
            default_bool: false,
            _pad2: [0; 3],
            default_i64: 0,
            default_f32: 0.0,
            default_str: core::ptr::null(),
        }
    }

    pub const fn required(name: &'static CStr, ty: ParamType) -> Self {
        Self::base(name, ty, true)
    }

    pub const fn optional(name: &'static CStr, ty: ParamType) -> Self {
        Self::base(name, ty, false)
    }

    pub const fn with_int_range(mut self, min: i64, max: i64) -> Self {
        self.has_min = true;
        self.has_max = true;
        self.min_i64 = min;
        self.max_i64 = max;
        self
    }

    pub const fn with_float_range(mut self, min: f32, max: f32) -> Self {
        self.has_min = true;
        self.has_max = true;
        self.min_f32 = min;
        self.max_f32 = max;
        self
    }

    pub const fn with_default_bool(mut self, v: bool) -> Self {
        self.has_default = true;
        self.default_bool = v;
        self
    }

    pub const fn with_default_int(mut self, v: i64) -> Self {
        self.has_default = true;
        self.default_i64 = v;
        self
    }

    pub const fn with_default_float(mut self, v: f32) -> Self {
        self.has_default = true;
        self.default_f32 = v;
        self
    }

    pub const fn with_default_str(mut self, v: &'static CStr) -> Self {
        self.has_default = true;
        self.default_str = v.as_ptr();
        self
    }
}

/// Validated value entry passed inside [`ParamView`] during `instantiate`.
#[derive(Clone, Copy)]
#[repr(C)]
pub struct ParamValue {
    pub name: *const c_char,
    pub ty: ParamType,
    pub present: bool,
    pub _pad: [u8; 2],
    pub bool_val: bool,
    pub _pad2: [u8; 3],
    pub int_val: i64,
    pub float_val: f32,
    pub str_val: *const c_char,
    pub ptr: *const c_void,
    pub len: usize,
}

/// Read-only view of validated parameters passed to a template constructor.
///
/// # Lifetime
/// Borrowed strings, slices, and JSON byte spans inside `ParamView` are owned by
/// `mhgu-sdk-runtime` and are only guaranteed valid for the duration of the
/// `instantiate` call. Plugins must copy/clone any retained strings or arrays into
/// their own storage before returning.
#[repr(C)]
pub struct ParamView {
    pub values: *const ParamValue,
    pub count: usize,
    pub raw_json_ptr: *const u8,
    pub raw_json_len: usize,
}

impl ParamView {
    fn values(&self) -> &[ParamValue] {
        if self.values.is_null() || self.count == 0 {
            &[]
        } else {
            unsafe { slice::from_raw_parts(self.values, self.count) }
        }
    }

    fn find(&self, name: &CStr) -> Option<&ParamValue> {
        self.values()
            .iter()
            .find(|v| v.present && !v.name.is_null() && unsafe { CStr::from_ptr(v.name) } == name)
    }

    pub fn get_bool(&self, name: &CStr) -> Option<bool> {
        let v = self.find(name)?;
        (v.ty == ParamType::Bool).then_some(v.bool_val)
    }

    pub fn get_int(&self, name: &CStr) -> Option<i64> {
        let v = self.find(name)?;
        (v.ty == ParamType::Int).then_some(v.int_val)
    }

    pub fn get_f32(&self, name: &CStr) -> Option<f32> {
        let v = self.find(name)?;
        (v.ty == ParamType::Float).then_some(v.float_val)
    }

    pub fn get_cstr(&self, name: &CStr) -> Option<&CStr> {
        let v = self.find(name)?;
        if matches!(v.ty, ParamType::Str | ParamType::ResourcePath) && !v.str_val.is_null() {
            Some(unsafe { CStr::from_ptr(v.str_val) })
        } else {
            None
        }
    }

    pub fn get_i32_slice(&self, name: &CStr) -> Option<&[i32]> {
        let v = self.find(name)?;
        if v.ty != ParamType::IntArray {
            return None;
        }
        if v.len == 0 {
            Some(&[])
        } else if !v.ptr.is_null() {
            Some(unsafe { slice::from_raw_parts(v.ptr.cast::<i32>(), v.len) })
        } else {
            None
        }
    }

    pub fn get_f32_slice(&self, name: &CStr) -> Option<&[f32]> {
        let v = self.find(name)?;
        if v.ty != ParamType::FloatArray {
            return None;
        }
        if v.len == 0 {
            Some(&[])
        } else if !v.ptr.is_null() {
            Some(unsafe { slice::from_raw_parts(v.ptr.cast::<f32>(), v.len) })
        } else {
            None
        }
    }

    pub fn get_str_slice(&self, name: &CStr) -> Option<&[*const c_char]> {
        let v = self.find(name)?;
        if v.ty != ParamType::StrArray {
            return None;
        }
        if v.len == 0 {
            Some(&[])
        } else if !v.ptr.is_null() {
            Some(unsafe { slice::from_raw_parts(v.ptr.cast::<*const c_char>(), v.len) })
        } else {
            None
        }
    }

    pub fn get_raw_json_field(&self, name: &CStr) -> Option<&[u8]> {
        let v = self.find(name)?;
        if v.ty != ParamType::RawJson {
            return None;
        }
        if v.len == 0 {
            Some(&[])
        } else if !v.ptr.is_null() {
            Some(unsafe { slice::from_raw_parts(v.ptr.cast::<u8>(), v.len) })
        } else {
            None
        }
    }

    pub fn raw_json(&self) -> &[u8] {
        if self.raw_json_ptr.is_null() || self.raw_json_len == 0 {
            &[]
        } else {
            unsafe { slice::from_raw_parts(self.raw_json_ptr, self.raw_json_len) }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn param_field_and_view_getters() {
        let field = ParamField::optional(c"charge", ParamType::Int)
            .with_int_range(1, 3)
            .with_default_int(2);
        assert!(!field.required);
        assert!(field.has_min && field.has_max && field.has_default);
        assert_eq!((field.min_i64, field.max_i64, field.default_i64), (1, 3, 2));

        let ints = [10i32, 20i32];
        let floats = [1.5f32, -2.0f32];
        let strs = [c"a".as_ptr(), c"b".as_ptr()];
        let raw_sub = br#"{"nested":1}"#;
        let full_raw = br#"{"flag":true}"#;
        let values = [
            ParamValue {
                name: c"flag".as_ptr(),
                ty: ParamType::Bool,
                present: true,
                _pad: [0; 2],
                bool_val: true,
                _pad2: [0; 3],
                int_val: 0,
                float_val: 0.0,
                str_val: core::ptr::null(),
                ptr: core::ptr::null(),
                len: 0,
            },
            ParamValue {
                name: c"count".as_ptr(),
                ty: ParamType::Int,
                present: true,
                _pad: [0; 2],
                bool_val: false,
                _pad2: [0; 3],
                int_val: 42,
                float_val: 0.0,
                str_val: core::ptr::null(),
                ptr: core::ptr::null(),
                len: 0,
            },
            ParamValue {
                name: c"scale".as_ptr(),
                ty: ParamType::Float,
                present: true,
                _pad: [0; 2],
                bool_val: false,
                _pad2: [0; 3],
                int_val: 0,
                float_val: 2.5,
                str_val: core::ptr::null(),
                ptr: core::ptr::null(),
                len: 0,
            },
            ParamValue {
                name: c"bank".as_ptr(),
                ty: ParamType::ResourcePath,
                present: true,
                _pad: [0; 2],
                bool_val: false,
                _pad2: [0; 3],
                int_val: 0,
                float_val: 0.0,
                str_val: c"sound\\se\\custom".as_ptr(),
                ptr: core::ptr::null(),
                len: 0,
            },
            ParamValue {
                name: c"groups".as_ptr(),
                ty: ParamType::IntArray,
                present: true,
                _pad: [0; 2],
                bool_val: false,
                _pad2: [0; 3],
                int_val: 0,
                float_val: 0.0,
                str_val: core::ptr::null(),
                ptr: ints.as_ptr().cast(),
                len: ints.len(),
            },
            ParamValue {
                name: c"offset".as_ptr(),
                ty: ParamType::FloatArray,
                present: true,
                _pad: [0; 2],
                bool_val: false,
                _pad2: [0; 3],
                int_val: 0,
                float_val: 0.0,
                str_val: core::ptr::null(),
                ptr: floats.as_ptr().cast(),
                len: floats.len(),
            },
            ParamValue {
                name: c"tags".as_ptr(),
                ty: ParamType::StrArray,
                present: true,
                _pad: [0; 2],
                bool_val: false,
                _pad2: [0; 3],
                int_val: 0,
                float_val: 0.0,
                str_val: core::ptr::null(),
                ptr: strs.as_ptr().cast(),
                len: strs.len(),
            },
            ParamValue {
                name: c"extra".as_ptr(),
                ty: ParamType::RawJson,
                present: true,
                _pad: [0; 2],
                bool_val: false,
                _pad2: [0; 3],
                int_val: 0,
                float_val: 0.0,
                str_val: core::ptr::null(),
                ptr: raw_sub.as_ptr().cast(),
                len: raw_sub.len(),
            },
            ParamValue {
                name: c"absent".as_ptr(),
                ty: ParamType::Int,
                present: false,
                _pad: [0; 2],
                bool_val: false,
                _pad2: [0; 3],
                int_val: 99,
                float_val: 0.0,
                str_val: core::ptr::null(),
                ptr: core::ptr::null(),
                len: 0,
            },
        ];
        let view = ParamView {
            values: values.as_ptr(),
            count: values.len(),
            raw_json_ptr: full_raw.as_ptr(),
            raw_json_len: full_raw.len(),
        };
        assert_eq!(view.get_bool(c"flag"), Some(true));
        assert_eq!(view.get_int(c"count"), Some(42));
        assert_eq!(view.get_f32(c"scale"), Some(2.5));
        assert_eq!(view.get_cstr(c"bank"), Some(c"sound\\se\\custom"));
        assert_eq!(view.get_i32_slice(c"groups"), Some(&[10, 20][..]));
        assert_eq!(view.get_f32_slice(c"offset"), Some(&[1.5, -2.0][..]));
        assert_eq!(view.get_str_slice(c"tags").unwrap().len(), 2);
        assert_eq!(view.get_raw_json_field(c"extra"), Some(&raw_sub[..]));
        assert_eq!(view.raw_json(), &full_raw[..]);
        assert_eq!(view.get_int(c"absent"), None);
        assert_eq!(view.get_bool(c"count"), None);
    }
}
