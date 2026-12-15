//! Declarative style and Forge UI toggle registration for `mhgu-utilities` damage numbers.
//!
//! External mods report hits through `mhgu::HunterDamageV2` with a non-zero
//! [`DamageSource`], and may optionally register custom colors, scaling,
//! critical-marker suppression, and auto-generated Forge UI checkboxes via
//! `mhgu::DamageNumbersV1` (`DMN1`). When `mhgu-utilities` is not installed,
//! [`when_ready`] stays idle and [`register_style`] returns `false` without error.

use core::ffi::{CStr, c_char};
pub use mhgu_sdk::combat::damage::DamageSource;

/// MT type-table service name published by `mhgu-utilities`.
pub const SERVICE_NAME: &CStr = c"mhgu::DamageNumbersV1";
/// 4-byte magic tag for `mhgu::DamageNumbersV1`.
pub const SERVICE_TAG: [u8; 4] = *b"DMN1";
/// Little-endian u32 magic word for `mhgu::DamageNumbersV1`.
pub const SERVICE_MAGIC: u32 = u32::from_le_bytes(SERVICE_TAG);

/// MT type-table startup queue name drained once `mhgu::DamageNumbersV1` is published.
pub const STARTUP_NAME: &CStr = c"mhgu::DamageNumbersStartupV1";
/// 4-byte magic tag for `mhgu::DamageNumbersStartupV1`.
pub const STARTUP_TAG: [u8; 4] = *b"DNS1";
/// Little-endian u32 magic word for `mhgu::DamageNumbersStartupV1`.
pub const STARTUP_MAGIC: u32 = u32::from_le_bytes(STARTUP_TAG);

/// Minimum clamped per-source size multiplier in percent (when non-zero).
pub const MIN_SCALE_PCT: u8 = 50;
/// Maximum clamped per-source size multiplier in percent (when non-zero).
pub const MAX_SCALE_PCT: u8 = 150;

/// Bitmask flags for [`RawDamageStyle::flags`].
pub mod flags {
    /// Override hitzone digit color with [`super::RawDamageStyle::color`].
    pub const USE_COLOR: u32 = 1 << 0;
    /// Start this damage source disabled until toggled on in Forge UI.
    pub const DEFAULT_DISABLED: u32 = 1 << 1;
    /// Omit positive, negative, elemental, and status critical corner emblems.
    pub const HIDE_CRIT_MARK: u32 = 1 << 2;
    /// Mask of all valid V1 flags.
    pub const ALL: u32 = USE_COLOR | DEFAULT_DISABLED | HIDE_CRIT_MARK;
}

/// C ABI payload passed to `mhgu::DamageNumbersV1::register_style`.
///
/// ARM32 layout (24 bytes, 4-byte aligned, no implicit padding):
/// - `0..4`: `struct_size` (`>= 24`)
/// - `4..8`: `source.namespace` (`!= 0`)
/// - `8..12`: `source.kind` (`0` matches the whole namespace as a fallback/group switch)
/// - `12..16`: `flags` ([`flags::USE_COLOR`], [`flags::DEFAULT_DISABLED`], [`flags::HIDE_CRIT_MARK`])
/// - `16..19`: `color` (`[r, g, b]`, active when `flags & USE_COLOR != 0`)
/// - `19..20`: `scale_pct` (`0` inherits default 100%; non-zero is clamped to `50..=150`)
/// - `20..24`: `label` (optional UTF-8 C string; copied on registration)
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct RawDamageStyle {
    pub struct_size: u32,
    pub source: DamageSource,
    pub flags: u32,
    pub color: [u8; 3],
    pub scale_pct: u8,
    pub label: *const c_char,
}

#[cfg(all(target_arch = "arm", target_endian = "little"))]
const _: () = assert!(core::mem::size_of::<RawDamageStyle>() == 24);

