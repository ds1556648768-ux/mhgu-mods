//! Voljang (MHF-Z species 158) native visibility tables, enraged glow opacity, and break credits.
use anyhow::{Result, ensure};
use mhfz_monster_port::appearance::{BreakReward, PartBreak, Plan, Source, Visibility};
use std::{collections::BTreeMap, fmt::Write};

// 81091E40 applies 82B2CAA0[0..=7] in order:
//   0: base (always)
//   7: eyes closed (blink timer < 0, dead, sleep 0:2/0:4, or invisible)
//   1: enraged glow (G: enraged && not pre-102 of 0:19 clip 150)
//   2: head stagger count >= 1
//   3: head stagger count >= 2
//   4: left or right foreleg stagger count >= 1 (also hides glow slot 3/1)
//   5: tail stagger count >= 1
//   6: tail stagger count >= 2 (also hides glow slot 3/2)
const ENRAGED: u16 = 1 << 0;
// The completed stages also serve as the persistent body mask (actor+2908).
const HEAD_2: u16 = 0x02;
const ARM_BROKEN: u16 = 0x04;
const TAIL_2: u16 = 0x08;
const HEAD_1: u16 = 1 << 4;
const TAIL_1: u16 = 1 << 5;
const EYES_CLOSED: u16 = 1 << 6;

// 81091E40 (81091FCA..8109204C): m = tick30 % 90,
//   opacity = 0.6 + 0.2 * (sin(m * 6.28 / 90.0) + 1.0) in [0.6, 1.0].
// 90 Vita 30 Hz ticks = 180 GU 60 Hz frames. Sampled every 10 GU frames.
const GLOW_OPACITY: &[(u32, f32)] = &[
    (0, 0.8000),
    (10, 0.8684),
    (20, 0.9285),
    (30, 0.9732),
    (40, 0.9970),
    (45, 1.0000),
    (50, 0.9970),
    (60, 0.9732),
    (70, 0.9286),
    (80, 0.8685),
    (90, 0.8002),
    (100, 0.7318),
    (110, 0.6716),
    (120, 0.6269),
    (130, 0.6031),
    (135, 0.6000),
    (140, 0.6030),
    (150, 0.6267),
    (160, 0.6713),
    (170, 0.7314),
    (180, 0.7997),
];

pub(super) fn build(source: &Source<'_>) -> Result<Plan> {
    let table = |i| source.table(0x82b2caa0, i);
    let base = table(0)?;

    // Track per-slot base state plus every show/hide bitmask override from tables 1..=7.
    let mut show_bits: BTreeMap<(usize, usize), u16> = BTreeMap::new();
    let mut hide_bits: BTreeMap<(usize, usize), u16> = BTreeMap::new();
    for (index, mask) in [
        (7, EYES_CLOSED),
        (1, ENRAGED),
        (2, HEAD_1),
        (3, HEAD_2),
        (4, ARM_BROKEN),
        (5, TAIL_1),
        (6, TAIL_2),
    ] {
        for (slot, visible) in table(index)? {
            let entry = if visible {
                show_bits.entry(slot).or_default()
            } else {
                hide_bits.entry(slot).or_default()
            };
            ensure!(
                *entry == 0,
                "multiple {:?} tables touch Voljang slot {slot:?}",
                visible
            );
            *entry |= mask;
        }
    }

    let mut plan = Plan::default();
    let mut slots: Vec<_> = base.keys().copied().collect();
    for &slot in show_bits.keys().chain(hide_bits.keys()) {
        if !slots.contains(&slot) {
            slots.push(slot);
        }
    }
    for slot in slots {
        let initial = base.get(&slot).copied().unwrap_or(true);
        let required = show_bits.get(&slot).copied().unwrap_or(0);
        let forbidden = hide_bits.get(&slot).copied().unwrap_or(0);
        let rule = match (initial, required, forbidden) {
            (true, 0, 0) => continue,
            (false, 0, 0) => Visibility::Hidden,
            (true, 0, f) => Visibility::When {
                required: 0,
                forbidden: f,
            },
            (false, r, f) if r != 0 => Visibility::When {
                required: r,
                forbidden: f,
            },
            state => anyhow::bail!("unexpected Voljang visibility transition {slot:?} -> {state:?}"),
        };
        plan.visibility.insert(slot, rule);
    }

    // Object 3 (AddAlpha glow overlay): slots 0 (body), 1 (arms), 2 (tail).
    for slot in 0..3 {
        plan.opacity.insert((3, slot), GLOW_OPACITY);
    }

    // 82583E58: 4 persistent break credit rows (head x2 -> 0x02,
    // right arm x1 -> 0x04, left arm x1 -> 0x04, tail x2 -> 0x08).
    let credits = source.break_rows(0x82583e58, 4)?;
    ensure!(
        credits == [(0, 2, 1), (2, 1, 2), (1, 1, 2), (6, 2, 3)],
        "unexpected Voljang break credit table {credits:?}"
    );
    // Voljang materials come from the quest and carves. Slot zero has no rBui roll.
    plan.breaks = credits
        .into_iter()
        .map(|(part, count, _)| PartBreak {
            part,
            count,
            reward: BreakReward::None,
        })
        .collect();
    for (name, mask) in [
        ("APPEAR_ENRAGED", ENRAGED),
        ("APPEAR_HEAD_1", HEAD_1),
        ("APPEAR_HEAD_2", HEAD_2),
        ("APPEAR_ARM_BROKEN", ARM_BROKEN),
        ("APPEAR_TAIL_1", TAIL_1),
        ("APPEAR_TAIL_2", TAIL_2),
        ("APPEAR_EYES_CLOSED", EYES_CLOSED),
    ] {
        writeln!(plan.bindings, "pub const {name}: u16 = {mask};")?;
    }
    Ok(plan)
}
