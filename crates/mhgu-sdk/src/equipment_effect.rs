//! Plugin-defined and built-in equipment effect template registry (`mhgu::EquipmentEffectV1`).
//!
//! Effect templates can only be bound to newly added equipment entries (newly added
//! native weapons, newly added armor series/parts, and extended weapons `>= 16`).
//! Content plugins declare a static [`ParamField`] schema and register an [`EffectTemplate`]
//! with [`EquipmentEffectRegistry::register_template`], or rely on the built-in `mhgu:*`
//! templates implemented in `mhgu-sdk-runtime`.

use crate::{
    armor::ArmorPart,
    weapon::{EquipmentId, WeaponKind},
};
use core::{
    ffi::{CStr, c_char, c_void},
    slice,
};

/// Equipment category targeted by an effect binding.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum EquipmentTargetKind {
    NativeWeapon = 0,
    ExtendedWeapon = 1,
    ArmorPart = 2,
}

/// Canonical identifier of a newly added weapon or armor target.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(C)]
pub struct EquipmentTarget {
    pub kind: EquipmentTargetKind,
    /// `WeaponKind::gu_id()` for `NativeWeapon`, `ArmorPart::table_index()` (`0..=4`)
    /// or `0xFF` (all parts) for `ArmorPart`, and `0` for `ExtendedWeapon`.
    pub sub_kind: u8,
    /// Resolved `mIndex` for `NativeWeapon`, `EquipmentId::get()` for `ExtendedWeapon`,
    /// or resolved armor series index for `ArmorPart`.
    pub id: u16,
    /// Configured `model_id` for `NativeWeapon` / `ArmorPart`, or `0` for `ExtendedWeapon`.
    pub model_id: u16,
    pub _pad: u16,
}

impl EquipmentTarget {
    pub const fn native_weapon(kind: WeaponKind, index: u16, model_id: u16) -> Self {
        Self {
            kind: EquipmentTargetKind::NativeWeapon,
            sub_kind: kind.gu_id(),
            id: index,
            model_id,
            _pad: 0,
        }
    }

    pub const fn extended_weapon(id: EquipmentId) -> Self {
        Self {
            kind: EquipmentTargetKind::ExtendedWeapon,
            sub_kind: 0,
            id: id.get(),
            model_id: 0,
            _pad: 0,
        }
    }

    pub const fn armor_part(series: u16, part: Option<ArmorPart>, model_id: u16) -> Self {
        let sub_kind = match part {
            Some(p) => p as u8,
            None => 0xFF,
        };
        Self {
            kind: EquipmentTargetKind::ArmorPart,
            sub_kind,
            id: series,
            model_id,
            _pad: 0,
        }
    }

    /// Key tuple ignoring `model_id` and `_pad` for cross-lookup consistency.
    pub const fn key(self) -> (u8, u8, u16) {
        (self.kind as u8, self.sub_kind, self.id)
    }
}

/// Runtime-assigned identifier for a registered [`EffectTemplate`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(transparent)]
pub struct TemplateId(pub u32);

impl TemplateId {
    pub const NONE: Self = Self(0);

    pub const fn new(raw: u32) -> Option<Self> {
        if raw == 0 { None } else { Some(Self(raw)) }
    }

    pub const fn get(self) -> u32 {
        self.0
    }
}

/// Opaque per-equipment plugin instance handle returned by `instantiate` (`0` = rejected).
pub type InstanceHandle = usize;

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

/// Read-only view of validated parameters passed to `EffectTemplate::instantiate`.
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
        self.values().iter().find(|v| {
            v.present && !v.name.is_null() && unsafe { CStr::from_ptr(v.name) } == name
        })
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

