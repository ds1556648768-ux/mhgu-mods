//! 81B48084 supplies the default-area descriptor. 81B3F05C substitutes
//! EMD root[9][272] for the charged selector of quest variant 11.
use anyhow::{Result, ensure};
use mhfz_monster_port::behavior::{
    ACTION_GROUP, Actor, Binding, Completion,
    Control::{BindTarget, Callback, Case, Return},
    Program, Script, Source, Step, TraceRequest, action_slot, emc_selector,
};
use std::collections::BTreeSet;

const DESCRIPTOR: u32 = 0x82c57510;
const VARIANT: u8 = 11;
const CHARGE: u8 = 3;

pub(super) fn build(source: &Source<'_>) -> Result<Program> {
    let rage = source.rage()?;
    ensure!(rage.attack > 0., "invalid Howling rage rate");
    let rage_frames = 2. * f32::from(rage.ticks);
    let rage_attack = rage.attack;
    let mut selector = source.emd_script(272)?;
    let bands = selector.bands()?;
    selector.controls(&[Return(1)])?;
    let (weighted, slots) = emc_selector(&source.distances(bands.len() - 1)?, &bands)?;

    // Main state 3, callback 1, case 1: the plugin supplies the live turn
    // before the pre-selection action. Preserve its original GU slot order.
    let vita = source.vita;
    let main = vita.ptr(DESCRIPTOR)?;
    let mut entry = Script(vita.at(vita.ptr(main + 3 * 4)?)?);
    entry.controls(&[BindTarget, Callback { cases: 2, query: 1 }, Case(1)])?;
    let turn = entry.action()?;
    let preselect = entry.action()?;
    ensure!(
        turn == (1, 0) && preselect == (3, 15),
        "unexpected charged selector entry"
    );

    let idle = (0, 0);
    let mut actions = BTreeSet::from([idle, turn]);
    let mut leaves = Vec::new();
    for &slot in &slots {
        let steps = source.action_script(DESCRIPTOR, slot)?;
        for step in &steps {
            if let Step::Request(id) = step {
                actions.insert(*id);
            }
        }
        leaves.push(steps);
    }
    ensure!(
        !actions.contains(&(0, 18)),
        "opening reachable from the repeatable selector"
    );
    actions.remove(&preselect);
    let requests: Vec<_> = actions
        .into_iter()
        .chain([preselect])
        .map(|action| TraceRequest {
            action,
            both_sides: matches!(action, (3, 18 | 19 | 21 | 22 | 39)),
            retain_source: action == turn,
            // Only these exact one-clip prefixes have native runtime continuations:
            // idle target recovery, live turning and the 156 -> 164 spin.
            completion: match action {
                (0, 0) => Completion::TickLimit(1),
                (1, 0) => Completion::Repeating(8),
                (3, 6) => Completion::Repeating(156),
                _ => Completion::End,
            },
        })
        .collect();
    let actor = Actor {
        variant: VARIANT,
        vtable: 0x82b1f974,                      // 81B40C46
        initial: &[(3268, CHARGE), (3269, 100)], // 81B4166E
    };
    let mut traces = source.trace(actor, &requests)?;
    let macros = leaves
        .iter()
        .map(|steps| traces.emc_macro(steps))
        .collect::<Result<_>>()?;

    // Opening 0:18 runs once. State 1 reacquires a GU target or waits.
    // State 3 runs 3:15, selects a macro, then returns to state 1.
    let opening = action_slot(traces.motions.len())?;
    traces.motions.push(Binding {
        motion: (182, 0, 0, 0),
        source: Some((0, 18)),
        handoff: 0,
    });
    let mut wait = vec![1, 0, 0, 0, 0, 0x11, 0, 0, 0x20, 3, 0x11, 2];
    wait.extend(traces.sequence(idle)?);
    wait.extend([0x11, 255, 0x20, 1, 255]);
    let mut combat = traces.sequence(preselect)?.to_vec();
    ensure!(combat.len() == 3, "expected one charged selector motion");
    combat.extend(weighted);
    combat.extend([0x20, 1, 255]);
    Ok(Program {
        states: vec![
            vec![0, ACTION_GROUP, opening, 0x20, 1, 255],
            wait,
            vec![255],
            combat,
        ],
        macros,
        motions: traces.motions,
        bindings: format!(
            "pub const RAGE_FRAMES:f32={rage_frames:?};\npub const RAGE_ATTACK:f32={rage_attack:?};\npub const SOURCE_MACROS: &[u8] = &{slots:?};\npub const SOURCE_VARIANT: u8 = {VARIANT};\npub const INITIAL_CHARGE: u8 = {CHARGE};\n"
        ),
    })
}
