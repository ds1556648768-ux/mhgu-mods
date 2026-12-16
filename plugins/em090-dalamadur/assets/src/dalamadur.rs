use super::common::{self, route};
use mh4u_monster_port::{AttackRow, Extensions, WorldAttack};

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

pub fn body() -> Extensions {
    Extensions {
        effect_routes: const {
            &[
                route("hyperbeam", "em024_009", [13., 13., 12.], u32::MAX),
                route("heat_enraged", "em024_016", [1.; 3], 8),
                route("heat_coiled", "em024_016", [1.; 3], 16),
            ]
        },
        world_attacks: vec![
            shell("shell_beam_normal", 800., 120, 3, 32, [17, 6]),
            shell("shell_beam_surge", 800., 150, 3, 32, [20, 6]),
            shell("shell_meteor_heavy", 270., 60, 2, 0, [8, 4]),
            shell("shell_meteor_light", 270., 45, 2, 0, [6, 3]),
        ],
        ..common::body([2, 10])
    }
}
