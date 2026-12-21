//! MH4U 773304 / 8A1FEC walk gates. Keep GU's general collision tree
//! clear of player-only floors when the hunter ground callback is present.
//! Older runtimes can still move the matching per-joint SBCs.
use super::walk::{self, Strips};
use mhgu_sdk::monster::{
    context::MonsterContext,
    world::{CollisionResource, DynamicCollisionHandle, DynamicCollisionKind},
};

// EMD set 2 has the same bones 1..4 as set 1, omitting the head piece.
type Set = &'static [(u8, &'static core::ffi::CStr)];

pub(crate) struct Resources {
    body: [(u8, CollisionResource); 5],
    tail: [(u8, CollisionResource); 3],
    pub(super) strips: [Strips; 2],
}

impl Resources {
    pub const fn new(body: Set, tail: Set, front: Strips, rear: Strips) -> Self {
        const fn load(set: Set, i: usize) -> (u8, CollisionResource) {
            (set[i].0, CollisionResource::new(set[i].1))
        }
        Self {
            strips: [front, rear],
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
    if walk::enabled() {
        return;
    }
    for (_, res) in &pair.assets.surfaces.body {
        unsafe { res.preload() };
    }
}

pub fn preload_tail(pair: &'static super::Pair) {
    if walk::enabled() {
        return;
    }
    for (_, res) in &pair.assets.surfaces.tail {
        unsafe { res.preload() };
    }
}

pub fn teardown_body(pair: &super::Pair) {
    pair.walk.with(|w| w.clear(0));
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
    pair.walk.with(|w| w.clear(1));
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

pub fn update_body(ctx: &mut MonsterContext<'_>, clip: u16) {
    let pair = crate::pair(ctx);
    let (stance, dead) = pair.encounter.with(|e| (e.synced.stance, e.is_dead()));
    let head_broken = ctx.part_break_state(0) >= 1;

    // 773304: the ground disappears during clip 3, not on the next clip.
    let allow_base = !dead
        && stance == 0
        && !body_clip_disables_surface(clip)
        && (clip != 3 || ctx.character().motion_sample() < 186.);
    let fallen = if matches!(clip, 810 | 811) {
        0x80
    } else {
        0x40
    };
    ctx.set_collision_gates(0x4c0, fallen | if allow_base { 0 } else { 0x400 });
    if dead {
        teardown_body(pair);
        return;
    }
    if walk::enabled() {
        walk::update(ctx, 0, allow_base, head_broken);
        return;
    }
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

pub fn update_tail(ctx: &mut MonsterContext<'_>, clip: u16) {
    let pair = crate::pair(ctx);
    let (stance, dead) = pair.encounter.with(|e| (e.synced.stance, e.is_dead()));
    let allow = !dead
        && stance == 0
        && !tail_clip_disables_surface(clip)
        && (clip != 103 || ctx.character().motion_sample() < 186.);
    // 8A1FEC and 8A2248 use separate gates for walkability and posture.
    let pose = if matches!(clip,101..=103|613..=617|623|624|675|869..=872) {
        0x200
    } else {
        0x100
    };
    ctx.set_collision_gates(0x700, pose | if allow { 0 } else { 0x400 });
    if dead {
        teardown_tail(pair);
        return;
    }
    if walk::enabled() {
        walk::update(ctx, 1, allow, true);
        return;
    }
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
