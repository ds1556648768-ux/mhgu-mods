//! Draw-group visibility, part-break masks and dynamic hitzone switching
//! for Dalamadur body (`em096_00`) and tail (`em097_00`).
//!
//! Verified against MH4U `em_data.arc` EMD `+0x80/+0x88`, `0x76D5A0`, `0x89FE4C`,
//! `0x772B44` (`0x772C60`), `0x77320C`, `0x8A1FEC` (`0x8A2088`), and `0x948378`.
use mhgu_sdk::monster::context::MonsterContext;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum MaterialState {
    Calm,
    Angry,
    Dead,
}

// 76D5A0 initializes both materials. 7746F0 changes the glow only on
// transitions into or out of anger, so calm -> death retains its clock.
pub(super) fn sync_materials(ctx: &MonsterContext<'_>) {
    use MaterialState::*;
    let pair = crate::pair(ctx);
    let action = ctx.current_action();
    let next = if matches!((action.group, action.slot), (11 | 14, _) | (12, 255)) {
        Dead
    } else if pair.encounter.with(|e| e.synced.enraged) {
        Angry
    } else {
        Calm
    };
    let old = pair.body.with(|s| s.materials);
    if old == Some(next) {
        return;
    }
    let model = ctx.character();
    let eye = match next {
        Calm => c"breath",
        Angry => c"anger",
        Dead => c"death",
    };
    let eyes_ready = model.select_material_animation(1, eye);
    let glow_ready = if old.is_none() || old == Some(Angry) || next == Angry {
        model.select_material_animation(2, if next == Angry { c"anger" } else { c"usually" })
    } else {
        true
    };
    // During model initialization either set can still be missing.
    if eyes_ready && glow_ready {
        pair.body.with(|s| s.materials = Some(next));
    }
}

/// All 34 sparse draw groups present in `em024.mod`.
const ALL_GROUPS: &[u16] = &[
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 100,
    101, 102, 103, 104, 105, 106, 107, 108,
];

/// Draw groups belonging exclusively to the front body (`em096_00`) plus unused group `23`.
const BODY_ONLY_GROUPS: &[u16] = &[
    0, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 15, 23, 24, 25, 100, 101, 102, 103, 104, 105,
];

/// Draw groups belonging exclusively to the rear/tail (`em097_00`) plus unused group `23`.
const TAIL_ONLY_GROUPS: &[u16] = &[1, 16, 17, 18, 19, 20, 21, 22, 23, 106, 107, 108];

/// Hide every draw group, then turn on the exact initial set for body or tail.
pub fn init_draw_groups(ctx: &mut MonsterContext<'_>, is_body: bool) {
    let pair = crate::pair(ctx);
    if pair.is_shah() {
        crate::shah::overheat::hide_overlays(ctx);
    }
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

/// Apply part-break draw-group swaps, rage glow, persistent masks
/// and dynamic hitzone rows for Dalamadur front body (`em096_00`).
pub fn sync_body(ctx: &mut MonsterContext<'_>) {
    let pair = crate::pair(ctx);
    let (enraged, hot) = pair
        .encounter
        .with(|e| (e.synced.enraged, e.synced.heat.parts));
    let p0 = ctx.part_break_state(0); // Head
    let p1 = ctx.part_break_state(1); // Left claw
    let p2 = ctx.part_break_state(2); // Right claw
    let p3 = ctx.part_break_state(3); // Chest
    let p4 = ctx.part_break_state(4); // Back fin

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
    if p0 >= 1 {
        mask |= 0x4000;
    }
    if p1 >= 3 {
        mask |= 0x2000;
    }
    if p2 >= 3 {
        mask |= 0x1000;
    }
    if p3 >= 1 {
        mask |= 0x8000;
    }
    if p4 >= 2 {
        mask |= 0x0800;
    }
    if mask != 0 {
        ctx.mark_broken_parts(mask);
    }

    ctx.reset_hit_zones();
    let parts = [p0, p1, p2, p3, p4];
    if pair.is_shah() {
        crate::shah::overheat::sync_parts(ctx, parts, hot);
    } else {
        crate::dalamadur::sync_parts(ctx, parts, enraged);
    }
}

/// Apply part-break draw-group swaps, tail sever and dynamic hitzones
/// for Dalamadur rear/tail (`em097_00`).
pub fn sync_tail(ctx: &mut MonsterContext<'_>) {
    let pair = crate::pair(ctx);
    let (enraged, severed) = pair
        .encounter
        .with(|e| (e.synced.enraged, e.synced.tail_severed));
    let p5 = ctx.part_break_state(5); // Rear coil
    let p6 = ctx.part_break_state(6); // Tail shell
    let p7 = ctx.part_break_state(7); // Tail blade / severable tip

    // Force all body-only groups off on every sync so front meshes never leak onto the tail entity.
    for &g in BODY_ONLY_GROUPS {
        ctx.set_draw_group_visible(g, false);
    }
    if pair.is_shah() {
        crate::shah::overheat::hide_overlays(ctx);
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

    // Dynamic hitzone switching (verified ARM32 instructions in MH4U `0x8A1FEC` / `0x8A2088`):
    // Enraged: (2, 3), (3, 4), (4, 5).
    // Calm: p7>=1 -> (2, 0); severed -> (3, 4) else if p7>=1 -> (3, 1); p5>=1 -> (4, 2).
    ctx.reset_hit_zones();
    // 8A1FEC only selects the three rage rows for em083.
    if enraged && !pair.is_shah() {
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