/// Bit positions used by GU 1.4 in `uPlWeapon + 5088` (`native_states`) and synthesized
/// for extended weapons in `PartUpdateContext`.
pub mod native_state {
    pub const SHEATHED: u8 = 0;
    pub const DRAWN: u8 = 1;
    pub const PREVIEW: u8 = 2;
    pub const LOBBY: u8 = 3;
    /// Switch Axe (`w08`, `sub_311A24`) / Charge Blade (`w14`) phial/gauge state bits (`4`, `5`, `42`).
    pub const SPIRIT_RED: u8 = 4;
    pub const SPIRIT_BASE: u8 = 5;
    pub const CHARGE_NONE: u8 = 9;
    pub const CHARGE_1: u8 = 10;
    pub const CHARGE_2: u8 = 11;
    pub const CHARGE_3: u8 = 12;
    pub const FORM_AXE: u8 = 13;
    pub const FORM_SWORD: u8 = 14;
    /// Long Sword (`w07`, `sub_310AC0`) non-glow spirit state bit (`20`) and spirit glow bit (`23`).
    pub const LS_SPIRIT_BASE: u8 = 20;
    pub const LS_SPIRIT_GLOW: u8 = 23;
    pub const DB_DEMON: u8 = 24;
    pub const DB_ARCHDEMON: u8 = 25;
    pub const CB_SHIELD_RED: u8 = 39;
    pub const CB_SHIELD_NONE: u8 = 40;
    /// Switch Axe (`w08`, `sub_311A24`) sword/amp visual bit `42` (historical constant name retained).
    pub const LS_SPIRIT_YELLOW: u8 = 42;
}

/// Snapshot passed to [`EffectTemplate::on_part_update`] on GU's game thread.
#[derive(Clone, Copy)]
#[repr(C)]
pub struct PartUpdateContext {
    pub actor: u32,
    pub part: u32,
    pub target: EquipmentTarget,
    pub part_slot: u8,
    pub role: u8,
    pub drawn: bool,
    pub is_quest: bool,
    pub native_states: u64,
    pub prev_states: u64,
    pub motion_id: u32,
    pub delta_frames: f32,
    pub custom_states: u32,
}

impl PartUpdateContext {
    pub const fn state_active(&self, bit: u8) -> bool {
        bit < 64 && (self.native_states & (1u64 << bit)) != 0
    }

    pub const fn state_entered(&self, bit: u8) -> bool {
        bit < 64
            && (self.native_states & (1u64 << bit)) != 0
            && (self.prev_states & (1u64 << bit)) == 0
    }

    pub const fn state_exited(&self, bit: u8) -> bool {
        bit < 64
            && (self.native_states & (1u64 << bit)) == 0
            && (self.prev_states & (1u64 << bit)) != 0
    }

    pub const fn matches_states(
        &self,
        native_mask: u64,
        custom_mask: u32,
        match_all: bool,
    ) -> bool {
        if native_mask == 0 && custom_mask == 0 {
            return true;
        }
        if match_all {
            (self.native_states & native_mask) == native_mask
                && (self.custom_states & custom_mask) == custom_mask
        } else {
            (self.native_states & native_mask) != 0 || (self.custom_states & custom_mask) != 0
        }
    }
}

/// Process-lifetime equipment effect template descriptor registered by plugins or built-ins.
#[repr(C)]
pub struct EffectTemplate {
    pub name: *const c_char,
    pub schema: *const ParamField,
    pub schema_len: usize,
    pub allow_unknown_fields: bool,
    pub _pad: [u8; 3],
    pub instantiate: unsafe extern "C" fn(EquipmentTarget, *const ParamView) -> InstanceHandle,
    pub on_preload: Option<unsafe extern "C" fn(InstanceHandle, u32)>,
    pub on_attach: Option<unsafe extern "C" fn(InstanceHandle, u32, u32, EquipmentTarget, u8)>,
    pub on_part_update: Option<unsafe extern "C" fn(InstanceHandle, *const PartUpdateContext)>,
    pub on_detach: Option<unsafe extern "C" fn(InstanceHandle, u32, u32)>,
    pub on_particle_release: Option<unsafe extern "C" fn(InstanceHandle, u32)>,
    pub resolve_arc: Option<unsafe extern "C" fn(InstanceHandle, u32, u32, u32) -> *const c_char>,
}

