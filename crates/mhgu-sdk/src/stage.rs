//! Runtime stage (map) registration for MHGU 1.4.
//!
//! Retail GU 1.4 defines maps `0..=27` (with `id + 100` encoding the night
//! variant in quest descriptors). Content plugins may register independent
//! custom map IDs in `28..=99` with their own area count (`1..=13`) and
//! localized quest-board names; quests reference them directly in
//! `questData.ext` (`data[20] = id` for day or `id + 100` for night).

/// Area currently displayed by GU's scene (4DF890).
#[cfg(all(target_arch = "arm", target_endian = "little"))]
#[deprecated(note = "use mhgu_sdk::scene::Scene::active_area()")]
pub fn active_area() -> Option<u8> {
    crate::scene::Scene::active_area()
}

/// First non-retail map ID available to content plugins.
pub const FIRST_CUSTOM_MAP: u8 = 28;
/// Highest custom map ID that stays below GU's `+100` night flag range.
pub const MAX_CUSTOM_MAP: u8 = 99;
/// Maximum number of areas per map supported by GU's stage engine.
pub const MAX_STAGE_AREAS: u8 = 13;
/// Number of language slots indexed by GU's language byte (`0..=8`:
/// `jpn, eng, fre, spa, ger, ita, kor, chT, chS`).
pub const LANGUAGE_SLOTS: usize = 9;

/// GU stage/map identifier (`questData.ext + 20`, daytime base ID).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(transparent)]
pub struct MapId(pub u8);

impl MapId {
    pub const fn get(self) -> u8 {
        self.0
    }

    pub const fn is_native(self) -> bool {
        self.0 < FIRST_CUSTOM_MAP
    }

    pub const fn is_custom(self) -> bool {
        self.0 >= FIRST_CUSTOM_MAP && self.0 <= MAX_CUSTOM_MAP
    }
}

/// Compute GU's inverted IEEE CRC32 path hash (`crc32(path) ^ 0xffff_ffff`).
pub const fn path_hash(path: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    let mut i = 0;
    while i < path.len() {
        crc ^= path[i] as u32;
        let mut bit = 0;
        while bit < 8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
            bit += 1;
        }
        i += 1;
    }
    crc
}

#[cfg(all(target_arch = "arm", target_endian = "little"))]
mod runtime {
    use super::{LANGUAGE_SLOTS, MapId};
    use core::{
        ffi::{CStr, c_char},
        marker::PhantomData,
    };

    /// Registration payload passed across the `mhgu::Stage` ABI boundary.
    #[repr(C)]
    pub struct StageRegistration {
        pub id: u8,
        pub area_count: u8,
        pub _pad: [u8; 2],
        /// Localized UTF-8 C strings indexed by GU language ID (`0..=8`).
        /// Null entries fall back to `names[1]` (`eng`) or the first non-null entry.
        pub names: [*const c_char; LANGUAGE_SLOTS],
    }

    #[repr(C)]
    #[doc(hidden)]
    pub struct Service {
        pub register: unsafe extern "C" fn(*const StageRegistration) -> i32,
        pub is_registered: extern "C" fn(MapId) -> bool,
    }

    const SERVICE: crate::service::Endpoint<Service> =
        crate::service::Endpoint::new(c"mhgu::Stage", *b"STG2");

    crate::service::startup_queue!(
        SERVICE,
        c"mhgu::Stage::Startup",
        b"SGS2",
        "Run `init` on GU's game thread once the stage registration service is ready.",
        "Drain queued stage registration callbacks after `mhgu-sdk-runtime` publishes `mhgu::Stage`."
    );

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Error {
        ServiceUnavailable,
        AlreadyRegistered,
        InvalidRegistration,
    }

    /// Game-thread handle to `mhgu-sdk-runtime`'s stage registration service.
    #[derive(Clone, Copy)]
    pub struct StageManager(&'static Service, PhantomData<*const ()>);

    impl StageManager {
        /// Acquire the stage manager on GU's game thread.
        pub fn current() -> Option<Self> {
            unsafe { SERVICE.find_on_game_thread() }.map(|api| Self(api, PhantomData))
        }

        /// Register an independent custom map ID (`28..=99`) with `area_count` (`1..=13`)
        /// areas and localized quest-board names.
        ///
        /// Re-registering the exact same definition is idempotent.
        pub fn register(
            &self,
            id: MapId,
            area_count: u8,
            names: [Option<&CStr>; LANGUAGE_SLOTS],
        ) -> Result<(), Error> {
            let raw_names = names.map(|n| n.map_or(core::ptr::null(), CStr::as_ptr));
            let reg = StageRegistration {
                id: id.get(),
                area_count,
                _pad: [0; 2],
                names: raw_names,
            };
            match unsafe { (self.0.register)(&reg) } {
                0 => Ok(()),
                1 => Err(Error::AlreadyRegistered),
                2 => Err(Error::InvalidRegistration),
                _ => Err(Error::ServiceUnavailable),
            }
        }

        /// Report whether `id` has been registered as a custom map.
        pub fn is_registered(&self, id: MapId) -> bool {
            (self.0.is_registered)(id)
        }
    }

    #[doc(hidden)]
    pub unsafe fn publish(api: &'static Service) -> bool {
        unsafe { SERVICE.publish(api) }
    }
}

#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub use runtime::*;
