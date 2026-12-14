//! Draw-group visibility, part-break reward reporting, and dynamic hitzone switching
//! for Dalamadur body (`em090_00`) and tail (`em091_00`).
//!
//! Verified against MH4U `em_data.arc` EMD `+0x80/+0x88`, `0x76D5A0`, `0x89FE4C`,
//! `0x772B44` (`0x772C60`), `0x77320C`, `0x8A1FEC` (`0x8A2088`), and `0x948378`.
use crate::shared::ENCOUNTER;
use mhgu_sdk::monster::context::MonsterContext;

/// All 34 sparse draw groups present in `em024.mod`.
const ALL_GROUPS: &[u16] = &[
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25,
    100, 101, 102, 103, 104, 105, 106, 107, 108,
];

/// Draw groups belonging exclusively to the front body (`em090_00`) plus unused group `23`.
const BODY_ONLY_GROUPS: &[u16] = &[
    0, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 15, 23, 24, 25, 100, 101, 102, 103, 104, 105,
];

/// Draw groups belonging exclusively to the rear/tail (`em091_00`) plus unused group `23`.
const TAIL_ONLY_GROUPS: &[u16] = &[1, 16, 17, 18, 19, 20, 21, 22, 23, 106, 107, 108];

/// Hide every draw group, then turn on the exact initial set for body or tail.
pub fn init_draw_groups(ctx: &mut MonsterContext<'_>, is_body: bool) {
    for &g in ALL_GROUPS {
        ctx.set_draw_group_visible(g, false);
    }
    let initial: &[u16] = if is_body {
        &[0, 4, 6, 8, 11, 100, 101, 102, 103, 104]
    } else {
        &[1, 16, 18, 20, 107]
    };
    for &g in initial {
        ctx.set_draw_group_visible(g, true);
    }
}

/// Apply all part-break draw-group swaps, rage glow, part-break masks, reward reports,
/// and dynamic hitzone rows for Dalamadur front body (`em090_00`).
pub fn sync_body(ctx: &mut MonsterContext<'_>) {
    let (parts, enraged) = ENCOUNTER.with(|e| (e.part_counts, e.enraged));
    let p0 = parts[0]; // Head
    let p1 = parts[1]; // Left claw
    let p2 = parts[2]; // Right claw
    let p3 = parts[3]; // Chest
    let p4 = parts[4]; // Back fin

    // GU resets the 512-bit draw-group mask to all-0xFF during model reinit; force all
    // tail-only groups off on every sync so the rear meshes never leak onto the front entity.
    for &g in TAIL_ONLY_GROUPS {
        ctx.set_draw_group_visible(g, false);
    }

    // Exact EMD +0x88 draw-group visibility table (`em024`, 0x1328).
    ctx.set_draw_group_visible(0, true);
    ctx.set_draw_group_visible(100, true);

    ctx.set_draw_group_visible(101, p0 < 1);
    ctx.set_draw_group_visible(102, p0 < 1);
    ctx.set_draw_group_visible(2, p0 >= 1);
    ctx.set_draw_group_visible(3, p0 >= 1);

    ctx.set_draw_group_visible(4, p0 < 4);
    ctx.set_draw_group_visible(5, p0 >= 4);

    ctx.set_draw_group_visible(6, p1 < 3);
    ctx.set_draw_group_visible(7, p1 >= 3);

    ctx.set_draw_group_visible(8, p2 < 3);
    ctx.set_draw_group_visible(9, p2 >= 3);

    ctx.set_draw_group_visible(103, p3 < 1);
    ctx.set_draw_group_visible(10, p3 >= 1);
    ctx.set_draw_group_visible(11, p3 < 2);
    ctx.set_draw_group_visible(12, p3 >= 2);

    ctx.set_draw_group_visible(104, p4 < 1);
    ctx.set_draw_group_visible(13, p4 >= 1);
    ctx.set_draw_group_visible(105, p4 == 1);
    ctx.set_draw_group_visible(15, p4 >= 2);

    // Overheated glow overlay (`XfB__m00_ang`, groups 24 & 25).
    ctx.set_draw_group_visible(24, enraged);
    ctx.set_draw_group_visible(25, enraged);

    // Persistent broken-parts mask bits (MH4U 0x77320C).
    let mut mask = 0u16;
    if p0 >= 1 { mask |= 0x4000; }
    if p1 >= 3 { mask |= 0x2000; }
    if p2 >= 3 { mask |= 0x1000; }
    if p3 >= 1 { mask |= 0x8000; }
    if p4 >= 2 { mask |= 0x0800; }
    if mask != 0 {
        ctx.mark_broken_parts(mask);
    }

    // Report part-break reward slots (matching `rewards.json` species 90, conditions 1..=4).
    if p0 >= 4 {
        ctx.report_part_break_reward(1); // Head (condition 0 -> part_break_1)
    }
    if p3 >= 2 {
        ctx.report_part_break_reward(2); // Chest (condition 1 -> part_break_2)
    }
    if p4 >= 2 {
        ctx.report_part_break_reward(3); // Back (condition 2 -> part_break_3)
    }
    if p1 >= 3 && p2 >= 3 {
        ctx.report_part_break_reward(4); // Both claws (MH4U 131 = 0x83 -> part_break_4)
    }

    // Dynamic hitzone switching (verified ARM32 instructions in MH4U `0x772B44` / `0x772C60`):
    // Enraged: slots 0..5 -> alt rows [5, 6, 7, 4, 4, 1].
    // Calm: p0>=1 -> (0, 0), p3>=1 -> (2, 2), p2>=3 -> (3, 3), p1>=3 -> (4, 3).
    ctx.reset_hit_zones();
    if enraged {
        const ENRAGED_ROWS: [u8; 6] = [5, 6, 7, 4, 4, 1];
        for (slot, &alt) in ENRAGED_ROWS.iter().enumerate() {
            ctx.set_hit_zone(slot as u8, alt);
        }
    } else {
        if p0 >= 1 {
            ctx.set_hit_zone(0, 0);
        }
        if p3 >= 1 {
            ctx.set_hit_zone(2, 2);
        }
        if p2 >= 3 {
            ctx.set_hit_zone(3, 3);
        }
        if p1 >= 3 {
            ctx.set_hit_zone(4, 3);
        }
    }
}

