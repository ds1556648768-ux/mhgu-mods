//! MH4U EMC `0x6F` species query handlers (`0x774888` for `em096_00`, `0x8A2864` for `em097_00`).
use mhgu_sdk::monster::context::MonsterContext;

/// Classify a hunter target's position on Speartip Crag (`m60a01`) into MH4U's
/// navigation zone ID (`1..=10`), then map via `774888` / `8A2864` tables.
fn classify_target_zone(ctx: &MonsterContext<'_>, is_body: bool) -> i32 {
    let Some(position) = ctx.primary_target_position() else {
        return 0;
    };
    let shah = crate::pair(ctx).is_shah();
    let nav_zone = if shah {
        ctx.primary_target_zone().unwrap_or(255)
    } else {
        crate::dalamadur::target_zone(position)
    };
    if is_body {
        match nav_zone {
            1 | 5 | 6 => 1,
            2 | 3 | 10 => 0,
            4 | 8 => 2,
            7 if shah => {
                if ctx
                    .primary_hunter_actor()
                    .is_some_and(|hunter| hunter.airborne())
                {
                    3
                } else {
                    0
                }
            }
            7 | 9 => 3,
            _ => 4,
        }
    } else {
        match nav_zone {
            1 | 5 | 6 | 8 => 1,
            2 | 3 | 7 | 10 => 0,
            4 => 2,
            9 => 3,
            _ => 4,
        }
    }
}

/// EMC `0x6F` handler for Dalamadur front body (`em096_00`, MH4U `0x774888`).
pub extern "C" fn body_query(ctx: &MonsterContext<'_>, selector: u8) -> i32 {
    let pair = crate::pair(ctx);
    match selector {
        0 => pair.encounter.with(|e| i32::from(e.synced.stance)),
        1 => pair.encounter.with(|e| e.stage_progress()),
        2 => pair.encounter.with(|e| e.hp_bucket()),
        3 => classify_target_zone(ctx, true),
        4 => pair
            .encounter
            .with(|e| i32::from(e.stance_timer_exceeded())),
        _ => 0,
    }
}

/// EMC `0x6F` handler for Dalamadur rear/tail (`em097_00`, MH4U `0x8A2864`).
pub extern "C" fn tail_query(ctx: &MonsterContext<'_>, selector: u8) -> i32 {
    let pair = crate::pair(ctx);
    match selector {
        0 => pair.encounter.with(|e| i32::from(e.synced.stance)),
        1 => pair.encounter.with(|e| i32::from(e.synced.body_sync_ready)),
        2 => pair.encounter.with(|e| e.stage_progress()),
        3 => pair.encounter.with(|e| e.hp_bucket()),
        4 => classify_target_zone(ctx, false),
        5 => pair.encounter.with(|e| i32::from(e.tail_sync_permitted())),
        _ => 0,
    }
}
