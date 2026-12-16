//! Dalamadur head mining node (`FDC924`: logical bone `5`, local `(0, 350, 400)`, radius `400`,
//! height `600`, count `2`).
//!
//! GU `0x3189B0` follow mode 1 ignores local offsets, so this spawns a world-space `GatherNodeHandle`
//! and updates its world position every tick via `transform_point(&joint_transform(5), [0, 350, 400])`.
//!
use super::encounter::transform_point;
use mhgu_sdk::{
    gather::{GatherKind, GatherNodeHandle, GatherNodeSpec},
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

pub fn update(ctx: &MonsterContext<'_>, clip: u16) {
    let pair = crate::pair(ctx);
    let (stance, dead) = pair.encounter.with(|e| (e.synced.stance, e.is_dead()));
    let head_broken = ctx.part_break_state(0) >= 1;
    if dead {
        teardown(pair);
        return;
    }

    let actor = ctx.actor_address();
    let head_world_pos = ctx
        .character()
        .joint_transform(HEAD_LOGICAL_BONE)
        .map(|mat| transform_point(&mat, HEAD_LOCAL_OFFSET));
    let head_accessible =
        head_broken && (stance == 0 || matches!(clip, 769..=772 | 789..=791 | 809..=811));

    pair.mining.with(|s| {
        if s.owner != 0 && s.owner != actor {
            if let Some(handle) = s.node.take() {
                handle.unregister();
            }
            s.spawned_once = false;
        }
        s.owner = actor;

        if !s.spawned_once
            && head_accessible
            && let Some(pos) = head_world_pos
        {
            let drops = pair.assets.head_drops[usize::from(is_g_rank())];
            let spec = GatherNodeSpec {
                area: ctx.character().area(),
                position: pos,
                radius: 400.0,
                height: 600.0,
                count: 2,
                lifetime_frames: -1.0,
                kind: GatherKind::Mining,
                drops,
            };
            s.node = GatherNodeHandle::spawn(&spec);
            s.spawned_once = s.node.is_some();
        }

        if let Some(handle) = s.node {
            if !handle.is_active() {
                s.node = None;
            } else if head_accessible && let Some(pos) = head_world_pos {
                handle.set_position(pos);
                handle.set_enabled(true);
            } else {
                handle.set_enabled(false);
            }
        }
    });
}