// SAFETY: `EffectTemplate` carries process-lifetime C strings, schema slices, and fn pointers.
unsafe impl Sync for EffectTemplate {}

impl EffectTemplate {
    pub const fn new(
        name: &'static CStr,
        schema: &'static [ParamField],
        instantiate: unsafe extern "C" fn(EquipmentTarget, *const ParamView) -> InstanceHandle,
    ) -> Self {
        Self {
            name: name.as_ptr(),
            schema: schema.as_ptr(),
            schema_len: schema.len(),
            allow_unknown_fields: false,
            _pad: [0; 3],
            instantiate,
            on_preload: None,
            on_attach: None,
            on_part_update: None,
            on_detach: None,
            on_particle_release: None,
            resolve_arc: None,
        }
    }
}

/// Custom weapon-state bitmask callback registered per custom `WeaponId`.
pub type StateProviderFn = extern "C" fn(actor: u32) -> u32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegisterError {
    Conflict,
    Invalid,
    NotFound,
}

#[cfg(all(target_arch = "arm", target_endian = "little"))]
mod runtime {
    use super::*;
    use crate::service;
    use core::marker::PhantomData;

    const SERVICE: service::Endpoint<ServiceV1> =
        service::Endpoint::new(c"mhgu::EquipmentEffectV1", *b"EEF1");

    #[doc(hidden)]
    #[repr(C)]
    pub struct ServiceV1 {
        pub register_template: unsafe extern "C" fn(*const EffectTemplate, *mut u32) -> i32,
        pub bind_state_provider: unsafe extern "C" fn(u16, StateProviderFn) -> i32,
        pub resolve_for_actor: unsafe extern "C" fn(u32, u32) -> InstanceHandle,
        pub resolve_for_target: unsafe extern "C" fn(EquipmentTarget, u32) -> InstanceHandle,
        pub attach_json:
            unsafe extern "C" fn(EquipmentTarget, *const c_char, *const u8, usize, bool) -> i32,
        pub register_preset_json: unsafe extern "C" fn(
            *const c_char,
            *const c_char,
            *const u8,
            usize,
            bool,
        ) -> i32,
    }

    #[doc(hidden)]
    pub unsafe fn publish(api: &'static ServiceV1) -> bool {
        unsafe { SERVICE.publish(api) }
    }

    service::startup_queue!(
        SERVICE,
        c"mhgu::EquipmentEffectStartupV1",
        b"EES1",
        "Run a plugin's equipment effect template setup once `mhgu-sdk-runtime` is ready.",
        "# Safety\nProvider only. Call after publishing `ServiceV1` on the init thread."
    );

