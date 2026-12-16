//! The per-actor draw choices from 81D4F13A, including the two wing breaks.
use crate::{COLLAPSE, WAKE_WAIT, port::*, with_state};
use mhgu_sdk::monster::{ActionId, context::MonsterContext};

pub(super) fn apply(ctx: &mut MonsterContext<'_>, phase: u8, broken: u16) {
    for &(group, phases, required, forbidden) in BODY_GROUPS {
        let visible =
            phases & phase != 0 && broken & required == required && broken & forbidden == 0;
        ctx.set_draw_group_visible(group, visible);
    }
}

pub(super) fn update(ctx: &mut MonsterContext<'_>, action: ActionId) {
    let awake = with_state(ctx, |s| s.synced.awake);
    let phase = if matches!(action, COLLAPSE | WAKE_WAIT) {
        1
    } else if awake {
        4
    } else if ctx.is_enraged() {
        2
    } else {
        1
    };
    let mut broken = u16::from(ctx.tail_detached());
    for (i, (part, threshold)) in BODY_BREAKS.into_iter().enumerate() {
        if ctx.part_break_state(part) >= threshold {
            broken |= 2 << i;
        }
    }
    apply(ctx, phase, broken);
}