/// Apply all part-break draw-group swaps, tail sever, reward reports, and dynamic hitzones
/// for Dalamadur rear/tail (`em091_00`).
pub fn sync_tail(ctx: &mut MonsterContext<'_>) {
    let (parts, enraged, severed) = ENCOUNTER.with(|e| (e.part_counts, e.enraged, e.tail_severed));
    let p5 = parts[5]; // Rear coil
    let p6 = parts[6]; // Tail shell
    let p7 = parts[7]; // Tail blade / severable tip

    // Force all body-only groups off on every sync so front meshes never leak onto the tail entity.
    for &g in BODY_ONLY_GROUPS {
        ctx.set_draw_group_visible(g, false);
    }

    // Exact EMD +0x88 draw-group visibility table (`em083`, 0x9A4).
    ctx.set_draw_group_visible(1, true);
    ctx.set_draw_group_visible(107, true);

    ctx.set_draw_group_visible(16, p5 < 1);
    ctx.set_draw_group_visible(17, p5 >= 1);

    ctx.set_draw_group_visible(18, p6 < 1);
    ctx.set_draw_group_visible(19, p6 >= 1);

    ctx.set_draw_group_visible(20, p7 < 1);
    ctx.set_draw_group_visible(21, p7 >= 1);
    ctx.set_draw_group_visible(106, p7 >= 1 && !severed);
    ctx.set_draw_group_visible(22, severed);
    ctx.set_draw_group_visible(108, enraged && !severed);

    // Report part-break reward slots (matching `rewards.json` species 91, conditions 1..=2).
    if p5 >= 1 {
        ctx.report_part_break_reward(1); // Rear coil (condition 0 -> part_break_1)
    }
    if p6 >= 1 {
        ctx.report_part_break_reward(2); // Tail shell (condition 1 -> part_break_2)
    }

    // Dynamic hitzone switching (verified ARM32 instructions in MH4U `0x8A1FEC` / `0x8A2088`):
    // Enraged: (2, 3), (3, 4), (4, 5).
    // Calm: p7>=1 -> (2, 0); severed -> (3, 4) else if p7>=1 -> (3, 1); p5>=1 -> (4, 2).
    ctx.reset_hit_zones();
    if enraged {
        ctx.set_hit_zone(2, 3);
        ctx.set_hit_zone(3, 4);
        ctx.set_hit_zone(4, 5);
    } else {
        if p7 >= 1 {
            ctx.set_hit_zone(2, 0);
        }
        if severed {
            ctx.set_hit_zone(3, 4);
        } else if p7 >= 1 {
            ctx.set_hit_zone(3, 1);
        }
        if p5 >= 1 {
            ctx.set_hit_zone(4, 2);
        }
    }
}
