//! em049 EMD +0x88 (0xCC8), model groups and the gather point on the mane.
use mhgu_sdk::{
    gather::{GatherDropRow, GatherKind, GatherNodeHandle, GatherNodeSpec},
    monster::{ActionId, context::MonsterContext},
};

pub fn update(ctx: &mut MonsterContext<'_>) {
    ctx.mark_broken_parts(u16::from(ctx.part_break_reward_mask() & 0x0e));
    if !ctx.locally_owned() {
        return;
    }
    // A stagger on part 7 and the cut stage are independent ETD counters.
    if !ctx.tail_detached()
        && ctx.part_break_stage(7).is_some_and(|n| n > 0)
        && let Some(tip) = ctx.character().joint_position(143)
    {
        ctx.detach_tail(143, tip);
    }
}

pub fn draw(ctx: &mut MonsterContext<'_>, charged: bool, closed: bool) {
    let head = ctx.part_break_state(0);
    let back = ctx.part_break_state(2) > 0;
    let left = ctx.part_break_state(3) > 0;
    let right = ctx.part_break_state(4) > 0;
    let cut = ctx.tail_detached();
    // 859920 chooses exactly one of 08/10/20/40 for the dorsal plates.
    // Reapply after area changes because GU resets the visibility bitset.
    for (group, visible) in [
        (1, true),
        (2, head == 0),
        (3, head >= 1),
        (4, head < 2),
        (5, head >= 2),
        (6, !charged),
        (7, !back && !charged),
        (8, back && !charged),
        (9, charged),
        (10, !back && charged),
        (11, back && charged),
        (12, !back && charged),
        (14, cut),
        (15, true),
        (16, charged),
        (17, !charged),
        (18, charged),
        (19, !left),
        (20, left),
        (21, !right),
        (22, right),
        (23, charged),
        (24, charged && !left),
        (25, charged && !right),
        (26, !closed),
        (50, closed),
        (51, head == 0 && charged),
        (52, closed),
        (101, !cut),
    ] {
        ctx.set_draw_group_visible(group, visible);
    }
}

#[derive(Default)]
pub struct Back {
    node: Option<GatherNodeHandle>,
    opened: bool,
}

impl Back {
    pub fn update(&mut self, ctx: &MonsterContext<'_>, action: ActionId, clip: u16) {
        let prone = matches!(clip, 785 | 786)
            && action.group == 10
            && match action.slot {
                7 => matches!(ctx.break_reaction_part(), 5 | 6),
                20 => matches!(ctx.break_reaction_part(), 3 | 4),
                32 | 167 | 210 | 217 => true,
                _ => false,
            };
        if !prone || !ctx.in_active_area() {
            if let Some(old) = self.node.take() {
                old.unregister();
            }
            if !prone {
                self.opened = false;
            }
        } else if !self.opened {
            // 9357EC + FEC644, table 1003ED4[49] = 1092. This point is
            // available throughout the prone window and closes on recovery.
            const HIGH: &[GatherDropRow] = &[
                GatherDropRow::new(90, 1, 40539),
                GatherDropRow::new(10, 1, 40540),
                GatherDropRow::END,
            ];
            const G: &[GatherDropRow] = &[
                GatherDropRow::new(90, 1, 40539),
                GatherDropRow::new(10, 1, 41507),
                GatherDropRow::END,
            ];
            let spec = GatherNodeSpec {
                area: ctx.character().area(),
                position: ctx.simulation_position(),
                radius: 350.,
                height: 200.,
                count: u16::MAX,
                lifetime_frames: -1.,
                kind: GatherKind::BugNet,
                drops: if crate::g_rank() { G } else { HIGH },
            };
            self.node = GatherNodeHandle::spawn(&spec);
            self.opened = self.node.is_some();
        }
    }
}

impl Drop for Back {
    fn drop(&mut self) {
        if let Some(old) = self.node.take() {
            old.unregister();
        }
    }
}