    /// Game-thread handle to the equipment effect template registry (`EEF1`).
    #[derive(Clone, Copy)]
    pub struct EquipmentEffectRegistry(&'static ServiceV1, PhantomData<*const ()>);

    impl EquipmentEffectRegistry {
        pub fn current() -> Option<Self> {
            unsafe { SERVICE.find_on_game_thread() }.map(|api| Self(api, PhantomData))
        }

        pub fn register_template(
            &self,
            template: &'static EffectTemplate,
        ) -> Result<TemplateId, RegisterError> {
            let mut raw = 0u32;
            match unsafe { (self.0.register_template)(template, &mut raw) } {
                0 => TemplateId::new(raw).ok_or(RegisterError::Invalid),
                1 => Err(RegisterError::Conflict),
                3 => Err(RegisterError::NotFound),
                _ => Err(RegisterError::Invalid),
            }
        }

        pub fn bind_state_provider(
            &self,
            weapon_id: u16,
            provider: StateProviderFn,
        ) -> Result<(), RegisterError> {
            match unsafe { (self.0.bind_state_provider)(weapon_id, provider) } {
                0 => Ok(()),
                1 => Err(RegisterError::Conflict),
                3 => Err(RegisterError::NotFound),
                _ => Err(RegisterError::Invalid),
            }
        }

        /// Resolve the active template instance bound to `actor`'s equipped weapon.
        ///
        /// # Safety
        /// `actor` must be a live GU hunter on the game thread.
        pub unsafe fn resolve_for_actor(
            &self,
            actor: u32,
            template: TemplateId,
        ) -> Option<InstanceHandle> {
            let handle = unsafe { (self.0.resolve_for_actor)(actor, template.get()) };
            (handle != 0).then_some(handle)
        }

        pub fn resolve_for_target(
            &self,
            target: EquipmentTarget,
            template: TemplateId,
        ) -> Option<InstanceHandle> {
            let handle = unsafe { (self.0.resolve_for_target)(target, template.get()) };
            (handle != 0).then_some(handle)
        }

        pub fn attach_json(
            &self,
            target: EquipmentTarget,
            template_or_preset: &CStr,
            params_json: &[u8],
            is_preset: bool,
        ) -> Result<(), RegisterError> {
            let ptr = if params_json.is_empty() {
                core::ptr::null()
            } else {
                params_json.as_ptr()
            };
            match unsafe {
                (self.0.attach_json)(
                    target,
                    template_or_preset.as_ptr(),
                    ptr,
                    params_json.len(),
                    is_preset,
                )
            } {
                0 => Ok(()),
                1 => Err(RegisterError::Conflict),
                3 => Err(RegisterError::NotFound),
                _ => Err(RegisterError::Invalid),
            }
        }

        pub fn register_preset_json(
            &self,
            preset_name: &CStr,
            target_template_or_preset: &CStr,
            params_json: &[u8],
            target_is_preset: bool,
        ) -> Result<(), RegisterError> {
            let ptr = if params_json.is_empty() {
                core::ptr::null()
            } else {
                params_json.as_ptr()
            };
            match unsafe {
                (self.0.register_preset_json)(
                    preset_name.as_ptr(),
                    target_template_or_preset.as_ptr(),
                    ptr,
                    params_json.len(),
                    target_is_preset,
                )
            } {
                0 => Ok(()),
                1 => Err(RegisterError::Conflict),
                3 => Err(RegisterError::NotFound),
                _ => Err(RegisterError::Invalid),
            }
        }
    }

    /// GU 1.4 native part draw-group, material animation, skeletal gimmick, audio,
    /// and particle primitives shared by built-in templates and third-party plugins.
    pub mod part_fx {
        use crate::{
            character::Character,
            memory::{Field, Object, entry, singleton},
            particle,
        };

        core::arch::global_asm!(
            ".syntax unified",
            ".arm",
            ".fpu vfpv3",
            ".text",
            ".align 2",
            ".global mhgu_effect_part_track",
            ".hidden mhgu_effect_part_track",
            ".type mhgu_effect_part_track,%function",
            "mhgu_effect_part_track:",
            "vmov s0,r3",
            "ldr ip,[sp]",
            "vmov s1,ip",
            "vmov.f32 s2,#1.0",
            "mov r3,#0",
            "ldr ip,[sp,#4]",
            "bx ip",
        );

        unsafe extern "C" {
            fn mhgu_effect_part_track(
                part: u32,
                layer: u32,
                packed: u32,
                blend: u32,
                frame: u32,
                entry: usize,
            );
        }

        /// Toggle visibility of a draw group (`0..=255`) in `part + 272`.
        ///
        /// # Safety
        /// `part` must be a live GU `uPlParts` on the game thread.
        pub unsafe fn set_draw_group(part: u32, group: u8, visible: bool) {
            if let Some(character) = unsafe { Character::from_raw(part) } {
                unsafe { character.set_draw_group_visible(u16::from(group), visible) };
            }
        }

        /// Read visibility bit of a draw group (`0..=255`) in `part + 272`.
        ///
        /// # Safety
        /// `part` must be a live GU `uPlParts` on the game thread.
        pub unsafe fn get_draw_group(part: u32, group: u8) -> bool {
            unsafe { Character::from_raw(part) }
                .is_some_and(|character| character.draw_group_visible(u16::from(group)))
        }

        /// Switch MRL material animation track (`0x890ADC` + `0xB0CAB0`).
        /// Pass `mat_group < 0` to match all animated materials on `part`.
        ///
        /// # Safety
        /// `part` must be a live GU `uPlParts` on the game thread.
        pub unsafe fn play_material_anim(
            part: u32,
            mat_group: i16,
            anim_id: u16,
            jump_to_end: bool,
        ) {
            if part == 0 {
                return;
            }
            unsafe {
                let count = ((part + 252) as *const u32).read_unaligned();
                if count == 0 {
                    return;
                }
                let get_mat: unsafe extern "C" fn(u32, u32) -> u32 =
                    core::mem::transmute(entry(0x890adc));
                let set_anim: unsafe extern "C" fn(u32, u32, u16) -> u32 =
                    core::mem::transmute(entry(0xb0cab0));
                for i in 0..count {
                    let mat = get_mat(part, i);
                    if mat == 0 {
                        continue;
                    }
                    if mat_group >= 0 {
                        let group = (((mat + 24) as *const u32).read_unaligned() >> 22) & 0xFF;
                        if group != mat_group as u32 {
                            continue;
                        }
                    }
                    let ctrl = ((mat + 116) as *const u32).read_unaligned();
                    if ctrl == 0 {
                        continue;
                    }
                    set_anim(mat, 0, anim_id);
                    if jump_to_end {
                        let track_list = ((ctrl + 16) as *const u32).read_unaligned();
                        if track_list != 0 {
                            let track_count = (track_list as *const u32).read_unaligned();
                            let mut max_frame = 0.0f32;
                            for t in 0..track_count {
                                let ptr =
                                    ((track_list + 4 + 4 * t) as *const u32).read_unaligned();
                                if ptr != 0 {
                                    let frames = (ptr as *const u32).read_unaligned() as f32;
                                    if frames > max_frame {
                                        max_frame = frames;
                                    }
                                }
                            }
                            ((mat + 84) as *mut f32).write_unaligned(max_frame);
                        }
                    }
                }
            }
        }

        /// Ensure `part` has at least `min_layers` motion layer slots (`0x957480`).
        ///
        /// # Safety
        /// `part` must be a live GU `uPlParts` on the game thread.
        pub unsafe fn ensure_motion_layers(part: u32, min_layers: u32) {
            if part == 0 {
                return;
            }
            unsafe {
                let current = ((part + 1188) as *const u32).read_unaligned();
                if current < min_layers {
                    let alloc_layers: unsafe extern "C" fn(u32, u32) -> u32 =
                        core::mem::transmute(entry(0x957480));
                    alloc_layers(part, min_layers);
                }
            }
        }

        /// Bind a loaded `rMotionList` resource into a free bank slot in `min_bank..=max_bank`.
        ///
        /// # Safety
        /// `part` must be a live GU `uPlParts` and `lmt_resource` a ready `rMotionList`.
        pub unsafe fn bind_lmt_bank(
            part: u32,
            lmt_resource: u32,
            min_bank: u32,
            max_bank: u32,
        ) -> Option<u32> {
            if part == 0 || lmt_resource == 0 || min_bank > max_bank || max_bank >= 16 {
                return None;
            }
            unsafe {
                for bank in min_bank..=max_bank {
                    if ((part + 3844 + 4 * bank) as *const u32).read_unaligned() == lmt_resource {
                        return Some(bank);
                    }
                }
                for bank in min_bank..=max_bank {
                    if ((part + 3844 + 4 * bank) as *const u32).read_unaligned() == 0 {
                        let bind: unsafe extern "C" fn(u32, u32, u32) -> u32 =
                            core::mem::transmute(entry(0x957400));
                        bind(part, lmt_resource, bank);
                        return Some(bank);
                    }
                }
                None
            }
        }

        /// Start or update a part motion layer via GU `0x954640` with VFP args in `s0..s2`.
        ///
        /// # Safety
        /// `part` must be a live GU `uPlParts` with `layer < *(u32*)(part + 1188)`.
        pub unsafe fn play_motion_layer(
            part: u32,
            layer: u32,
            bank: u32,
            slot: u16,
            blend: f32,
            frame: f32,
            restart: bool,
        ) {
            if part == 0 || bank >= 16 {
                return;
            }
            unsafe {
                let count = ((part + 1188) as *const u32).read_unaligned();
                if layer >= count {
                    return;
                }
                let packed = (bank << 8) | u32::from(slot);
                let layer_base = part + 320 * layer;
                let current = ((layer_base + 1204) as *const u16).read_unaligned();
                if restart || u32::from(current) != packed {
                    mhgu_effect_part_track(
                        part,
                        layer,
                        packed,
                        blend.to_bits(),
                        frame.to_bits(),
                        entry(0x954640),
                    );
                }
            }
        }

        /// Stop a part motion layer (`packed = 0xFFFF`) if currently active.
        ///
        /// # Safety
        /// `part` must be a live GU `uPlParts` on the game thread.
        pub unsafe fn stop_motion_layer(part: u32, layer: u32) {
            if part == 0 {
                return;
            }
            unsafe {
                let count = ((part + 1188) as *const u32).read_unaligned();
                if layer >= count {
                    return;
                }
                let layer_base = part + 320 * layer;
                if ((layer_base + 1204) as *const u16).read_unaligned() != 0xFFFF {
                    mhgu_effect_part_track(part, layer, 0xFFFF, 0, 0, entry(0x954640));
                }
            }
        }

        /// Attach a ready `rSoundRequest` into `actor + 4380` slot `0..=13` (`0x4D5E30`).
        ///
        /// # Safety
        /// `actor` must be a live GU hunter and `srqr_resource` a ready `rSoundRequest`.
        pub unsafe fn bind_native_sound_request(actor: u32, slot: u32, srqr_resource: u32) -> bool {
            if actor == 0 || srqr_resource == 0 || slot > 13 {
                return false;
            }
            let bind: unsafe extern "C" fn(u32, u32, u32) -> u32 =
                unsafe { core::mem::transmute(entry(0x4d5e30)) };
            unsafe { bind(actor + 4380, srqr_resource, slot) };
            true
        }

        /// Trigger a cue on GU's hunter weapon SRQR bank (`0x4EF96C`, matching `0x28BA3C`).
        ///
        /// # Safety
        /// `actor` must be a live GU hunter on the game thread.
        pub unsafe fn play_native_weapon_se(
            actor: u32,
            bank_slot: u8,
            cue: u32,
            priority: i16,
        ) {
            if bank_slot > 13 {
                return;
            }
            let Some(character) = (unsafe { Character::from_raw(actor) }) else {
                return;
            };
            unsafe {
                let engine = (entry(0x1896f5c) as *const u32).read_unaligned();
                if engine == 0 {
                    return;
                }
                let play: unsafe extern "C" fn(u32, u32, u32, u32, i32, u32, u32) -> u32 =
                    core::mem::transmute(entry(0x4ef96c));
                play(
                    engine,
                    u32::from(bank_slot),
                    cue,
                    actor,
                    i32::from(priority),
                    u32::from(character.area()),
                    actor,
                );
            }
        }

        /// Queue a cue from an explicit ready `rSoundRequest` resource (`0xB68280` + `0x4EEAA4`).
        ///
        /// # Safety
        /// `actor` must be a live GU hunter and `srqr_resource` a ready `rSoundRequest`.
        pub unsafe fn play_srqr_cue(actor: u32, srqr_resource: u32, cue: u8) {
            if let Some(character) = unsafe { Character::from_raw(actor) } {
                unsafe {
                    crate::sound::queue_resource_at(
                        7,
                        actor,
                        srqr_resource,
                        cue,
                        character.position(),
                    );
                }
            }
        }

        /// Emit explicit selector indices from a ready PEL resource, returning accepted unit handles.
        ///
        /// # Safety
        /// Call on the game thread with a ready `pel_resource` and a live anchor parent.
        pub unsafe fn emit_pel_selectors(
            pel_resource: u32,
            selectors: &[u16],
            anchor: particle::Anchor,
            mut accepted: impl FnMut(u32),
        ) {
            if pel_resource == 0 || selectors.is_empty() {
                return;
            }
            unsafe {
                let Some(manager) = singleton(0x188a0d4) else {
                    return;
                };
                if singleton(0x2126f48).is_none() {
                    return;
                }
                let acquire: unsafe extern "C" fn(u32, u32, u32) -> u32 =
                    core::mem::transmute(entry(0x3268d8));
                let Some(handle) = Object::at(acquire(manager.addr(), pel_resource, 0)) else {
                    return;
                };
                let id = handle.get(Field::<u32>::at(4));
                if id == u32::MAX {
                    return;
                }
                let allocate: unsafe extern "C" fn(u32, u32) -> u32 =
                    core::mem::transmute(entry(0x3288c4));
                let init: unsafe extern "C" fn(u32) = core::mem::transmute(entry(0x328900));
                let spawn: unsafe extern "C" fn(u32, u32, u32, u32, u32, u32) -> u32 =
                    core::mem::transmute(entry(0x3267d0));
                for &selector in selectors {
                    let Some(unit) = Object::at(allocate(416, 16)) else {
                        continue;
                    };
                    init(unit.addr());
                    let proof = unit.embedded(128);
                    let world = |position: [f32; 3], angles: [u16; 3]| {
                        proof.set(Field::at(4), 0xau32);
                        proof.set(Field::at(12), 1u32);
                        proof.set(Field::at(70), 3u8);
                        proof.set(Field::at(176), position);
                        proof.set(
                            Field::at(32),
                            angles.map(|angle| f32::from(angle) * 360. / 65536.),
                        );
                    };
                    match anchor {
                        particle::Anchor::World(position, yaw) => world(position, [0, yaw, 0]),
                        particle::Anchor::RotatedWorld(position, angles) => world(position, angles),
                        particle::Anchor::ScaledWorld {
                            position,
                            angles,
                            scale,
                        } => {
                            world(position, angles);
                            proof.set(Field::at(4), 0xau32 | (1 << 4) | (1 << 30));
                            proof.set(Field::at(71), 4u8);
                            proof.set(Field::at(48), [scale; 3]);
                        }
                        particle::Anchor::Joint {
                            parent,
                            joint,
                            offset,
                        }
                        | particle::Anchor::JointPose {
                            parent,
                            joint,
                            offset,
                        }
                        | particle::Anchor::JointYaw {
                            parent,
                            joint,
                            offset,
                            ..
                        }
                        | particle::Anchor::JointAngles {
                            parent,
                            joint,
                            offset,
                            ..
                        } => {
                            if let Some(offset) = offset {
                                proof.set(Field::at(16), offset);
                            }
                            let mut properties = 0x28u32 | u32::from(offset.is_some());
                            if matches!(anchor, particle::Anchor::JointPose { .. }) {
                                properties |= 1 << 7;
                                proof.set(Field::at(72), 0u8);
                            }
                            let angles = match anchor {
                                particle::Anchor::JointYaw { yaw, .. } => Some([0, yaw, 0]),
                                particle::Anchor::JointAngles { angles, .. } => Some(angles),
                                _ => None,
                            };
                            if let Some(angles) = angles {
                                properties |= (1 << 1) | (1 << 7);
                                proof.set(
                                    Field::at(32),
                                    angles.map(|a| f32::from(a) * 360. / 65536.),
                                );
                                proof.set(Field::at(72), 2u8);
                            }
                            proof.set(Field::at(4), properties);
                            proof.set(Field::at(12), 2u32);
                            proof.set(Field::at(66), joint);
                            proof.set(Field::at(70), 0u8);
                            proof.set(Field::at(192), parent);
                        }
                    }
                    if spawn(manager.addr(), unit.addr(), id, 1, u32::from(selector), 0) == 0 {
                        let vtable: *const usize = unit.get(Field::at(0));
                        let destroy: unsafe extern "C" fn(u32) =
                            core::mem::transmute(vtable.add(1).read());
                        destroy(unit.addr());
                    } else {
                        accepted(unit.addr());
                    }
                }
                let release: unsafe extern "C" fn(u32, u32, u32) =
                    core::mem::transmute(entry(0x326c78));
                release(manager.addr(), handle.addr(), 0);
            }
        }
    }
}

#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub use runtime::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equipment_target_constructors_and_keys() {
        let gs = WeaponKind::from_gu(0).unwrap();
        let nw = EquipmentTarget::native_weapon(gs, 140, 210);
        assert_eq!(nw.kind, EquipmentTargetKind::NativeWeapon);
        assert_eq!(nw.sub_kind, 0);
        assert_eq!(nw.id, 140);
        assert_eq!(nw.model_id, 210);
        assert_eq!(
            nw.key(),
            EquipmentTarget::native_weapon(gs, 140, 0).key()
        );

