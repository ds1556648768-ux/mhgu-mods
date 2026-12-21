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

    /// Intersection of a world-space segment with the current stage.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct TerrainHit {
        pub position: [f32; 3],
        pub kind: u32,
    }

    /// GU 1838FC traces from the previous to the current point and returns
    /// the hit object's collision bits. The caller chooses both native masks.
    pub fn trace_segment(
        area: u8,
        from: [f32; 3],
        to: [f32; 3],
        layers: u32,
        mask: u32,
    ) -> Option<TerrainHit> {
        trace(area, from, to, layers, mask, None)
    }

    /// Trace and retain the terrain object ID from GU's surface record.
    /// GU 1815A4 decodes StageAttr word 1 bits 16..19 into contact byte 3.
    pub fn trace_with_object(
        area: u8,
        from: [f32; 3],
        to: [f32; 3],
        layers: u32,
        mask: u32,
    ) -> Option<(TerrainHit, u8)> {
        #[repr(align(16))]
        struct Contact([u32; 12]);
        let mut surface = Contact([0; 12]);
        let hit = trace(area, from, to, layers, mask, Some(&mut surface.0))?;
        Some((hit, surface.0[0].to_le_bytes()[3]))
    }

    fn trace(
        area: u8,
        from: [f32; 3],
        to: [f32; 3],
        layers: u32,
        mask: u32,
        surface: Option<&mut [u32; 12]>,
    ) -> Option<TerrainHit> {
        if area >= super::MAX_STAGE_AREAS
            || from == to
            || !from.into_iter().chain(to).all(f32::is_finite)
        {
            return None;
        }
        let manager = unsafe { crate::memory::singleton(0x21270e0) }?;
        let query: unsafe extern "C" fn(
            u32,
            *const f32,
            *const f32,
            u32,
            *mut f32,
            u32,
            u32,
            u32,
        ) -> u32 = unsafe { core::mem::transmute(crate::memory::entry(0x1838fc)) };
        let mut point = [0.; 4];
        // The native call takes the current point first.
        let kind = unsafe {
            query(
                manager.addr(),
                to.as_ptr(),
                from.as_ptr(),
                area.into(),
                point.as_mut_ptr(),
                surface.map_or(0, |data| data.as_mut_ptr() as u32),
                layers,
                mask,
            )
        };
        (kind != 0).then(|| TerrainHit {
            position: [point[0], point[1], point[2]],
            kind,
        })
    }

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

    #[repr(C)]
    #[doc(hidden)]
    pub struct UpdateService {
        pub set_tick: unsafe extern "C" fn(MapId, Option<extern "C" fn(u8)>) -> i32,
    }

    const SERVICE: crate::service::Endpoint<Service> =
        crate::service::Endpoint::new(c"mhgu::Stage", *b"STG2");
    const UPDATE_SERVICE: crate::service::Endpoint<UpdateService> =
        crate::service::Endpoint::new(c"mhgu::StageUpdateV1", *b"STU1");

    /// Native `sStage` singleton (`0x18977A0`) pointer on GU's game thread.
    unsafe fn stage_singleton() -> Option<u32> {
        if !crate::service::on_game_thread() {
            return None;
        }
        let stage = unsafe { (crate::memory::entry(0x18977a0) as *const u32).read_unaligned() };
        (stage != 0).then_some(stage)
    }

    /// Active area's terrain `uStage` (`uBaseModel`) pointer at `sStage + 412`.
    unsafe fn active_area_model() -> Option<u32> {
        let stage = unsafe { stage_singleton() }?;
        let model = unsafe { ((stage + 412) as *const u32).read_unaligned() };
        (model != 0).then_some(model)
    }

    /// Maximum draw group index supported by GU's `uBaseModel::PartsDisp` (`0..512`).
    pub const MAX_DRAW_GROUPS: u16 = 512;

    /// Set draw-group visibility on the currently loaded stage terrain model (`uBaseModel::PartsDisp`, `0x8907C0`).
    /// Returns `true` when an active terrain model exists and `group < 512`.
    pub fn set_area_draw_group(group: u16, visible: bool) -> bool {
        if group >= MAX_DRAW_GROUPS {
            return false;
        }
        let Some(model) = (unsafe { active_area_model() }) else {
            return false;
        };
        let set_parts: unsafe extern "C" fn(u32, u32, u32) =
            unsafe { core::mem::transmute(crate::memory::entry(0x8907c0)) };
        unsafe { set_parts(model, u32::from(visible), u32::from(group)) };
        true
    }

    /// Query draw-group visibility on the currently loaded stage terrain model (`0x89079C`).
    pub fn area_draw_group(group: u16) -> Option<bool> {
        if group >= MAX_DRAW_GROUPS {
            return None;
        }
        let model = unsafe { active_area_model() }?;
        let get_parts: unsafe extern "C" fn(u32, u32) -> u32 =
            unsafe { core::mem::transmute(crate::memory::entry(0x89079c)) };
        Some(unsafe { get_parts(model, u32::from(group)) } != 0)
    }

    /// Native `sStage::findKowareObj` (`0x500E9C`) lookup for a stage destructible `(area, id)`.
    unsafe fn find_koware(stage: u32, area: u8, id: u8) -> u32 {
        let find: unsafe extern "C" fn(u32, u32, u32) -> u32 =
            unsafe { core::mem::transmute(crate::memory::entry(0x500e9c)) };
        unsafe { find(stage, u32::from(area), u32::from(id)) }
    }

    /// GU 51597C is true in the disappearing / destroyed phases (3..8, 10).
    /// Unlike the general trigger test, it excludes an unbroken object with a pending event.
    pub fn koware_is_disappearing(area: u8, id: u8) -> bool {
        if id == 0 || id >= 50 || area >= super::MAX_STAGE_AREAS {
            return false;
        }
        let Some(stage) = (unsafe { stage_singleton() }) else {
            return false;
        };
        let obj = unsafe { find_koware(stage, area, id) };
        let test: unsafe extern "C" fn(u32) -> u32 =
            unsafe { core::mem::transmute(crate::memory::entry(0x51597c)) };
        obj != 0 && unsafe { test(obj) != 0 }
    }

    /// Report whether stage destructible `(area, id)` has reached a broken state (`0x4FFFD4`).
    pub fn koware_is_broken(area: u8, id: u8) -> bool {
        let Some(stage) = (unsafe { stage_singleton() }) else {
            return false;
        };
        let is_broken: unsafe extern "C" fn(u32, u32, u32) -> u32 =
            unsafe { core::mem::transmute(crate::memory::entry(0x4fffd4)) };
        unsafe { is_broken(stage, u32::from(area), u32::from(id)) != 0 }
    }

    /// Report whether stage destructible `(area, id)` has been triggered (breaking or broken, `0x501104`).
    pub fn koware_is_triggered(area: u8, id: u8) -> bool {
        let Some(stage) = (unsafe { stage_singleton() }) else {
            return false;
        };
        let is_triggered: unsafe extern "C" fn(u32, u32, u32) -> u32 =
            unsafe { core::mem::transmute(crate::memory::entry(0x501104)) };
        unsafe { is_triggered(stage, u32::from(area), u32::from(id)) != 0 }
    }

    /// Trigger destruction of stage destructible `(area, id)` via GU's native `sStage` handler (`0x501EC0`),
    /// playing its SDL animation, collision group swap, and multiplayer sync packet.
    /// Returns `true` when the destructible exists on the active stage.
    pub fn trigger_koware(area: u8, id: u8) -> bool {
        let Some(stage) = (unsafe { stage_singleton() }) else {
            return false;
        };
        if unsafe { find_koware(stage, area, id) } == 0 {
            return false;
        }
        let trigger: unsafe extern "C" fn(u32, u32, u32, u32, u32) -> u32 =
            unsafe { core::mem::transmute(crate::memory::entry(0x501ec0)) };
        unsafe { trigger(stage, u32::from(area), u32::from(id), 0, 0) };
        true
    }

    /// Set draw-group visibility on all `uKowareModel` instances attached to stage destructible `(area, id)`.
    pub fn set_koware_draw_group(area: u8, id: u8, group: u16, visible: bool) -> bool {
        if group >= MAX_DRAW_GROUPS {
            return false;
        }
        let Some(stage) = (unsafe { stage_singleton() }) else {
            return false;
        };
        let koware = unsafe { find_koware(stage, area, id) };
        if koware == 0 {
            return false;
        }
        let set_parts: unsafe extern "C" fn(u32, u32, u32) =
            unsafe { core::mem::transmute(crate::memory::entry(0x8907c0)) };
        let mut model = unsafe { ((koware + 340) as *const u32).read_unaligned() };
        let mut updated = false;
        let mut guard = 0u32;
        while model != 0 && guard < 16 {
            unsafe { set_parts(model, u32::from(visible), u32::from(group)) };
            updated = true;
            model = unsafe { ((model + 4160) as *const u32).read_unaligned() };
            guard += 1;
        }
        updated
    }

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

        /// Register (or clear) a per-frame game-thread callback invoked while registered custom
        /// stage `id` is active in a quest. The callback receives the currently displayed area ID.
        pub fn set_tick(
            &self,
            id: MapId,
            tick: Option<extern "C" fn(u8)>,
        ) -> Result<(), Error> {
            let Some(update) = (unsafe { UPDATE_SERVICE.find_on_game_thread() }) else {
                return Err(Error::ServiceUnavailable);
            };
            match unsafe { (update.set_tick)(id, tick) } {
                0 => Ok(()),
                2 => Err(Error::InvalidRegistration),
                _ => Err(Error::ServiceUnavailable),
            }
        }
    }

    #[doc(hidden)]
    pub unsafe fn publish(api: &'static Service) -> bool {
        unsafe { SERVICE.publish(api) }
    }

    #[doc(hidden)]
    pub unsafe fn publish_update(api: &'static UpdateService) -> bool {
        unsafe { UPDATE_SERVICE.publish(api) }
    }
}

#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub use runtime::*;
