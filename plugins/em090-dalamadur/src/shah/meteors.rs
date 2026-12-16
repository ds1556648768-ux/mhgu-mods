//! MH4U 773F34 -> 77274C. The table is chosen by the action, independently
//! of stage destruction. P+44 starts counting down only after P+48 expires.
use crate::common::{
    encounter::STANCE_TRANSITIONS,
    meteors::{self, Rock},
};
use mhgu_sdk::{
    hunter::Hunter,
    monster::{ActionId, context::MonsterContext},
    stage::trace_segment,
};

pub(crate) fn schedule(ctx: &MonsterContext<'_>, action: ActionId) {
    let slot = action.slot;
    let (mode, table, duration, delay) = match (action.group, slot) {
        (1, 6..=11) => {
            let i = usize::from(slot - 6);
            let mode = if i < 3 { 1 } else { 3 };
            let duration = if i % 3 == 0 { 1200. } else { 2100. };
            (
                mode,
                i % 3,
                duration,
                [216., 276., 250., 226., 282., 262.][i],
            )
        }
        (2, 0..=5) => {
            let tr = STANCE_TRANSITIONS[usize::from(slot)];
            let delay = [960., 710., 800.][usize::from(tr.from)];
            (tr.meteor_mode, 2, tr.meteor_duration, delay)
        }
        (7, 3 | 4 | 24..=26 | 44..=46) => (2, usize::from(slot / 20), 480., 30.),
        (7, 65..=85) => {
            let mode = if matches!(slot, 65..=67 | 70..=72 | 75..=77 | 83) {
                1
            } else {
                2
            };
            let table = match slot {
                70..=74 => 0,
                75..=79 | 82 => 1,
                _ => 2,
            };
            (mode, table, 300., 60.)
        }
        _ => return,
    };
    meteors::start(ctx, mode, duration + delay, delay, Some(table));
}

// C7CEDC projects the warning sound onto the vertical path at the
// local listener's height. C7D268 tests the actual moving segment instead.
pub(crate) fn warning_height(start: f32) -> f32 {
    unsafe { Hunter::local() }.map_or(start, |h| {
        h.character().position()[1].clamp(start - 20000., start)
    })
}

pub(crate) fn landing(
    ctx: &MonsterContext<'_>,
    start: [f32; 3],
    end: [f32; 3],
) -> Option<[f32; 3]> {
    trace_segment(ctx.character().area(), start, end, 16, 64)
        .filter(|hit| hit.kind & 0x11 != 0)
        .map(|hit| hit.position)
}

// Heavy and mineable meteors use uShell003 no.160, light ones no.162.
pub(crate) fn impact(ctx: &mut MonsterContext<'_>, kind: Rock, pos: [f32; 3]) {
    let row = if kind == Rock::Light {
        super::fx::HDE_LIGHT_IMPACT
    } else {
        super::fx::HDE_METEOR_IMPACT
    };
    ctx.world_attack_at(row, pos, 1., 0., 0.);
    if kind != Rock::Mineable {
        super::PAIR
            .assets
            .body_sound
            .play_monster_cue_at(ctx, 204, pos);
    }
}
