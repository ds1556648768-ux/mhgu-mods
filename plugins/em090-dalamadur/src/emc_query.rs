//! MH4U EMC `0x6F` species query handlers (`0x774888` for `em090_00`, `0x8A2864` for `em091_00`).
use crate::shared::ENCOUNTER;
use mhgu_sdk::monster::context::MonsterContext;

/// Classify a hunter target's position on Speartip Crag (`m60a01`) into MH4U's
/// navigation zone ID (`1..=10`), then map via `774888` / `8A2864` tables.
fn classify_target_zone(ctx: &MonsterContext<'_>, is_body: bool) -> i32 {
    let Some([x, y, z]) = ctx.primary_target_position() else {
        return 0;
    };
    // Speartip Crag (`m08a01` -> `m60a01`) vertical & radial landmarks:
    // - Central pillar summit & upper ledges: y >= 900
    // - Mid ledges & climbable slopes (east/west platforms): 250 <= y < 900
    // - Main flat arena floor (south/center): -200 <= y < 250
    // - Lower ledge / acid pool / drop-off: y < -200
    let nav_zone: u8 = if y >= 900.0 {
        if x < 0.0 { 9 } else { 7 }
    } else if y >= 250.0 {
        if z > 400.0 {
            8
        } else if x < -500.0 {
            4
        } else {
            5
        }
    } else if y >= -200.0 {
        if z < -700.0 {
            1
        } else if x > 900.0 {
            6
        } else {
            2
        }
    } else {
        10
    };

    if is_body {
        match nav_zone {
            1 | 5 | 6 => 1,
            2 | 3 | 10 => 0,
            4 | 8 => 2,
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

/// EMC `0x6F` handler for Dalamadur front body (`em090_00`, MH4U `0x774888`).
pub extern "C" fn body_query(ctx: &MonsterContext<'_>, selector: u8) -> i32 {
    match selector {
        0 => ENCOUNTER.with(|e| i32::from(e.synced.stance)),
        1 => ENCOUNTER.with(|e| e.stage_progress()),
        2 => ENCOUNTER.with(|e| e.hp_bucket()),
        3 => classify_target_zone(ctx, true),
        4 => ENCOUNTER.with(|e| i32::from(e.stance_timer_exceeded())),
        _ => 0,
    }
}

/// EMC `0x6F` handler for Dalamadur rear/tail (`em091_00`, MH4U `0x8A2864`).
pub extern "C" fn tail_query(ctx: &MonsterContext<'_>, selector: u8) -> i32 {
    match selector {
        0 => ENCOUNTER.with(|e| i32::from(e.synced.stance)),
        1 => ENCOUNTER.with(|e| i32::from(e.synced.body_sync_ready)),
        2 => ENCOUNTER.with(|e| e.stage_progress()),
        3 => ENCOUNTER.with(|e| e.hp_bucket()),
        4 => classify_target_zone(ctx, false),
        5 => ENCOUNTER.with(|e| i32::from(e.tail_sync_permitted())),
        _ => 0,
    }
}
