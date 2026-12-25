//! st418 shot & camera layers, GU 1.4.0. The SDK owns loading, slot lifetimes,
//! area changes and transforms. Only filtering needs a native call.
//! mhgu-sdk-runtime/src/stage.rs slots 42241 / 42605 / 42969 correspond to
//! g00-shell / w00-shell / cam. GU 4FF9DC passes 16 / 32 / 256 to C47F68;
//! its camera fallback also changes the filter after registration via C46C70.
use super::{CollisionResource, DynamicCollisionHandle, DynamicCollisionKind, MonsterContext, WORLD};

static RESOURCES: [(u16, u32, CollisionResource); 6] = [
    (1<<7, 16, CollisionResource::new(cr"stage\m73d\m73a01d\collision\st418-c7-g00-shell")),
    (1<<7, 32, CollisionResource::new(cr"stage\m73d\m73a01d\collision\st418-c7-w00-shell")),
    (1<<7, 256, CollisionResource::new(cr"stage\m73d\m73a01d\collision\st418-c7-cam")),
    (1<<8, 16, CollisionResource::new(cr"stage\m73d\m73a01d\collision\st418-c8-g00-shell")),
    (1<<8, 32, CollisionResource::new(cr"stage\m73d\m73a01d\collision\st418-c8-w00-shell")),
    (1<<8, 256, CollisionResource::new(cr"stage\m73d\m73a01d\collision\st418-c8-cam")),
];

// Same symbol as mhgu-sdk/src/memory.rs (mhgu-forge-sys 1.5.0).
unsafe extern "C" {
    fn forge_mem_getMainTextAddr() -> u32;
}

/// The SDK checks the manager, slot lifetime, owner and SBC before use.
fn select_layer(ctx: &MonsterContext<'_>, handle: DynamicCollisionHandle, layer: u32) -> bool {
    if !handle.is_live_in(ctx.character().area()) {return false}
    let index=handle.raw() as u32;
    handle.set_enabled(false);
    unsafe {
        let text = forge_mem_getMainTextAddr();
        let manager = *((text + 0x21270e0) as *const u32);
        let slots = *((manager + 200) as *const *const u32);
        let slot = *slots.add(index as usize);
        let mask = (slot + 16) as *const u32;
        if mask.read_volatile()!=1 {return false}
        let set: unsafe extern "C" fn(u32,u32,u32) =
            core::mem::transmute(text + 0xc46c70);
        set(manager,index,layer);
        mask.read_volatile()==layer
    }
}

pub(super) struct Layers([Option<DynamicCollisionHandle>; RESOURCES.len()]);
impl Layers {
    pub(super) const EMPTY: Self = Self([None; RESOURCES.len()]);

    pub(super) unsafe fn preload() {
        for (_, _, resource) in &RESOURCES {
            unsafe { resource.preload() };
        }
    }

    pub(super) fn teardown(&mut self) {
        for slot in &mut self.0 {
            if let Some(handle) = slot.take() {handle.unregister()}
        }
    }

    pub(super) fn update(&mut self, ctx:&MonsterContext<'_>, groups:u16) -> (u8,u8) {
        let area = ctx.character().area();
        let mut requested = 0;
        let mut live = 0;
        for ((group, layer, resource), slot) in RESOURCES.iter().zip(&mut self.0) {
            let enabled = area == 1 && groups & group != 0;
            if let Some(handle) = *slot && (!enabled || !handle.is_live_in(area)) {
                handle.unregister();
                *slot = None;
            }
            if !enabled {continue}
            requested += 1;
            if slot.is_none() {
                let Some(handle) = resource.register(ctx, DynamicCollisionKind::Ground) else {continue};
                if !select_layer(ctx, handle, *layer) {
                    handle.unregister();
                    continue;
                }
                *slot = Some(handle);
            }
            if let Some(handle) = *slot {
                handle.set_enabled(true);
                if handle.set_matrix(&WORLD, 0) { live += 1 } else {handle.set_enabled(false)}
            }
        }
        (requested,live)
    }
}
