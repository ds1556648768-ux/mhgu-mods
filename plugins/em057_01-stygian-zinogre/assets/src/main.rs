//! Specialize the shared em048 commands and shell contacts for the 4U subspecies.
use anyhow::Result;
use mh4u_monster_port::{
    AttackRow, BodyCarve, BreakReward, CarveGeometry, EffectRoute, Extensions, JointPose,
    WorldAttack, single_area,
};

mod commands;

const fn route(name: &'static str, efl: &'static str, mask: u32) -> EffectRoute {
    EffectRoute {
        name,
        efl,
        mask,
        scale: [1.; 3],
    }
}

const ROUTES: &[EffectRoute] = &[
    // 322F18: bank 58 slot 9 follows joint 2 across motions.
    route("back_low", "em049_000", 2),
    route("back_mid", "em049_000", 4),
    route("back_full", "em049_000", 1),
    route("paw", "em049_003", 1),
    route("charged_paw", "em049_003", 2),
    // C89184 / C892F0: bank 58 slots 20 and 22.
    route("dracophage", "em049_015", 1),
    route("bug_impact", "em049_017", 1),
    route("bug_fade", "em049_017", 2),
];

fn main() -> Result<()> {
    mh4u_monster_port::run(Extensions {
        // MH4U quests 10603, 10616 and 10930, first icon at +0xe8.
        icon_tile: Some([1, 7]),
        // 30E16C assigns species 48 and 49 to battle bank 2, track 21.
        battle_track: Some(21),
        // em049 EMD +0x80. Keep the first horn crack and require both forelegs for slot 2.
        break_rewards: &[
            (8, BreakReward::None),
            (2, BreakReward::Any(1)),
            (3, BreakReward::All(2)),
            (4, BreakReward::Any(3)),
        ],
        carve_geometry: CarveGeometry {
            body: Some(BodyCarve {
                joint: 2,
                radius: 340,
            }),
            tail_radius: Some(200),
        },
        edit_commands: Some(single_area),
        native_handlers: commands::HANDLERS,
        native_queries: commands::QUERIES,
        // All three Sanctuary quests share ordinary dry ground (C09908).
        effect_surface: Some(0),
        // Use the current stage's PEC for dust, including mixed lightning impacts.
        stage_dust_color: true,
        // Same additive blend as GU em057_00's dorsal sheets.
        additive_glow: &["em049_03_BM"],
        // 859004 normally supplies the lateral claws after LMT sampling.
        // 527 has their authored stance, including the mirrored left side.
        joint_pose: Some(JointPose {
            reference: 527,
            clips: &[2, 528, 529, 530, 531, 532],
            joints: &[41, 42, 51, 52],
        }),
        effect_routes: ROUTES,
        // uShell046::init (C89184), 10307E0. All five trajectories share
        // damage parameters. The projectile owns the radius and lifetime.
        world_attacks: vec![
            WorldAttack {
                name: "dracophage",
                radius: 100.,
                row: AttackRow {
                    duration: 99,
                    power: 60,
                    reaction: 31,
                    guard_knockback: 30,
                    element_flags: 0x21,
                    status_flags: 0x40080,
                    unk26: 2,
                    stun: 20,
                    ..Default::default()
                },
            },
            // uShell044 type 3 (C87F10), 10300D0 + 3*40 and shape 1030078.
            WorldAttack {
                name: "dragon_bolt",
                radius: 200.,
                row: AttackRow {
                    start_frame: 50,
                    duration: 10,
                    power: 80,
                    reaction: 31,
                    guard_flags: 0x40,
                    guard_knockback: 30,
                    element_flags: 0x21,
                    status_flags: 0x40080,
                    unk26: 2,
                    stun: 20,
                    ..Default::default()
                },
            },
        ],
        ..Default::default()
    })
}
