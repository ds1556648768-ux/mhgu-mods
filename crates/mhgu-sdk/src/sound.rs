//! Positional requests on GU's audio queue (`0x4EEAA4`).
//!
//! Hunters use mixer group `7` (matching GU `4EF96C`) and monsters use mixer group `8`
//! (matching GU `4EFB98`). GU `4DF890` filters requests against the owner's area (`+4180`).

use crate::{
    hunter::Hunter,
    monster::context::MonsterContext,
    resource::CachedResource,
};
use core::ffi::CStr;

const HUNTER_GROUP: u32 = 7;
const MONSTER_GROUP: u32 = 8;

/// Preloaded GU world sound banks. These use native request IDs.
#[derive(Clone, Copy)]
pub enum WorldBank {
    Quest,
    Area,
}

impl WorldBank {
    /// Queue a positional request through the current quest or area bank.
    pub fn play_at(self, area: u8, id: u16, position: [f32; 3]) {
        if !position.into_iter().all(f32::is_finite) || !crate::service::on_game_thread() {
            return;
        }
        let Some(engine) = (unsafe { crate::memory::singleton(0x1896f5c) }) else {
            return;
        };
        let pc = match self {
            Self::Quest => 0x4ef098,
            Self::Area => 0x4ef334,
        };
        let play: unsafe extern "C" fn(u32, u32, *const f32, u32) -> u32 =
            unsafe { core::mem::transmute(crate::memory::entry(pc)) };
        unsafe {
            play(
                engine.addr(),
                u32::from(id),
                position.as_ptr(),
                u32::from(area),
            );
        }
    }
}

pub struct Bank {
    resource: CachedResource,
}

impl Bank {
    pub const fn new(path: &'static CStr) -> Self {
        Self {
            resource: CachedResource::new(0x2125bec, path),
        }
    }

    /// Queue the native sound bank without playing a cue.
    ///
    /// # Safety
    /// Call on the game thread after the resource manager has initialized.
    pub unsafe fn preload(&self) {
        unsafe { self.resource.preload() };
    }

    /// Queue a cue owned by a live hunter at the hunter's current model root position.
    pub fn play_hunter(&self, hunter: Hunter<'_>, id: u8) {
        self.play_hunter_at(hunter, id, hunter.character().position());
    }

    /// Queue a hunter-owned cue (mixer group 7) at the given world position.
    pub fn play_hunter_at(&self, hunter: Hunter<'_>, id: u8, position: [f32; 3]) {
        self.try_play_hunter_at(hunter, id, position);
    }

    /// Return false if the engine, bank or cue is unavailable. True means the
    /// request was submitted to GU, which still owns area and mixer limits.
    pub fn try_play_hunter_at(&self, hunter: Hunter<'_>, id: u8, position: [f32; 3]) -> bool {
        let actor = hunter.actor_address();
        unsafe { self.queue_at_cue(HUNTER_GROUP, actor, u16::from(id), position) }
    }

    /// Queue a cue owned by a live monster at its current model root position.
    pub fn play_monster(&self, ctx: &MonsterContext<'_>, id: u8) {
        self.play_monster_at(ctx, id, ctx.character().position());
    }

    /// Queue a private sound request using GU's enemy mixer group (group 8). GU filters
    /// the actor's area and copies the world position when it accepts the cue.
    pub fn play_monster_at(&self, ctx: &MonsterContext<'_>, id: u8, position: [f32; 3]) {
        // 4EFB98 queues the same owned world-position proof in group 8.
        unsafe { self.queue_at_cue(MONSTER_GROUP, ctx.actor_address(), u16::from(id), position) };
    }

    /// Queue a monster-owned cue (`4096 + id`) supporting private banks with > 255 cues.
    pub fn play_monster_cue(&self, ctx: &MonsterContext<'_>, id: u16) {
        self.play_monster_cue_at(ctx, id, ctx.character().position());
    }

    /// Queue a monster-owned cue (`4096 + id`) at an explicit world position.
    pub fn play_monster_cue_at(&self, ctx: &MonsterContext<'_>, id: u16, position: [f32; 3]) {
        unsafe { self.queue_at_cue(MONSTER_GROUP, ctx.actor_address(), id, position) };
    }

    /// Queue a request using a raw hunter pointer as the positional audio owner.
    ///
    /// # Safety
    /// The actor must be a live hunter on GU's game thread.
    #[deprecated(note = "use mhgu_sdk::sound::Bank::play_hunter")]
    pub unsafe fn play(&self, actor: u32, id: u8) {
        if let Some(hunter) = unsafe { Hunter::from_raw(actor) } {
            self.play_hunter(hunter, id);
        }
    }