        let ew = EquipmentTarget::extended_weapon(EquipmentId::new(4097).unwrap());
        assert_eq!(ew.kind, EquipmentTargetKind::ExtendedWeapon);
        assert_eq!(ew.id, 4097);

        let ap_head = EquipmentTarget::armor_part(1300, Some(ArmorPart::Head), 850);
        assert_eq!(ap_head.sub_kind, 0);
        let ap_all = EquipmentTarget::armor_part(1300, None, 850);
        assert_eq!(ap_all.sub_kind, 0xFF);
        assert_ne!(ap_head.key(), ap_all.key());
    }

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

    #[test]
    fn part_update_context_state_matching() {
        let target = EquipmentTarget::extended_weapon(EquipmentId::new(4097).unwrap());
        let ctx = PartUpdateContext {
            actor: 0x1000,
            part: 0x2000,
            target,
            part_slot: 0,
            role: 0,
            drawn: true,
            is_quest: true,
            native_states: (1u64 << native_state::DRAWN) | (1u64 << native_state::CHARGE_3),
            prev_states: 1u64 << native_state::DRAWN,
            motion_id: 1000,
            delta_frames: 1.0,
            custom_states: 0b0101,
        };
        assert!(ctx.state_active(native_state::DRAWN));
        assert!(ctx.state_entered(native_state::CHARGE_3));
        assert!(!ctx.state_entered(native_state::DRAWN));
        assert!(ctx.matches_states(0, 0, false));
        assert!(ctx.matches_states(0, 0, true));
        assert!(ctx.matches_states(1u64 << native_state::CHARGE_3, 0b1000, false));
        assert!(!ctx.matches_states(1u64 << native_state::CHARGE_3, 0b1000, true));
        assert!(ctx.matches_states(1u64 << native_state::CHARGE_3, 0b0100, true));

        let ctx_exit = PartUpdateContext {
            native_states: 1u64 << native_state::DRAWN,
            prev_states: (1u64 << native_state::DRAWN) | (1u64 << native_state::CHARGE_3),
            ..ctx
        };
        assert!(ctx_exit.state_exited(native_state::CHARGE_3));
    }
}
