//! Dalamadur head mining node (`FDC924`: logical bone `5`, local `(0, 350, 400)`, radius `400`,
//! height `600`, count `2`).
//!
//! GU `0x3189B0` follow mode 1 ignores local offsets, so this spawns a world-space `GatherNodeHandle`
//! and updates its world position every tick via `transform_point(&joint_transform(5), [0, 350, 400])`.
//!
//! Drops verified against MH4U `0x1001486` (HR) and `0x1002936` (G-Rank):
//! - HR: `40679` (Dalamadur Gazer) 20%, `40681` (Dalamadur Glaive) 80%.
//! - G:  `40679` (Dalamadur Gazer) 20%, `41370` (Dalamadur Glaive+) 80%.
use crate::shared::{ENCOUNTER, transform_point};
use mhgu_sdk::{
    monster::{
        context::MonsterContext,
        world::{GatherDropRow, GatherKind, GatherNodeHandle, GatherNodeSpec},
    },
    scene::{QuestRank, Scene},
    sync::Shared,
};

const HEAD_LOGICAL_BONE: u16 = 5;
const HEAD_LOCAL_OFFSET: [f32; 3] = [0.0, 350.0, 400.0];

static HEAD_DROPS_HR: [GatherDropRow; 3] = [
    GatherDropRow::new(20, 1, 40679),
    GatherDropRow::new(80, 1, 40681),
    GatherDropRow::END,
];

static HEAD_DROPS_G: [GatherDropRow; 3] = [
    GatherDropRow::new(20, 1, 40679),
    GatherDropRow::new(80, 1, 41370),
    GatherDropRow::END,
];

pub fn is_g_rank() -> bool {
    matches!(Scene::quest_rank(), Some(QuestRank::G))
}

struct HeadMiningState {
    owner: u32,
    node: Option<GatherNodeHandle>,
    spawned_once: bool,
}

static STATE: Shared<HeadMiningState> = Shared::new(HeadMiningState {
    owner: 0,
    node: None,
    spawned_once: false,
});

pub fn teardown() {
    STATE.with(|s| {
        if let Some(handle) = s.node.take() {
            handle.unregister();
        }
        s.owner = 0;
        s.spawned_once = false;
    });
}

pub fn update(ctx: &MonsterContext<'_>, clip: u16) {
    let (stance, head_broken, dead) =
        ENCOUNTER.with(|e| (e.stance, e.part_counts[0] >= 1, e.is_dead()));
    if dead {
        teardown();
        return;
    }

    let actor = ctx.actor_address();
    let head_world_pos = ctx
        .character()
        .joint_transform(HEAD_LOGICAL_BONE)
        .map(|mat| transform_point(&mat, HEAD_LOCAL_OFFSET));
    let head_accessible = head_broken
        && (stance == 0 || matches!(clip, 769..=772 | 789..=791 | 809..=811));

    STATE.with(|s| {
        if s.owner != 0 && s.owner != actor {
            if let Some(handle) = s.node.take() {
                handle.unregister();
            }
            s.spawned_once = false;
        }
        s.owner = actor;

        if !s.spawned_once && head_accessible && let Some(pos) = head_world_pos {
            let drops: &'static [GatherDropRow] = if is_g_rank() {
                &HEAD_DROPS_G
            } else {
                &HEAD_DROPS_HR
            };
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