    /// Queue a hunter-owned cue at the given world position. GU copies the coordinates.
    ///
    /// # Safety
    /// The actor must be a live hunter on GU's game thread.
    #[deprecated(note = "use mhgu_sdk::sound::Bank::play_hunter_at")]
    pub unsafe fn play_at(&self, actor: u32, id: u8, position: [f32; 3]) {
        if let Some(hunter) = unsafe { Hunter::from_raw(actor) } {
            self.play_hunter_at(hunter, id, position);
        }
    }

    unsafe fn queue_at_cue(&self, group: u32, actor: u32, id: u16, position: [f32; 3]) -> bool {
        let Some(engine) = (unsafe { audio_engine() }) else {
            return false;
        };
        let Some(resource) = (unsafe { self.resource.get() }) else {
            return false;
        };
        unsafe { queue_with_engine(engine, group, actor, resource, id, position) }
    }
}

/// Generic GU-native battle BGM registration for custom species (`mhgu::BattleBgmV1`).
///
/// Uses GU's native `sSoundControl` selection hook (`0x4E60D4`) and the unused quest
/// stream bank slot 4 (`+6800`) to play tracks from a private `rSoundStreamRequest`
/// (`STQR v8`) without modifying retail `bgm_bt.stqr`. When unregistered or when the
/// callback returns [`bgm::NO_OVERRIDE`], GU's native battle BGM selection runs untouched.
pub mod bgm {
    use crate::{monster::MonsterKind, service};
    use core::ffi::{CStr, c_char};

    /// Return from [`BattleBgmSelectFn`] to decline overriding GU's native BGM selection.
    pub const NO_OVERRIDE: u32 = u32::MAX;

    /// Callback invoked on GU's game thread when resolving battle BGM for a registered
    /// species individual (`set_id` from `sSoundControl` candidate `+6`).
    ///
    /// Return a valid track ID within the registered `STQR v8` resource, or [`NO_OVERRIDE`].
    pub type BattleBgmSelectFn = extern "C" fn(set_id: u16) -> u32;

    const SERVICE: service::Endpoint<ServiceV1> =
        service::Endpoint::new(c"mhgu::BattleBgmV1", *b"BBG1");

    #[doc(hidden)]
    #[repr(C)]
    pub struct ServiceV1 {
        pub register: unsafe extern "C" fn(MonsterKind, *const c_char, BattleBgmSelectFn) -> bool,
    }

    /// # Safety
    /// Provider only, published once during Forge initialization.
    #[doc(hidden)]
    pub unsafe fn publish(api: &'static ServiceV1) -> bool {
        unsafe { SERVICE.publish(api) }
    }

    /// Register a private `rSoundStreamRequest` (`STQR v8`, extensionless path) and
    /// track selector for a large-monster species on GU's game thread.
    ///
    /// Re-registering the exact same `(kind, stqr_path, select)` is idempotent.
    pub fn register(kind: MonsterKind, stqr_path: &'static CStr, select: BattleBgmSelectFn) -> bool {
        if !kind.is_valid_large() {
            return false;
        }
        let bytes = stqr_path.to_bytes();
        if bytes.is_empty() || bytes.len() >= 64 || !bytes.is_ascii() || bytes.contains(&b'/') {
            return false;
        }
        unsafe { SERVICE.find_on_game_thread() }
            .is_some_and(|api| unsafe { (api.register)(kind, stqr_path.as_ptr(), select) })
    }
}

unsafe fn audio_engine() -> Option<u32> {
    let engine = unsafe { (crate::memory::entry(0x1896f5c) as *const u32).read_unaligned() };
    (engine != 0).then_some(engine)
}

/// Queue a cue from an already-loaded `rSoundRequest` resource on GU's audio queue (`0x4EEAA4`).
pub(crate) unsafe fn queue_resource_at(
    group: u32,
    actor: u32,
    resource: u32,
    id: u8,
    position: [f32; 3],
) {
    let Some(engine) = (unsafe { audio_engine() }) else {
        return;
    };
    if resource == 0 {
        return;
    }
    unsafe { queue_with_engine(engine, group, actor, resource, u16::from(id), position) };
}

unsafe fn queue_with_engine(
    engine: u32,
    group: u32,
    actor: u32,
    resource: u32,
    id: u16,
    position: [f32; 3],
) -> bool {
    unsafe {
        let cue = 4096 + u32::from(id);
        let lookup: unsafe extern "C" fn(u32, u32) -> u32 =
            core::mem::transmute(crate::memory::entry(0xb68280));
        if lookup(resource, cue) == 0 {
            return false;
        }
        let queue: unsafe extern "C" fn(u32, u32, u32, u32, u32, u32) -> u32 =
            core::mem::transmute(crate::memory::entry(0x4eeaa4));
        let point = position.as_ptr() as u32;
        queue(engine, group, resource, cue, actor, point);
        true
    }
}
