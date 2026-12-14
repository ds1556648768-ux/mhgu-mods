//! Generic GU-native dynamic `rCollision` (`SBC\xff`) instances owned by a monster actor.
//!
//! Wraps the same `sCollision` (`0x21270E0`) registration and transform APIs used by retail
//! giant monsters (`em012` Lao-Shan Lung `0xD784BC..0xD79A98` and `em084` Nakarkos `0x1068220..0x106E0E0`).
use crate::{
    memory::{Field, Object, entry, singleton},
    monster::context::MonsterContext,
    resource::CachedResource,
    service,
    stage::MAX_STAGE_AREAS,
};
use core::ffi::CStr;

const DTI_COLLISION: u32 = 0x2125_dd4;

fn resolve_slot_entry(manager: Object<'_>, handle: i32) -> Option<Object<'static>> {
    let idx = u32::try_from(handle).ok()?;
    let capacity: u32 = manager.get(Field::at(188));
    if idx >= capacity {
        return None;
    }
    let slots = unsafe { Object::at(manager.get::<u32>(Field::at(200))) }?;
    let entry_addr: u32 = slots.get(Field::at(4 * (idx as usize)));
    unsafe { Object::at(entry_addr) }
}

/// Collision layer kind passed to GU `0xC47F68`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum DynamicCollisionKind {
    Ground = 1,
    Wall = 2,
}

/// Resident `rCollision` (`SBC\xff`, extensionless) resource handle.
pub struct CollisionResource {
    resource: CachedResource,
}

impl CollisionResource {
    pub const fn new(path: &'static CStr) -> Self {
        Self {
            resource: CachedResource::new(DTI_COLLISION, path),
        }
    }

    /// Queue asynchronous loading of this `rCollision` resource on GU's game thread.
    ///
    /// # Safety
    /// Call on GU's game thread after the resource manager is initialized.
    pub unsafe fn preload(&self) {
        unsafe { self.resource.preload() };
    }

    /// Register a dynamic collision instance owned by `ctx` in the monster's current area.
    ///
    /// Returns `None` if off the game thread, the area is out of range, `sCollision` / `rCollision`
    /// is not ready, or the allocated `sCollision` slot entry cannot be verified as owned by `ctx`.
    pub fn register(
        &self,
        ctx: &MonsterContext<'_>,
        kind: DynamicCollisionKind,
    ) -> Option<DynamicCollisionHandle> {
        let area = ctx.character().area();
        if !service::on_game_thread() || area >= MAX_STAGE_AREAS {
            return None;
        }
        let manager = unsafe { singleton(0x2127_0e0) }?;
        let sbc = unsafe { self.resource.get() }?;
        let add: unsafe extern "C" fn(u32, u32, u32, u32, u32, u32) -> i32 =
            unsafe { core::mem::transmute(entry(0xc47f68)) };
        let set_owner: unsafe extern "C" fn(u32, u32, i32) =
            unsafe { core::mem::transmute(entry(0xc47dc8)) };
        let remove: unsafe extern "C" fn(u32, i32) =
            unsafe { core::mem::transmute(entry(0xc482a0)) };
        let handle = unsafe { add(manager.addr(), sbc, kind as u32, u32::from(area), 1, 0) };
        if handle < 0 {
            return None;
        }
        let owner = ctx.actor_address();
        unsafe { set_owner(manager.addr(), owner, handle) };
        let Some(entry) = resolve_slot_entry(manager, handle) else {
            unsafe { remove(manager.addr(), handle) };
            return None;
        };
        if entry.get::<u32>(Field::at(28)) != owner || entry.get::<u32>(Field::at(84)) != sbc {
            unsafe { remove(manager.addr(), handle) };
            return None;
        }
        Some(DynamicCollisionHandle {
            handle,
            manager: manager.addr(),
            entry: entry.addr(),
            owner,
            area,
            sbc,
        })
    }
}

/// Live handle to a dynamic collision instance registered with GU `sCollision` (`0x21270E0`),
/// strictly bound to its manager, non-null slot entry, and owner actor so stale handles across
/// quest transitions or slot reuse become safe no-ops.
///
/// Call [`DynamicCollisionHandle::unregister`] before the owning monster is destroyed or
/// when tearing down an encounter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DynamicCollisionHandle {
    handle: i32,
    manager: u32,
    entry: u32,
    owner: u32,
    area: u8,
    sbc: u32,
}

impl DynamicCollisionHandle {
    pub const fn raw(self) -> i32 {
        self.handle
    }

    fn live_manager(self) -> Option<u32> {
        if !service::on_game_thread() || self.handle < 0 || self.entry == 0 {
            return None;
        }
        let manager = unsafe { singleton(0x2127_0e0) }?;
        if manager.addr() != self.manager {
            return None;
        }
        let entry = resolve_slot_entry(manager, self.handle)?;
        if entry.addr() != self.entry
            || entry.get::<u32>(Field::at(28)) != self.owner
            || entry.get::<u32>(Field::at(84)) != self.sbc
        {
            return None;
        }
        Some(manager.addr())
    }

    /// Whether this slot still references the original resource in the requested area.
    pub fn is_live_in(self, area: u8) -> bool {
        self.area == area && self.live_manager().is_some()
    }

    /// Enable or disable collision queries against this dynamic surface (`0xC47DEC`).
    pub fn set_enabled(self, enabled: bool) {
        let Some(manager) = self.live_manager() else {
            return;
        };
        let toggle: unsafe extern "C" fn(u32, u32, i32) =
            unsafe { core::mem::transmute(entry(0xc47dec)) };
        unsafe { toggle(manager, u32::from(enabled), self.handle) };
    }

    /// Update the dynamic surface's 4x4 column-major world matrix (`0xC473C0`, `mode = 0` for bone matrix).
    ///
    /// GU accepts a matrix only while the slot is enabled (C18038). Returns
    /// `true` when GU actually queued the update, not merely when the slot exists.
    pub fn set_matrix(self, matrix: &[f32; 16], mode: u32) -> bool {
        if !matrix.iter().all(|v| v.is_finite()) {
            return false;
        }
        let Some(manager) = self.live_manager() else {
            return false;
        };
        let update: unsafe extern "C" fn(u32, i32, *const f32, u32) -> u32 =
            unsafe { core::mem::transmute(entry(0xc473c0)) };
        unsafe { update(manager, self.handle, matrix.as_ptr(), mode) == 1 }
    }

    /// Unregister this dynamic surface from GU `sCollision` (`0xC482A0`).
    pub fn unregister(self) {
        let Some(manager) = self.live_manager() else {
            return;
        };
        let remove: unsafe extern "C" fn(u32, i32) =
            unsafe { core::mem::transmute(entry(0xc482a0)) };
        unsafe { remove(manager, self.handle) };
    }
}
