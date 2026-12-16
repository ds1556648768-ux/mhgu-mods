//! 81D4F52C selects the normal species 95 directory. 81D4F13A chooses
//! one table from each pair and rebinds textures for quest variant 9.
use anyhow::{Result, ensure};
use mhfz_monster_port::appearance::{BreakReward, PartBreak, Plan, Source, Visibility};
use std::fmt::Write;

pub(super) fn build(source: &Source<'_>) -> Result<Plan> {
    let mut plan = Plan {
        textures: Some(textures),
        ..Default::default()
    };
    // 81D4E01C uses shorts[1] for standard quests. Wing membranes and tips
    // share a part, with a separate reward for the second stage on either side.
    let parts = [0, 1, 2, 3, 2, 3, 5, 6];
    let slots = [1, 2, 3, 3, 4, 4, 5, 5];
    let mut stages = [(0, 0); 8];
    for (i, (part, slot)) in parts.into_iter().zip(slots).enumerate() {
        let count = u8::try_from(source.tables.action_row(150 + i)?.shorts[1])?;
        plan.breaks.push(PartBreak {
            part,
            count,
            reward: BreakReward::Any(slot),
        });
        stages[i] = (part, count);
    }
    writeln!(
        plan.bindings,
        "pub const BODY_BREAKS: [(u8,u8);8] = {stages:?};"
    )?;
    // actor+2908: eight break flags, followed by the sever flag.
    for (pair, bit) in (1..=8).chain([0]).enumerate() {
        for set in [false, true] {
            let index = 2 * pair as u8 + u8::from(set);
            for (slot, visible) in source.table(0x82c74db0, index)? {
                ensure!(!visible, "expected a hide row in Doragyurosu table {index}");
                let rule = Visibility::switch(1 << bit, !set);
                ensure!(
                    plan.visibility.insert(slot, rule).is_none(),
                    "overlapping Doragyurosu hide tables"
                );
            }
        }
    }
    Ok(plan)
}

fn textures(object: usize, image: usize) -> Result<Vec<(u8, usize)>> {
    // Object 11 is suppressed until the rise. The image and its inverse
    // source-color blend are both taken from the FMOD.
    if object == 11 {
        return Ok(vec![(4, image)]);
    }
    ensure!(image < 7, "unexpected Doragyurosu base image {image}");
    let rage = if image < 5 { image + 7 } else { image };
    let awake = if image < 6 { image + 12 } else { image };
    Ok(vec![(1, image), (2, rage), (4, awake)])
}
