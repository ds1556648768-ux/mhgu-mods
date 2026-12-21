//! The rear follows the front actor by logical joint 200. Both halves use
//! dry rock on Speartip Crag unless the MEF explicitly selects another surface.
use mh4u_monster_port::{
    AttackRow, BodyCarve, BreakReward, CarveGeometry, EffectRoute, Extensions, WorldAttack,
    WorldCapsule,
};

pub const fn route(
    name: &'static str,
    efl: &'static str,
    scale: [f32; 3],
    mask: u32,
) -> EffectRoute {
    EffectRoute {
        name,
        efl,
        scale,
        mask,
    }
}

pub fn tail(icon: [u32; 2]) -> Extensions {
    Extensions {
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
        world_capsules: vec![tremor()],
        relative_root: Some(200),
        effect_surface: Some(0),
        icon_tile: Some(icon),
        ..Default::default()
    }
}

pub fn body(icon: [u32; 2], shah: bool, effect_routes: &'static [EffectRoute]) -> Extensions {
    Extensions {
        scene: Some(if shah {
            crate::intro::shah
        } else {
            crate::intro::dalamadur
        }),
        world_attacks: projectiles(shah),
        effect_routes,
        // The front and rear actors have independent reward tables. 0x83 groups both claws.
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
        effect_surface: Some(0),
        icon_tile: Some(icon),
        skip_tail_model: true,
        ..Default::default()
    }
}

fn projectiles(shah: bool) -> Vec<WorldAttack> {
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
    vec![
        // uShell016 no.21/39, 102B3D0 rows 14/18 or 34/35.
        shell("shell_beam_normal", 800., beam),
        shell("shell_beam_surge", 800., AttackRow { power: 150, ..beam }),
        // uShell029 nos.2–7, 102DFF0 rows 2/2/3 or 4/4/5.
        shell("shell_meteor_heavy", 270., falling),
        shell(
            "shell_meteor_light",
            270.,
            AttackRow {
                power: 45,
                ..falling
            },
        ),
        // uShell001 nos.24/25 and 88/89, 1019F30 rows 64/62 and 81/82.
        shell(
            "breath_multi",
            600.,
            AttackRow {
                guard_knockback: if shah { 40 } else { 60 },
                ..breath
            },
        ),
        shell(
            "breath_single",
            600.,
            AttackRow {
                guard_knockback: if shah { 60 } else { 40 },
                ..breath
            },
        ),
        // uShell003, 101F230 rows 113/114/126/112 or 160/161/162/159.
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
    ]
}

// 8A05C0 fires uShell005 no.4 in addition to the two tail contacts.
// C59698 uses 1025BC8 row 4, shape 22 at 1025978 (a vertical capsule).
fn tremor() -> WorldCapsule {
    WorldCapsule {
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
    }
}
