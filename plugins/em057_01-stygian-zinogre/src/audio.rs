//! Cues requested by the 4U action and shell handlers in addition to MSS.
use crate::port;
use mhgu_sdk::{
    monster::{ActionId, context::MonsterContext},
    sound::Bank,
};

pub static BANK: Bank = Bank::new(port::SOUND_BODY);

pub fn motion(
    ctx: &MonsterContext<'_>,
    id: ActionId,
    clip: u16,
    charged: bool,
    crossed: impl Fn(f32) -> bool,
) {
    // 8588B8, 84C280, 84DD44 and 857BA8. Motion samples are in the
    // original LMT time domain, even when GU skips a sample.
    let markers: &[(u16, u16, u16)] = match (id.group, id.slot, clip) {
        (1, 3 | 20, 20) => &[(74, 207, 2), (82, 209, 2), (122, 207, 2), (170, 207, 2)],
        (1, _, 19) => &[
            (22, 207, 2),
            (22, 209, 2),
            (70, 207, 2),
            (112, 209, 2),
            (118, 207, 2),
            (166, 207, 2),
        ],
        (2, 38 | 39, 26 | 27) => &[
            (28, 207, 2),
            (28, 209, 2),
            (76, 207, 2),
            (98, 209, 2),
            (124, 207, 2),
        ],
        (2, 40, 3) => &[
            (22, 207, 2),
            (22, 209, 2),
            (70, 207, 2),
            (92, 209, 2),
            (118, 207, 2),
            (162, 209, 2),
            (166, 207, 2),
            (214, 207, 2),
            (232, 209, 2),
            (262, 207, 2),
        ],
        (7, 113 | 115, 20) => &[
            (2, 207, 2),
            (22, 207, 2),
            (42, 207, 2),
            (62, 207, 2),
            (82, 207, 2),
            (94, 219, 2),
        ],
        (7, _, 543) => &[(4, 209, 2), (16, 207, 2)],
        (7, _, 527 | 530) if charged => &[(132, 204, 140)],
        (7, _, 549 | 550) if charged => &[(146, 204, 140)],
        (7, _, 538) if charged => &[(72, 208, 1), (76, 208, 1), (82, 208, 1)],
        _ => &[],
    };
    for &(frame, cue, joint) in markers {
        if crossed(frame.into()) {
            let p = ctx
                .character()
                .joint_position(joint)
                .unwrap_or_else(|| ctx.simulation_position());
            BANK.play_monster_cue_at(ctx, cue, p);
        }
    }
    if id.group == 7 && clip == 20 && (100..=260).step_by(20).any(|i| crossed(i as f32)) {
        BANK.play_monster_cue_at(ctx, 220, ctx.world_offset([0., -90., 60.]));
    }
}
