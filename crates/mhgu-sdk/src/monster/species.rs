//! Register independent quest species, custom variants, and their lifecycles.
use super::{MonsterKind, context::MonsterContext};
use core::{ffi::c_char, marker::PhantomData, ptr};
pub mod notes;
mod resources;
#[doc(hidden)]
pub use resources::ResourceKeys;
pub use resources::{LANGUAGE_SLOTS, Resource, ResourceSlot, SpeciesIcon, SpeciesName};

/// Called after GU initializes each new individual, before it joins the scene.
pub type OnCreate = extern "C" fn(&mut MonsterContext<'_>);

/// Backing actor implementation for a registered species or variant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MonsterBase {
    /// GU's common large-monster actor (`uFestaEnemy`), for standalone or ported monsters.
    CommonLarge,
    /// Common large actor whose motion supplies its entire trajectory, including below terrain.
    /// Suppress GU's wall and ground corrections before it builds the model transform.
    CommonLargeNoTerrain,
    /// Reuse a retail GU species' actor implementation (constructor & vtable).
    Native(MonsterKind),
}

/// Resource row source for a registered species or variant.
#[derive(Clone, Copy)]
pub enum ResourceSource {
    /// All resource slots are supplied by the content plugin (`Model` slot required).
    Custom(&'static [Resource]),
    /// Inherit all 51 resource slots from a retail GU species and override only the given slots.
    Native {
        base: MonsterKind,
        overrides: &'static [Resource],
    },
}

/// Complete declarative definition of a custom monster species or variant.
#[derive(Clone, Copy)]
pub struct SpeciesDefinition {
    /// Stable packed large-monster ID (`base_id` in `1..=255`, `sub_id` in `0..=15`).
    pub id: MonsterKind,
    /// Actor implementation and terrain handling.
    pub base: MonsterBase,
    /// Resource row source (`Custom` or `Native { base, overrides }`).
    pub resources: ResourceSource,
    /// Display name (`Single`, `Localized`, or `Inherit` when backed by a native species).
    pub name: SpeciesName,
    /// Icon (`Atlas`, `Texture`, or `Inherit` when backed by a native species).
    pub icon: SpeciesIcon,
    /// Hunter rank points awarded on completion (`None` inherits from native base, or `0` for `CommonLarge`).
    pub hunter_rank_points: Option<u16>,
    /// Enable GU's hunter awareness and escape checks (`None` inherits from native base, or `false` for `CommonLarge`).
    pub alerts_hunters: Option<bool>,
    /// Optional per-individual initialization callback run after GU's `0x6FB14`.
    pub on_create: Option<OnCreate>,
}

impl SpeciesDefinition {
    /// Convenience constructor for a standalone custom species backed by `MonsterBase::CommonLarge`.
    pub const fn custom(
        id: MonsterKind,
        resources: &'static [Resource],
        name: SpeciesName,
        icon: SpeciesIcon,
    ) -> Self {
        Self {
            id,
            base: MonsterBase::CommonLarge,
            resources: ResourceSource::Custom(resources),
            name,
            icon,
            hunter_rank_points: Some(0),
            alerts_hunters: Some(false),
            on_create: None,
        }
    }

    /// Convenience constructor for a variant derived from a retail GU species.
    ///
    /// Defaults to inheriting actor behavior, all 51 resource slots, display name, icon,
    /// hunter rank points, and awareness flags from `template`. Override only the fields you change.
    pub const fn variant_of(id: MonsterKind, template: MonsterKind) -> Self {
        Self {
            id,
            base: MonsterBase::Native(template),
            resources: ResourceSource::Native {
                base: template,
                overrides: &[],
            },
            name: SpeciesName::Inherit,
            icon: SpeciesIcon::Inherit,
            hunter_rank_points: None,
            alerts_hunters: None,
            on_create: None,
        }
    }
}

/// Character hunting record for a registered species or variant.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct HuntingRecord {
    pub largest: u16,
    pub smallest: u16,
    pub slain: u16,
    pub captured: u16,
}

