//! Dynamic climbable body surfaces (`sCollision` / `DynamicCollisionHandle`) for Dalamadur.
//!
//! Verified against MH4U `0x773304`, `0x8A1FEC`, and `EMD +0x28`:
//! - Body exposes 5 per-bone ground SBCs (logical bones `1, 2, 3, 4, 5`).
//!   Bone `5` (head) is enabled ONLY after `part0 >= 1` (head broken once).
//! - Tail exposes 3 per-bone ground SBCs (logical bones `140, 141, 142`).
//! - Surfaces are enabled ONLY in stance `0`, outside transition/dive/death clips,
//!   and ONLY after a valid world bone matrix is obtained via GU's logical-bone lookup (`0x53AAD8`).
use crate::{port, shared::ENCOUNTER};
use mhgu_sdk::{
    monster::{
        context::MonsterContext,
        world::{CollisionResource, DynamicCollisionHandle, DynamicCollisionKind},
    },
    sync::Shared,
};

// The active pose in this encounter uses EMD set 1. Set 2 is a different surface.
const BODY_SURFACES: &[(u8, &core::ffi::CStr)] = port::SURFACE_SETS_BODY[1];
const TAIL_SURFACES: &[(u8, &core::ffi::CStr)] = port::SURFACE_SETS_TAIL[1];

static BODY_RESOURCES: [CollisionResource; 5] = [
    CollisionResource::new(BODY_SURFACES[0].1),
    CollisionResource::new(BODY_SURFACES[1].1),
    CollisionResource::new(BODY_SURFACES[2].1),
    CollisionResource::new(BODY_SURFACES[3].1),
    CollisionResource::new(BODY_SURFACES[4].1),
];

static TAIL_RESOURCES: [CollisionResource; 3] = [
    CollisionResource::new(TAIL_SURFACES[0].1),
    CollisionResource::new(TAIL_SURFACES[1].1),
    CollisionResource::new(TAIL_SURFACES[2].1),
];

struct SurfaceHandles {
    body_actor: u32,
    body: [Option<DynamicCollisionHandle>; 5],
    tail_actor: u32,
    tail: [Option<DynamicCollisionHandle>; 3],
}

static HANDLES: Shared<SurfaceHandles> = Shared::new(SurfaceHandles {
    body_actor: 0,
    body: [None; 5],
    tail_actor: 0,
    tail: [None; 3],
});

pub fn preload_body() {
    for res in &BODY_RESOURCES {
        unsafe { res.preload() };
    }
}

pub fn preload_tail() {
    for res in &TAIL_RESOURCES {
        unsafe { res.preload() };
    }
}

pub fn teardown_body() {
    HANDLES.with(|h| {
        for slot in &mut h.body {
            if let Some(handle) = slot.take() {
                handle.unregister();
            }
        }
        h.body_actor = 0;
    });
}

pub fn teardown_tail() {
    HANDLES.with(|h| {
        for slot in &mut h.tail {
            if let Some(handle) = slot.take() {
                handle.unregister();
            }
        }
        h.tail_actor = 0;
    });
}

fn body_clip_disables_surface(clip: u16) -> bool {
    matches!(clip, 63 | 65 | 573..=577 | 770 | 771 | 829)
}

fn tail_clip_disables_surface(clip: u16) -> bool {
    matches!(clip, 163 | 165 | 673..=677 | 870 | 871 | 929)
}

fn update_surface(
    ctx: &MonsterContext<'_>,
    slot: &mut Option<DynamicCollisionHandle>,
    resource: &CollisionResource,
    bone: u8,
    enable: bool,
) {
    if slot.is_some_and(|handle| !handle.is_live_in(ctx.character().area()))
        && let Some(old) = slot.take()
    {
        old.unregister();
    }
    if slot.is_none() {
        *slot = resource.register(ctx, DynamicCollisionKind::Ground);
    }
    let Some(handle) = *slot else { return };
    if enable && let Some(mat) = ctx.character().joint_transform(u16::from(bone)) {
        // GU C18038 rejects a disabled surface. Re-enable before the first
        // pose after a dive, head break or an unavailable joint.
        handle.set_enabled(true);
        if handle.set_matrix(&mat, 0) {
            return;
        }
    }
    handle.set_enabled(false);
}

pub fn update_body(ctx: &MonsterContext<'_>, clip: u16) {
    let (stance, dead) = ENCOUNTER.with(|e| (e.synced.stance, e.is_dead()));
    let head_broken = ctx.part_break_state(0) >= 1;
    if dead {
        teardown_body();
        return;
    }
    let allow_base = stance == 0 && !body_clip_disables_surface(clip);
    let actor = ctx.actor_address();

    HANDLES.with(|h| {
        if h.body_actor != 0 && h.body_actor != actor {
            for slot in &mut h.body {
                if let Some(handle) = slot.take() {
                    handle.unregister();
                }
            }
        }
        h.body_actor = actor;

        for (idx, &(logical_bone, _)) in BODY_SURFACES.iter().enumerate() {
            update_surface(
                ctx,
                &mut h.body[idx],
                &BODY_RESOURCES[idx],
                logical_bone,
                allow_base && (logical_bone != 5 || head_broken),
            );
        }
    });
}

pub fn update_tail(ctx: &MonsterContext<'_>, clip: u16) {
    let (stance, dead) = ENCOUNTER.with(|e| (e.synced.stance, e.is_dead()));
    if dead {
        teardown_tail();
        return;
    }
    let allow = stance == 0 && !tail_clip_disables_surface(clip);
    let actor = ctx.actor_address();

    HANDLES.with(|h| {
        if h.tail_actor != 0 && h.tail_actor != actor {
            for slot in &mut h.tail {
                if let Some(handle) = slot.take() {
                    handle.unregister();
                }
            }
        }
        h.tail_actor = actor;

        for (idx, &(logical_bone, _)) in TAIL_SURFACES.iter().enumerate() {
            update_surface(
                ctx,
                &mut h.tail[idx],
                &TAIL_RESOURCES[idx],
                logical_bone,
                allow,
            );
        }
    });
}
