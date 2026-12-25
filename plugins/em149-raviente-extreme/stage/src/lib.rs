#![no_std]
mod conditional;

use mhgu_sdk::{
    monster::{
        context::MonsterContext,
        world::{CollisionResource, DynamicCollisionHandle, DynamicCollisionKind},
    },
    stage::{Error, MapId, StageManager},
};

/// Physical st418 stage table, position at 0x8259C2C0 + 418 * 40.
pub const SOURCE_STAGE_ORIGIN: [f32; 3] = [10653., 280., 12037.];
/// Group 0 is static. 0x81F07F12 initializes the st418 gates for 7 and 8 to zero.
pub const DEFAULT_GROUPS: u16 = 0;

/// 0x81B75146 creates the raised terrain, 0x81B6B778 retracts it.
/// Carry the returned state across clips. Replicas can also consume an owner snapshot.
pub fn advance(mut groups: u16, mode: u8, action: (u8, u8), mot: u16,
               frame: f32, next: f32, running: bool) -> u16 {
    // Non-looping R01 clips. A reset between clips is not an event crossing.
    let crossed = |at: f32| running && frame <= at && next > at;
    if (mot == 71 && crossed(1050.)) || (mot == 72 && crossed(494.)) {
        groups |= 1 << 7;
    }
    if mot == 74 && crossed(500.) {
        groups |= 1 << 8;
    }
    let reached = |at: f32| running && frame >= at;
    if !matches!(mot, 71 | 72) && (mode != 1 || action == (2, 1)
        || (mot == 74 && reached(400.)) || (mot == 76 && reached(1210.))) {
        groups &= !(1 << 7);
    }
    if mot != 74 || reached(1120.) {
        groups &= !(1 << 8);
    }
    groups & ((1 << 7) | (1 << 8))
}

/// Called by the owning plugin from stage::when_ready after map admission.
/// A shared map is consumed by its existing ID and must not be registered here.
pub fn register(id: MapId) -> Result<(), Error> {
    let manager = StageManager::current().ok_or(Error::ServiceUnavailable)?;
    manager.register(id, 2, [
        Some(c"絶島"), Some(c"Solitude Island"), None, None, None, None, None,
        Some(c"絕島"), Some(c"绝岛"),
    ])
}

use DynamicCollisionKind::{Ground, Wall};
static LAYERS: [(u16, DynamicCollisionKind, CollisionResource); 4] = [
    (1 << 7, Ground, CollisionResource::new(cr"stage\m73d\m73a01d\collision\st418-c7-g00")),
    (1 << 7, Wall, CollisionResource::new(cr"stage\m73d\m73a01d\collision\st418-c7-w00")),
    (1 << 8, Ground, CollisionResource::new(cr"stage\m73d\m73a01d\collision\st418-c8-g00")),
    (1 << 8, Wall, CollisionResource::new(cr"stage\m73d\m73a01d\collision\st418-c8-w00")),
];

const WORLD: [f32; 16] = [
    1., 0., 0., 0.,
    0., 1., 0., 0.,
    0., 0., 1., 0.,
    0., 0., 0., 1.,
];

/// One instance per live em149. These surfaces use the stage world frame.
pub struct StageGround {
    owner: u32,
    conditional:conditional::Layers,
    slots: [Option<DynamicCollisionHandle>; LAYERS.len()],
}

impl StageGround {
    pub const EMPTY: Self = Self { owner: 0, slots: [None; LAYERS.len()],conditional:conditional::Layers::EMPTY };

    /// # Safety
    /// Use the game thread after mounting the split stage archive.
    pub unsafe fn preload() {
        unsafe {conditional::Layers::preload();}
        for (_, _, resource) in &LAYERS {
            unsafe { resource.preload() };
        }
    }

    pub fn teardown(&mut self) {
        self.conditional.teardown();
        for slot in &mut self.slots {
            if let Some(handle) = slot.take() {
                handle.unregister();
            }
        }
        self.owner = 0;
    }

    /// The owner calls teardown on despawn, before map changes and on generation reuse.
    /// Ground, wall, two projectile layers and camera per active group.
    pub fn update(&mut self, ctx: &MonsterContext<'_>, groups: u16) -> (u8, u8) {
        let actor = ctx.actor_address();
        if self.owner != actor {
            self.teardown();
            self.owner = actor;
        }
        let area = ctx.character().area();
        let groups=if area==1{groups}else{0};
        let mut requested = 0;
        let mut live = 0;
        for ((mask, kind, resource), slot) in LAYERS.iter().zip(&mut self.slots) {
            let enabled = groups & mask != 0;
            if let Some(handle) = *slot && (!enabled || !handle.is_live_in(area)) {
                handle.unregister();
                *slot = None;
            }
            if !enabled {
                continue;
            }
            requested += 1;
            if slot.is_none() {
                *slot = resource.register(ctx, *kind);
            }
            if let Some(handle) = *slot {
                handle.set_enabled(true);
                if handle.set_matrix(&WORLD, 0) {
                    live += 1;
                } else {
                    handle.set_enabled(false);
                }
            }
        }
        let (r,l)=self.conditional.update(ctx,groups);
        (requested+r,live+l)
    }
}