/// Clamp a non-zero `scale_pct` into [`MIN_SCALE_PCT`]..=[`MAX_SCALE_PCT`].
pub const fn normalize_scale_pct(scale_pct: u8) -> Option<u8> {
    if scale_pct == 0 {
        None
    } else if scale_pct < MIN_SCALE_PCT {
        Some(MIN_SCALE_PCT)
    } else if scale_pct > MAX_SCALE_PCT {
        Some(MAX_SCALE_PCT)
    } else {
        Some(scale_pct)
    }
}

/// Safe builder for a declarative `mhgu-utilities` damage display rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DamageStyle<'a> {
    source: DamageSource,
    label: Option<&'a CStr>,
    color: Option<[u8; 3]>,
    scale_pct: u8,
    default_disabled: bool,
    hide_crit_mark: bool,
}

impl<'a> DamageStyle<'a> {
    /// Start a style rule for `source`. `source.namespace` must be non-zero;
    /// `source.kind == 0` acts as a namespace-wide fallback and group toggle.
    pub const fn new(source: DamageSource) -> Self {
        Self {
            source,
            label: None,
            color: None,
            scale_pct: 0,
            default_disabled: false,
            hide_crit_mark: false,
        }
    }

    /// Set a custom RGB digit color (top-arch highlight is derived automatically).
    pub const fn color(mut self, rgb: [u8; 3]) -> Self {
        self.color = Some(rgb);
        self
    }

    /// Register an auto-generated checkbox in `Plugin UI → MHGU Utilities → Damage numbers`.
    pub const fn label(mut self, label: &'a CStr) -> Self {
        self.label = Some(label);
        self
    }

    /// Set a per-source size multiplier in percent (`0` inherits 100%; non-zero clamped to `50..=150`).
    pub const fn scale_pct(mut self, percent: u8) -> Self {
        self.scale_pct = percent;
        self
    }

    /// Start disabled by default until enabled by the user in Forge UI.
    pub const fn default_disabled(mut self) -> Self {
        self.default_disabled = true;
        self
    }

    /// Omit positive, negative, elemental, and status critical corner marks.
    pub const fn hide_crit_mark(mut self) -> Self {
        self.hide_crit_mark = true;
        self
    }

    /// Convert into the `#[repr(C)]` wire struct. The returned pointer borrows `self.label`.
    pub const fn to_raw(&self) -> RawDamageStyle {
        let mut mask = 0;
        let color = match self.color {
            Some(rgb) => {
                mask |= flags::USE_COLOR;
                rgb
            }
            None => [0; 3],
        };
        if self.default_disabled {
            mask |= flags::DEFAULT_DISABLED;
        }
        if self.hide_crit_mark {
            mask |= flags::HIDE_CRIT_MARK;
        }
        let label = match self.label {
            Some(text) => text.as_ptr(),
            None => core::ptr::null(),
        };
        RawDamageStyle {
            struct_size: core::mem::size_of::<RawDamageStyle>() as u32,
            source: self.source,
            flags: mask,
            color,
            scale_pct: self.scale_pct,
            label,
        }
    }
}

#[cfg(all(target_arch = "arm", target_endian = "little"))]
mod runtime {
    use super::{
        DamageStyle, RawDamageStyle, SERVICE_MAGIC, SERVICE_NAME, STARTUP_MAGIC, STARTUP_NAME,
    };
    use alloc::vec::Vec;
    use mhgu_sdk::{service, sync::Shared};

    pub type InitFn = extern "C" fn();

    #[repr(C)]
    #[doc(hidden)]
    pub struct Service {
        pub register_style: unsafe extern "C" fn(*const RawDamageStyle) -> bool,
    }

    #[repr(C)]
    struct Startup {
        enqueue: extern "C" fn(InitFn),
        drain: extern "C" fn(),
    }

    static WAITING: Shared<Vec<InitFn>> = Shared::new(Vec::new());

    extern "C" fn enqueue(init: InitFn) {
        WAITING.with(|waiting| waiting.push(init));
    }

    extern "C" fn drain() {
        for init in WAITING.with(core::mem::take) {
            init();
        }
    }

