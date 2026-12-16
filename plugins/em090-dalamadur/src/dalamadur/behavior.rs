use crate::common::{encounter::STANCE_TRANSITIONS, meteors};
use mhgu_sdk::monster::{ActionId, context::MonsterContext};

pub(crate) fn schedule_meteors(ctx: &MonsterContext<'_>, action: ActionId) {
    if action.group == 2 && (action.slot as usize) < STANCE_TRANSITIONS.len() {
        let tr = STANCE_TRANSITIONS[action.slot as usize];
        meteors::start_mode(ctx, tr.meteor_mode, tr.meteor_duration);
    } else if action.group == 7 && matches!(action.slot, 0..=4 | 20..=26 | 40..=46) {
        let (hp_bucket, stage, enraged) = super::PAIR
            .encounter
            .with(|e| (e.hp_bucket(), e.stage_progress(), e.synced.enraged));
        if hp_bucket >= 2 {
            let mode = if stage >= 1 && enraged {
                3
            } else if hp_bucket >= 4 {
                2
            } else {
                1
            };
            meteors::start_mode(ctx, mode, 900.0);
        }
    }
}

// Dalamadur opens a single timed row on clip entry. Recovery and dive
// follow-ups use their own rows even when the GU action hasn't changed.
pub(crate) fn open_motion_attack(ctx: &mut MonsterContext<'_>, clip: u16) {
    let row = match clip {
        513 => 2,
        516 => 4,
        522 | 542 | 559 => 8,
        533 => 3,
        534 | 536 | 573 => 6,
        553 => 7,
        555 | 557 => 60,
        613 => 1,
        614 => 2,
        616 => 3,
        617 => 8,
        633 | 634 | 653 => 4,
        _ => return,
    };
    ctx.open_attack(row);
}

// MH4U 772B44 / 772C60. Only the normal species uses the rage table.
pub(crate) fn sync_parts(
    ctx: &mut MonsterContext<'_>,
    [p0, p1, p2, p3, _]: [u8; 5],
    enraged: bool,
) {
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

pub(crate) fn target_zone([x, y, z]: [f32; 3]) -> u8 {
    // Speartip Crag (`m08a01` -> `m60a01`) vertical & radial landmarks:
    // - Central pillar summit & upper ledges: y >= 900
    // - Mid ledges & climbable slopes (east/west platforms): 250 <= y < 900
    // - Main flat arena floor (south/center): -200 <= y < 250
    // - Lower ledge / acid pool / drop-off: y < -200
    if y >= 900.0 {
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
    }
}
