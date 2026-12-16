//! Material choices for species 146, quest variant 11.
use anyhow::{Result, ensure};
use mhfz_monster_port::appearance::{BreakReward, PartBreak, Plan, Source, Visibility};
use std::fmt::Write;

// The low eight bits are part stagger counters. The tail and eyelids are
// independent of the counters and of the persistent break awards.
const CLOSED: u16 = 1 << 8;
const SEVERED: u16 = 1 << 9;

const BACK_GLOW: &[(u32, f32)] = &[
    (0, 0.8),
    (20, 0.3),
    (40, 0.9),
    (60, 0.3),
    (80, 1.0),
    (100, 0.3),
    (120, 0.8),
    (122, 0.8),
];

pub(super) fn build(source: &Source<'_>) -> Result<Plan> {
    // 81B41DAA: start with table 0, eyelids open (3), and the charged body (1).
    // The other horn and back depend on actor+2908 bits 1 and 3, which the
    // ordinary break callback does not set.
    let table = |i| source.table(0x82c57640, i);
    let mut base = table(0)?;
    base.extend(table(3)?);
    base.extend(table(1)?);
    let mut plan = Plan::default();
    plan.opacity.insert((15, 0), BACK_GLOW);
    for (index, mask) in [
        (4, CLOSED),
        (5, 1 << 0),
        (7, 1 << 4),
        (8, 1 << 3),
        (11, SEVERED),
    ] {
        for (slot, after) in table(index)? {
            let before = base.remove(&slot).unwrap_or(true);
            if before != after {
                ensure!(
                    plan.visibility
                        .insert(slot, Visibility::switch(mask, after))
                        .is_none(),
                    "overlapping Howling material switches"
                );
            } else if !before {
                plan.visibility.insert(slot, Visibility::Hidden);
            }
        }
    }
    for (slot, visible) in base {
        if !visible {
            plan.visibility.insert(slot, Visibility::Hidden);
        }
    }
    // 82BAAA5C[146] -> 81B35DD4 scans exactly four records.
    plan.breaks = source
        .break_rows(0x82628bac, 4)?
        .into_iter()
        .map(|(part, count, bit)| PartBreak {
            part,
            count,
            reward: BreakReward::Any(bit),
        })
        .collect();
    writeln!(plan.bindings, "pub const EYELIDS_CLOSED: u16 = {CLOSED};")?;
    writeln!(plan.bindings, "pub const TAIL_SEVERED: u16 = {SEVERED};")?;
    Ok(plan)
}
