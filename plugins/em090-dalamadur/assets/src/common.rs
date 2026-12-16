//! The rear follows the front actor by logical joint 200. Both halves use
//! dry rock on Speartip Crag unless the MEF explicitly selects another surface.
use mh4u_monster_port::{BodyCarve, BreakReward, CarveGeometry, EffectRoute, Extensions};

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
        relative_root: Some(200),
        effect_surface: Some(0),
        icon_tile: Some(icon),
        ..Default::default()
    }
}

pub fn body(icon: [u32; 2]) -> Extensions {
    Extensions {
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
