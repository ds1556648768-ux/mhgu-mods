//! Dalamadur live head carve (`FDC924`: logical bone `5`, local `(0, 350, 400)`, radius `400`,
//! height `600`, count `2`).
//!
//! GU `0x3189B0` follow mode 1 ignores local offsets, so this spawns a world-space `GatherNodeHandle`
//! and updates its world position every tick via `transform_point(&joint_transform(5), [0, 350, 400])`.
//!
use super::encounter::transform_point;
use mhgu_sdk::{
    gather::{self, GatherKind, GatherNodeHandle, GatherNodeSpec},
    monster::context::MonsterContext,
    scene::{QuestRank, Scene},
};

const HEAD_LOGICAL_BONE: u16 = 5;
const HEAD_LOCAL_OFFSET: [f32; 3] = [0.0, 350.0, 400.0];

pub fn is_g_rank() -> bool {
    matches!(Scene::quest_rank(), Some(QuestRank::G))
}

pub(super) struct HeadMiningState {
    owner: u32,
    node: Option<GatherNodeHandle>,
    spawned_once: bool,
}

impl HeadMiningState {
    pub(super) const EMPTY: Self = Self {
        owner: 0,
        node: None,
        spawned_once: false,
    };
}

pub fn teardown(pair: &super::Pair) {
    pair.mining.with(|s| {
        if let Some(handle) = s.node.take() {
            handle.unregister();
        }
        s.owner = 0;
        s.spawned_once = false;
    });
}

pub fn update(ctx: &MonsterContext<'_>) {
    let pair = crate::pair(ctx);
    let dead = pair.encounter.with(|e| e.is_dead());
    if dead {
        teardown(pair);
        return;
    }

    let actor = ctx.actor_address();
    let head_world_pos = ctx
        .character()
        .joint_transform(HEAD_LOGICAL_BONE)
        .map(|mat| transform_point(&mat, HEAD_LOCAL_OFFSET));

    pair.mining.with(|s| {
        if s.owner != 0 && s.owner != actor {
            if let Some(handle) = s.node.take() {
                handle.unregister();
            }
            s.spawned_once = false;
        }
        s.owner = actor;

        if !s.spawned_once
            && let Some(pos) = head_world_pos
        {
            let drops = pair.assets.head_drops[usize::from(is_g_rank())];
            let spec = GatherNodeSpec {
                area: ctx.character().area(),
                position: pos,
                radius: 400.0,
                height: 600.0,
                count: 2 + u16::from(gather::extra_carve()),
                lifetime_frames: -1.0,
                kind: GatherKind::Carve,
                drops,
            };
            s.node = GatherNodeHandle::spawn(&spec);
            s.spawned_once = s.node.is_some();
        }

        if let Some(handle) = s.node {
            if !handle.is_active() {
                s.node = None;
            } else if let Some(pos) = head_world_pos {
                handle.set_position(pos);
                handle.set_enabled(true);
            } else {
                handle.set_enabled(false);
            }
        }
    });
}

/// 926044 initially projects both nodes to the actor's floor. 773CC8
/// and 8A2A68 then overwrite the *whole* cylinder from the front skeleton.
/// The rear actor's joint 101 remains in its bind pose.
pub(super) fn corpse(ctx: &mut MonsterContext<'_>, terminal: bool) {
    let pair = crate::pair(ctx);
    let front = ctx.kind() == pair.assets.body;
    if terminal {
        // Each peer runs its own GU gather manager, including a guest
        // which is not simulating either monster.
        let point = ctx.finish_slain_motion_tracked();
        if front {
            pair.body.with(|s| s.carve = point);
        } else {
            pair.tail.with(|s| s.carve = point);
        }
    }
    let point = if front {
        pair.body.with(|s| s.carve)
    } else {
        pair.tail.with(|s| s.carve)
    };
    let Some(point) = point else {
        return;
    };
    let (matrix, offset, height) = if front {
        (ctx.character().joint_transform(5), [80., 150., 200.], 880.)
    } else {
        let owner = pair.encounter.with(|e| e.body_actor);
        let Some(body) = (unsafe { MonsterContext::from_raw(owner) }) else {
            return;
        };
        if body.kind() != pair.assets.body || body.character().area() != ctx.character().area() {
            return;
        }
        (
            body.character().joint_transform(101),
            [-860., -930., -630.],
            1400.,
        )
    };
    if let Some(m) = matrix {
        point.set_volume(transform_point(&m, offset), height);
    }
}
