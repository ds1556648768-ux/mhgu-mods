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
        unsafe { self.queue_at(HUNTER_GROUP, hunter.actor_address(), id, position) };
    }

    /// Queue a cue owned by a live monster at its current model root position.
    pub fn play_monster(&self, ctx: &MonsterContext<'_>, id: u8) {
        self.play_monster_at(ctx, id, ctx.character().position());
    }

    /// Queue a private sound request using GU's enemy mixer group (group 8). GU filters
    /// the actor's area and copies the world position when it accepts the cue.
    pub fn play_monster_at(&self, ctx: &MonsterContext<'_>, id: u8, position: [f32; 3]) {
        // 4EFB98 queues the same owned world-position proof in group 8.
        unsafe { self.queue_at(MONSTER_GROUP, ctx.actor_address(), id, position) };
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

    unsafe fn queue_at(&self, group: u32, actor: u32, id: u8, position: [f32; 3]) {
        let Some(engine) = (unsafe { audio_engine() }) else {
            return;
        };
        let Some(resource) = (unsafe { self.resource.get() }) else {
            return;
        };
        unsafe { queue_with_engine(engine, group, actor, resource, id, position) };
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
    unsafe { queue_with_engine(engine, group, actor, resource, id, position) };
}

unsafe fn queue_with_engine(
    engine: u32,
    group: u32,
    actor: u32,
    resource: u32,
    id: u8,
    position: [f32; 3],
) {
    unsafe {
        let cue = 4096 + u32::from(id);
        let lookup: unsafe extern "C" fn(u32, u32) -> u32 =
            core::mem::transmute(crate::memory::entry(0xb68280));
        if lookup(resource, cue) != 0 {
            let queue: unsafe extern "C" fn(u32, u32, u32, u32, u32, u32) -> u32 =
                core::mem::transmute(crate::memory::entry(0x4eeaa4));
            queue(engine, group, resource, cue, actor, position.as_ptr() as u32);
        }
    }
}
