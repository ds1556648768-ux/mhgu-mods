//! Dynamic climbable body surfaces (`sCollision` / `DynamicCollisionHandle`) for Dalamadur.
//!
//! Verified against MH4U `0x773304`, `0x8A1FEC`, and `EMD +0x28`:
//! - Body exposes 5 per-bone ground SBCs (logical bones `1, 2, 3, 4, 5`).
//!   Bone `5` (head) is enabled ONLY after `part0 >= 1` (head broken once).
//! - Tail exposes 3 per-bone ground SBCs (logical bones `140, 141, 142`).
//! - Surfaces are enabled ONLY in stance `0`, outside transition/dive/death clips,
//!   and ONLY after a valid world bone matrix is obtained via GU's logical-bone lookup (`0x53AAD8`).
use mhgu_sdk::monster::{
    context::MonsterContext,
    world::{CollisionResource, DynamicCollisionHandle, DynamicCollisionKind},
};

// The active pose in this encounter uses EMD set 1. Set 2 is a different surface.
type Set = &'static [(u8, &'static core::ffi::CStr)];

pub(crate) struct Resources {
    body: [(u8, CollisionResource); 5],
    tail: [(u8, CollisionResource); 3],
}

impl Resources {
    pub const fn new(body: Set, tail: Set) -> Self {
        const fn load(set: Set, i: usize) -> (u8, CollisionResource) {
            (set[i].0, CollisionResource::new(set[i].1))
        }
        Self {
            body: [
                load(body, 0),
                load(body, 1),
                load(body, 2),
                load(body, 3),
                load(body, 4),
            ],
            tail: [load(tail, 0), load(tail, 1), load(tail, 2)],
        }
    }
}

pub(super) struct SurfaceHandles {
    body_actor: u32,
    body: [Option<DynamicCollisionHandle>; 5],
    tail_actor: u32,
    tail: [Option<DynamicCollisionHandle>; 3],
}

impl SurfaceHandles {
    pub(super) const EMPTY: Self = Self {
        body_actor: 0,
        body: [None; 5],
        tail_actor: 0,
        tail: [None; 3],
    };
}

pub fn preload_body(pair: &'static super::Pair) {
    for (_, res) in &pair.assets.surfaces.body {
        unsafe { res.preload() };
    }
}

pub fn preload_tail(pair: &'static super::Pair) {
    for (_, res) in &pair.assets.surfaces.tail {
        unsafe { res.preload() };
    }
}

pub fn teardown_body(pair: &super::Pair) {
    pair.handles.with(|h| {
        for slot in &mut h.body {
            if let Some(handle) = slot.take() {
                handle.unregister();
            }
        }
        h.body_actor = 0;
    });
}

pub fn teardown_tail(pair: &super::Pair) {
    pair.handles.with(|h| {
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
    let pair = crate::pair(ctx);
    let (stance, dead) = pair.encounter.with(|e| (e.synced.stance, e.is_dead()));
    let head_broken = ctx.part_break_state(0) >= 1;
    if dead {
        teardown_body(pair);
        return;
    }
    let allow_base = stance == 0 && !body_clip_disables_surface(clip);
    let actor = ctx.actor_address();

    pair.handles.with(|h| {
        if h.body_actor != 0 && h.body_actor != actor {
            for slot in &mut h.body {
                if let Some(handle) = slot.take() {
                    handle.unregister();
                }
            }
        }
        h.body_actor = actor;

        for (idx, (logical_bone, resource)) in pair.assets.surfaces.body.iter().enumerate() {
            update_surface(
                ctx,
                &mut h.body[idx],
                resource,
                *logical_bone,
                allow_base && (*logical_bone != 5 || head_broken),
            );
        }
    });
}

pub fn update_tail(ctx: &MonsterContext<'_>, clip: u16) {
    let pair = crate::pair(ctx);
    let (stance, dead) = pair.encounter.with(|e| (e.synced.stance, e.is_dead()));
    if dead {
        teardown_tail(pair);
        return;
    }
    let allow = stance == 0 && !tail_clip_disables_surface(clip);
    let actor = ctx.actor_address();

    pair.handles.with(|h| {
        if h.tail_actor != 0 && h.tail_actor != actor {
            for slot in &mut h.tail {
                if let Some(handle) = slot.take() {
                    handle.unregister();
                }
            }
        }
        h.tail_actor = actor;

        for (idx, (logical_bone, resource)) in pair.assets.surfaces.tail.iter().enumerate() {
            update_surface(ctx, &mut h.tail[idx], resource, *logical_bone, allow);
        }
    });
}
