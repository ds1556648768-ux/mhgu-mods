use super::common::{self, route};
use mh4u_monster_port::{AttackRow, Extensions, WorldAttack, WorldCapsule};

pub fn body() -> Extensions {
    // 9A9624 reads 40-byte rows. Keep the GU response fields at their ETD
    // offsets. The appended world-space shapes replace 4U joint 1001.
    let flight = AttackRow {
        duration: 99,
        reaction: 2,
        guard_knockback: 60,
        element_flags: 1,
        unk26: 47,
        ..Default::default()
    };
    let beam = AttackRow {
        power: 120,
        unblockable_flags: 1,
        stun: 30,
        ..flight
    };
    let falling = AttackRow {
        power: 60,
        guard_flags: 80,
        guard_knockback: 30,
        status_amount: 10,
        stun: 8,
        ..flight
    };
    let breath = AttackRow {
        power: 80,
        stun: 10,
        ..flight
    };
    let impact = AttackRow {
        start_frame: 4,
        duration: 10,
        power: 45,
        guard_flags: 80,
        guard_knockback: 30,
        unk28: 29,
        stun: 30,
        ..flight
    };
    let shell = |name, radius, row| WorldAttack { name, radius, row };
    Extensions {
        world_attacks: vec![
            // uShell016 no.39, 102B3D0 rows 34/35.
            shell("shell_beam_normal", 800., beam),
            shell("shell_beam_surge", 800., AttackRow { power: 150, ..beam }),
            // uShell029 nos.5/6/7, 102DFF0 rows 4/4/5.
            shell("shell_meteor_heavy", 270., falling),
            shell(
                "shell_meteor_light",
                270.,
                AttackRow {
                    power: 45,
                    ..falling
                },
            ),
            // uShell001 nos.88/89, 1019F30 rows 81/82.
            shell(
                "breath_88",
                600.,
                AttackRow {
                    guard_knockback: 40,
                    ..breath
                },
            ),
            shell("breath_89", 600., breath),
            // uShell003, 101F230 rows 160/161/162 and 159.
            shell("meteor_impact", 450., impact),
            shell(
                "breath_impact",
                700.,
                AttackRow {
                    duration: 20,
                    power: 80,
                    guard_flags: 16,
                    stun: 0,
                    ..impact
                },
            ),
            shell(
                "light_impact",
                450.,
                AttackRow {
                    power: 50,
                    ..impact
                },
            ),
            shell(
                "breath_chain",
                450.,
                AttackRow {
                    duration: 20,
                    power: 100,
                    guard_flags: 0,
                    guard_knockback: 60,
                    ..impact
                },
            ),
        ],
        effect_routes: const {
            &[
                route("hyperbeam", "em110_009", [13., 13., 12.], u32::MAX),
                route("heat_enraged", "em110_016", [1.; 3], 8),
                route("heat_coiled", "em110_016", [1.; 3], 16),
                // C4C54C, C4EB80, 101B214. Bank 81, EFL 0 (all) and 1 (layer 2).
                route("breath", "em110_000", [3.5; 3], u32::MAX),
                route("breath_hit_88", "em110_001", [1.; 3], 2),
                route("breath_floor", "em110_001", [1.2; 3], 1),
                route("breath_chain", "em110_001", [1.5; 3], 1),
                route("breath_hit_89", "em110_001", [1.2; 3], 2),
                route("meteor_hit", "em110_005", [1.2; 3], u32::MAX),
            ]
        },
        ..common::body([8, 3])
    }
}

// 8A05C0 fires uShell005 no.4 in addition to the two tail contacts.
// C59698 uses 1025BC8 row 4, shape 22 at 1025978 (a vertical capsule).
pub fn tail() -> Extensions {
    Extensions {
        world_capsules: vec![WorldCapsule {
            attack: WorldAttack {
                name: "tail_tremor",
                radius: 1077.,
                row: AttackRow {
                    duration: 10,
                    reaction: 19,
                    guard_flags: 80,
                    element_flags: 1,
                    unk28: 1,
                    ..Default::default()
                },
            },
            offset: [0., 2292., 0.],
        }],
        ..common::tail([9, 3])
    }
}
