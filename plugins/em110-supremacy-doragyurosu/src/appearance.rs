//! The per-actor draw choices from 81D4F13A, including the two wing breaks.
use crate::{COLLAPSE, WAKE_WAIT, port::*, with_state};
use mhgu_sdk::monster::{ActionId, context::MonsterContext};

// 81D4E01C reads the second count of EMD 150..=157 for standard quests.
// The two wing tips share their corresponding wing's stagger counter.
const BREAKS: [(usize, i16, u16); 8] = {
    let parts = [0, 1, 2, 3, 2, 3, 5, 6];
    let mut out = [(0, 0, 0); 8];
    let mut i = 0;
    while i < out.len() {
        out[i] = (parts[i], EMD[150 + i].shorts[1], 2 << i);
        i += 1;
    }
    out
};

// Map actor+2908 break bits onto GU's five part-break reward slots:
// 1: head/horn, 2: back/spine, 3: wing membranes (L/R), 4: wing tips (L/R), 5: sub-tails/claws (L/R).
const REWARD_SLOTS: [(u8, u16); 5] = [
    (1, 0x002),
    (2, 0x004),
    (3, 0x008 | 0x010),
    (4, 0x020 | 0x040),
    (5, 0x080 | 0x100),
];

pub(super) fn apply(ctx: &mut MonsterContext<'_>, phase: u8, broken: u16) {
    for &(group, phases, required, forbidden) in BODY_GROUPS {
        let visible =
            phases & phase != 0 && broken & required == required && broken & forbidden == 0;
        ctx.set_draw_group_visible(group, visible);
    }
}

pub(super) fn update(ctx: &mut MonsterContext<'_>, action: ActionId) {
    let (awake, counts) = with_state(ctx, |s| (s.awake, s.part_hits));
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
    for (part, threshold, bit) in BREAKS {
        let hits = counts[part].max(ctx.part_break_state(part as u8));
        if i16::from(hits) >= threshold {
            broken |= bit;
        }
    }
    if ctx.locally_owned() {
        for (slot, bits) in REWARD_SLOTS {
            if broken & bits != 0 {
                ctx.report_part_break_reward(slot);
            }
        }
    }
    apply(ctx, phase, broken);
}