#[doc(hidden)]
pub const BASE_KIND_COMMON_LARGE: u8 = 0;
#[doc(hidden)]
pub const BASE_KIND_NATIVE: u8 = 1;
#[doc(hidden)]
pub const BASE_KIND_COMMON_LARGE_NO_TERRAIN: u8 = 2;

#[doc(hidden)]
pub const RESOURCE_KIND_CUSTOM: u8 = 0;
#[doc(hidden)]
pub const RESOURCE_KIND_NATIVE: u8 = 1;

#[doc(hidden)]
pub const NAME_KIND_INHERIT: u8 = 0;
#[doc(hidden)]
pub const NAME_KIND_LOCALIZED: u8 = 1;

#[doc(hidden)]
pub const ICON_KIND_INHERIT: u8 = 0;
#[doc(hidden)]
pub const ICON_KIND_ATLAS: u8 = 1;
#[doc(hidden)]
pub const ICON_KIND_TEXTURE: u8 = 2;

#[doc(hidden)]
pub const ALERTS_INHERIT: u8 = 0;
#[doc(hidden)]
pub const ALERTS_FALSE: u8 = 1;
#[doc(hidden)]
pub const ALERTS_TRUE: u8 = 2;

/// FFI payload passed across the `mhgu::Species` (`SPC7`) ABI boundary.
#[repr(C)]
#[doc(hidden)]
pub struct SpeciesRegistration {
    pub id: MonsterKind,
    pub base_template: MonsterKind,
    pub resource_template: MonsterKind,
    pub hunter_rank_points: u16,
    pub base_kind: u8,
    pub resource_kind: u8,
    pub name_kind: u8,
    pub icon_kind: u8,
    pub has_hunter_rank_points: bool,
    pub alerts_mode: u8,
    pub _pad: [u8; 2],
    pub icon_tile: u32,
    pub icon_texture: *const c_char,
    pub names: [*const c_char; LANGUAGE_SLOTS],
    pub keys: *const ResourceKeys,
    pub on_create: Option<OnCreate>,
}

#[repr(C)]
#[doc(hidden)]
pub struct Service {
    pub register: unsafe extern "C" fn(*const SpeciesRegistration) -> i32,
    pub is_native: extern "C" fn(MonsterKind) -> bool,
    pub is_registered: extern "C" fn(MonsterKind) -> bool,
    pub hunting_record: unsafe extern "C" fn(MonsterKind, *mut HuntingRecord) -> bool,
}

pub(in crate::monster) const SERVICE: crate::service::Endpoint<Service> =
    crate::service::Endpoint::new(c"mhgu::Species", *b"SPC7");

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    ServiceUnavailable,
    InvalidDefinition,
    Occupied,
}

/// Defer initialization until the runtime has installed its monster and species services.
#[deprecated(note = "use monster::when_ready")]
pub fn when_ready(init: extern "C" fn()) {
    super::when_ready(init);
}

