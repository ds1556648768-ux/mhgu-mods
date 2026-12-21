use super::common::{self, route};
use mh4u_monster_port::Extensions;

pub fn body() -> Extensions {
    common::body(
        [8, 3],
        true,
        const {
            &[
                route("hyperbeam", "em110_009", [13., 13., 12.], u32::MAX),
                route("heat_enraged", "em110_016", [1.; 3], 8),
                route("aura_hit", "qe008_020", [1.; 3], 0x8000_0000),
                route("ground_hit", "qe008_020", [1.; 3], 1),
                route("heat_coiled", "em110_016", [1.; 3], 16),
                // C4C54C, C4EB80, 101B214. Bank 35/81, EFL 0 (all) and 1 (layer 2).
                route("breath", "em110_000", [3.5; 3], u32::MAX),
                route("breath_hit_multi", "em110_001", [1.; 3], 2),
                route("breath_floor", "em110_001", [1.2; 3], 1),
                route("breath_chain", "em110_001", [1.5; 3], 1),
                route("breath_hit_single", "em110_001", [1.2; 3], 2),
                route("meteor_hit", "em110_005", [1.2; 3], u32::MAX),
                route("ground_200", "em110_200", [1.; 3], 1),
                route("cool_200", "em110_200", [1.; 3], 2),
                route("ground_203", "em110_203", [1.; 3], 1),
                route("cool_203", "em110_203", [1.; 3], 2),
                route("ground_204", "em110_204", [1.; 3], 1),
                route("cool_204", "em110_204", [1.; 3], 2),
            ]
        },
    )
}
