use super::common::{self, route};
use mh4u_monster_port::Extensions;

pub fn body() -> Extensions {
    common::body(
        [2, 10],
        false,
        const {
            &[
                route("hyperbeam", "em024_009", [13., 13., 12.], u32::MAX),
                route("heat_enraged", "em024_016", [1.; 3], 8),
                route("aura_hit", "qe008_020", [1.; 3], 0x8000_0000),
                route("heat_coiled", "em024_016", [1.; 3], 16),
                // C4C54C, C4EB80, 101B214. Bank 35/81, EFL 0 (all) and 1 (layer 2).
                route("breath", "em024_000", [3.5; 3], u32::MAX),
                route("breath_hit_multi", "em024_001", [1.; 3], 2),
                route("breath_floor", "em024_001", [1.2; 3], 1),
                route("breath_chain", "em024_001", [1.5; 3], 1),
                route("breath_hit_single", "em024_001", [1.2; 3], 2),
                route("meteor_hit", "em024_005", [1.2; 3], u32::MAX),
            ]
        },
    )
}