/// Game-thread handle to `mhgu-sdk-runtime`'s species service.
#[derive(Clone, Copy)]
pub struct SpeciesManager(&'static Service, PhantomData<*const ()>);

impl SpeciesManager {
    /// Acquire the species manager on GU's game thread.
    pub fn current() -> Option<Self> {
        crate::monster::services::MonsterRegistryV1::species().map(|api| Self(api, PhantomData))
    }

    /// Return whether `kind` belongs to GU's native species table (including retail variants).
    pub fn is_native(&self, kind: MonsterKind) -> bool {
        (self.0.is_native)(kind)
    }

    /// Return whether `kind` has been registered via `SpeciesManager`.
    pub fn is_registered(&self, kind: MonsterKind) -> bool {
        (self.0.is_registered)(kind)
    }

    /// Return whether `kind` is an unoccupied custom large-monster species or variant ID
    /// (`base_id` in `1..=255`, `sub_id` in `0..=15`).
    pub fn is_available(&self, kind: MonsterKind) -> bool {
        kind.is_valid_large() && !self.is_native(kind) && !self.is_registered(kind)
    }

    /// Read the active character's hunting record for a registered species or variant.
    pub fn hunting_record(&self, kind: MonsterKind) -> Option<HuntingRecord> {
        let mut record = HuntingRecord::default();
        unsafe { (self.0.hunting_record)(kind, &mut record) }.then_some(record)
    }

    /// Register a custom large-monster species or variant.
    /// Re-registering the exact same definition is idempotent.
    pub fn register(&self, def: &SpeciesDefinition) -> Result<(), Error> {
        let (base_kind, base_template) = match def.base {
            MonsterBase::CommonLarge => (BASE_KIND_COMMON_LARGE, MonsterKind(0)),
            MonsterBase::CommonLargeNoTerrain => {
                (BASE_KIND_COMMON_LARGE_NO_TERRAIN, MonsterKind(0))
            }
            MonsterBase::Native(template) => (BASE_KIND_NATIVE, template),
        };
        let (resource_kind, resource_template, keys) = match def.resources {
            ResourceSource::Custom(list) => (
                RESOURCE_KIND_CUSTOM,
                MonsterKind(0),
                ResourceKeys::compile(list).ok_or(Error::InvalidDefinition)?,
            ),
            ResourceSource::Native { base, overrides } => (
                RESOURCE_KIND_NATIVE,
                base,
                ResourceKeys::compile(overrides).ok_or(Error::InvalidDefinition)?,
            ),
        };
        let (name_kind, names) = match def.name {
            SpeciesName::Inherit => (NAME_KIND_INHERIT, [ptr::null(); LANGUAGE_SLOTS]),
            SpeciesName::Single(s) => (NAME_KIND_LOCALIZED, [s.as_ptr(); LANGUAGE_SLOTS]),
            SpeciesName::Localized(list) => {
                let mut out = [ptr::null(); LANGUAGE_SLOTS];
                for (dst, src) in out.iter_mut().zip(list.iter()) {
                    if let Some(s) = src {
                        *dst = s.as_ptr();
                    }
                }
                (NAME_KIND_LOCALIZED, out)
            }
        };
        let (icon_kind, icon_tile, icon_texture) = match def.icon {
            SpeciesIcon::Inherit => (ICON_KIND_INHERIT, 0, ptr::null()),
            SpeciesIcon::Atlas(tile) => (ICON_KIND_ATLAS, tile, ptr::null()),
            SpeciesIcon::Texture { code, path } => (
                ICON_KIND_TEXTURE,
                code.checked_sub(1).ok_or(Error::InvalidDefinition)?,
                path.as_ptr(),
            ),
        };
        let (has_hunter_rank_points, hunter_rank_points) = match def.hunter_rank_points {
            Some(pts) => (true, pts),
            None => (false, 0),
        };
        let alerts_mode = match def.alerts_hunters {
            None => ALERTS_INHERIT,
            Some(false) => ALERTS_FALSE,
            Some(true) => ALERTS_TRUE,
        };
        let payload = SpeciesRegistration {
            id: def.id,
            base_template,
            resource_template,
            hunter_rank_points,
            base_kind,
            resource_kind,
            name_kind,
            icon_kind,
            has_hunter_rank_points,
            alerts_mode,
            _pad: [0; 2],
            icon_tile,
            icon_texture,
            names,
            keys: &keys,
            on_create: def.on_create,
        };
        status(unsafe { (self.0.register)(&payload) })
    }
}

fn status(value: i32) -> Result<(), Error> {
    match value {
        0 => Ok(()),
        1 => Err(Error::Occupied),
        _ => Err(Error::InvalidDefinition),
    }
}

/// # Safety
/// Call once during provider initialization with a process-lifetime service.
#[doc(hidden)]
#[deprecated(note = "publish monster::services::MonsterRegistryV1 instead")]
pub unsafe fn publish(api: &'static Service) -> bool {
    unsafe { SERVICE.publish(api) }
}
