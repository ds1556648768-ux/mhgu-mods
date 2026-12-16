//! Dalamadur's attached rear actor and effects invoked by native callbacks.
use mh4u_monster_port::{
    AttackRow, BodyCarve, BreakReward, CarveGeometry, EffectRoute, Extensions, WorldAttack,
};

fn shell(
    name: &'static str,
    radius: f32,
    power: u16,
    reaction: u8,
    guard_flags: u8,
    extra: [u8; 2],
) -> WorldAttack {
    WorldAttack {
        name,
        radius,
        row: AttackRow {
            duration: 180,
            power,
            reaction,
            guard_flags,
            guard_knockback: 2,
            unk28: extra[0],
            raw_30_32: [0, extra[1]],
            ..Default::default()
        },
    }
}

fn main() -> anyhow::Result<()> {
    mh4u_monster_port::run_entities(|role| {
        Ok(match role {
            "tail" => Extensions {
                break_rewards: &[
                    (0, BreakReward::Any(1)),
                    (1, BreakReward::Any(2)),
                    (8, BreakReward::None),
                ],
                carve_geometry: CarveGeometry {
                    body: Some(BodyCarve {
                        joint: 101,
                        radius: 1700,
                    }),
                    tail_radius: Some(350),
                },
                relative_root: Some(200),
                icon_tile: Some([3, 10]),
                ..Default::default()
            },
            "body" => Extensions {
                // em024 and em083 have independent reward tables. 0x83 groups both claws.
                break_rewards: &[
                    (0, BreakReward::Any(1)),
                    (1, BreakReward::Any(2)),
                    (2, BreakReward::Any(3)),
                    (0x83, BreakReward::All(4)),
                    (8, BreakReward::None),
                ],
                carve_geometry: CarveGeometry {
                    body: Some(BodyCarve {
                        joint: 5,
                        radius: 1200,
                    }),
                    tail_radius: None,
                },
                icon_tile: Some([2, 10]),
                skip_tail_model: true,
                // These contacts aren't ETD attacks. Keep their GU response bytes local.
                world_attacks: vec![
                    shell("shell_beam_normal", 800., 120, 3, 32, [17, 6]),
                    shell("shell_beam_surge", 800., 150, 3, 32, [20, 6]),
                    shell("shell_meteor_heavy", 270., 60, 2, 0, [8, 4]),
                    shell("shell_meteor_light", 270., 45, 2, 0, [6, 3]),
                ],
                effect_routes: &[
                    // uEffect015 row 2 (FD16F8), XY curve FD1514 and 12000 / 1000 length.
                    EffectRoute {
                        name: "hyperbeam",
                        efl: "em024_009",
                        scale: [13., 13., 12.],
                        mask: u32::MAX,
                    },
                    // 326A6C selects one heat layer on joint 4 or 101.
                    EffectRoute {
                        name: "heat_enraged",
                        efl: "em024_016",
                        scale: [1.; 3],
                        mask: 8,
                    },
                    EffectRoute {
                        name: "heat_coiled",
                        efl: "em024_016",
                        scale: [1.; 3],
                        mask: 16,
                    },
                ],
                ..Default::default()
            },
            _ => anyhow::bail!("unexpected actor {role}"),
        })
    })
}