    /// Run `init` once on GU's game thread when `mhgu::DamageNumbersV1` is ready.
    ///
    /// Safe to call in any plugin load order. If `mhgu-utilities` is not installed,
    /// `init` is never invoked.
    pub fn when_ready(init: InitFn) {
        if !service::on_game_thread() {
            return;
        }
        if unsafe { service::find::<Service>(SERVICE_NAME, SERVICE_MAGIC) }.is_some() {
            init();
            return;
        }
        static LOCAL: Startup = Startup { enqueue, drain };
        unsafe {
            if let Some(queue) = service::find::<Startup>(STARTUP_NAME, STARTUP_MAGIC) {
                (queue.enqueue)(init);
            } else if service::publish(STARTUP_NAME, STARTUP_MAGIC, &LOCAL) {
                (LOCAL.enqueue)(init);
            }
        }
    }

    /// Register or update a declarative damage style rule on GU's game thread.
    ///
    /// Returns `false` if `mhgu-utilities` is not installed, the call is off the game
    /// thread, or `style` is invalid (for example `source.namespace == 0`).
    pub fn register_style(style: &DamageStyle<'_>) -> bool {
        let raw = style.to_raw();
        unsafe { register_style_raw(&raw) }
    }

    /// Raw C ABI wrapper for `mhgu::DamageNumbersV1::register_style`.
    ///
    /// # Safety
    /// If non-null, `raw` must point to a valid [`RawDamageStyle`] whose `label`
    /// is either null or a valid NUL-terminated C string for the duration of the call.
    pub unsafe fn register_style_raw(raw: *const RawDamageStyle) -> bool {
        unsafe { service::find_on_game_thread::<Service>(SERVICE_NAME, SERVICE_MAGIC) }
            .is_some_and(|api| unsafe { (api.register_style)(raw) })
    }

    /// # Safety
    /// Provider only (`mhgu-utilities`), called once on GU's game thread with
    /// process-lifetime storage.
    #[doc(hidden)]
    pub unsafe fn publish(api: &'static Service) -> bool {
        unsafe { service::publish(SERVICE_NAME, SERVICE_MAGIC, api) }
    }

    /// # Safety
    /// Provider only (`mhgu-utilities`), called once on GU's game thread after [`publish`].
    #[doc(hidden)]
    pub unsafe fn finish_startup() {
        if let Some(queue) = unsafe { service::find::<Startup>(STARTUP_NAME, STARTUP_MAGIC) } {
            (queue.drain)();
        }
    }
}

#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub use runtime::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builder_populates_raw_fields_and_flags() {
        let source = DamageSource::new(u32::from_le_bytes(*b"EXTM"), 3);
        let style = DamageStyle::new(source)
            .color([80, 220, 255])
            .label(c"Bonus Burst")
            .scale_pct(90)
            .default_disabled()
            .hide_crit_mark();
        let raw = style.to_raw();
        assert_eq!(raw.struct_size, core::mem::size_of::<RawDamageStyle>() as u32);
        assert_eq!(raw.source, source);
        assert_eq!(raw.color, [80, 220, 255]);
        assert_eq!(raw.scale_pct, 90);
        assert_eq!(raw.flags, flags::ALL);
        assert!(!raw.label.is_null());
        assert_eq!(unsafe { CStr::from_ptr(raw.label) }, c"Bonus Burst");
    }

    #[test]
    fn defaults_leave_optional_features_unset() {
        let source = DamageSource::new(1, 0);
        let raw = DamageStyle::new(source).to_raw();
        assert_eq!(raw.flags, 0);
        assert_eq!(raw.scale_pct, 0);
        assert!(raw.label.is_null());
    }

    #[test]
    fn scale_normalization_clamps_non_zero_values() {
        assert_eq!(normalize_scale_pct(0), None);
        assert_eq!(normalize_scale_pct(1), Some(MIN_SCALE_PCT));
        assert_eq!(normalize_scale_pct(50), Some(50));
        assert_eq!(normalize_scale_pct(115), Some(115));
        assert_eq!(normalize_scale_pct(255), Some(MAX_SCALE_PCT));
    }
}
