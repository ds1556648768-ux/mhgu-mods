//! Build-time extraction of queued actions from the 4U ARM executable.
mod dispatch;
mod predicates;
#[cfg(test)]
mod tests;
mod trace;

use crate::{
    ActionMarker, Destination, EmcFile, Extensions,
    commands::{Action, Edge, EntryGate, Route, Timer, TimerKind},
    source,
};
use anyhow::{Context, Result, bail, ensure};
use dispatch::Class;
use mh4u_resource::{
    arc::Asset,
    arm::Image,
    effect::lmt_clip_end,
    emc::{MHGU_TABLE_COUNT, instructions},
};
pub use predicates::NativeQuery;
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    fs,
    path::Path,
};
use trace::{Effect, Paths, Probe, Step, Trace};

fn direct(emc: &EmcFile) -> Result<BTreeSet<Action>> {
    let mut ids = BTreeSet::new();
    for script in emc.tables.iter().take(MHGU_TABLE_COUNT).flatten() {
        for op in instructions(script)? {
            if let [0, g, s] = *op
                && (g, s) != (0, 255)
            {
                ids.insert((g, s));
            }
        }
    }
    Ok(ids)
}

fn targets(dest: &Route) -> Vec<Action> {
    match dest {
        Destination::Action(id) => vec![*id],
        Destination::TargetSide { negative, positive } => vec![*negative, *positive],
        Destination::Query {
            cases, otherwise, ..
        } => cases.iter().map(|&(_, id)| id).chain(*otherwise).collect(),
    }
}

fn route(trace: &Trace<'_>, dest: Action) -> Result<Route> {
    let remap = |side| {
        let p = trace.run(Step::default(), Probe::Remap(side), dest)?;
        ensure!(
            p.effects.len() == 1,
            "ambiguous remap {dest:?}: {:?}",
            p.effects
        );
        match p.effects.first() {
            Some(&Effect::Queue(id)) if id != (0, 255) => Ok(id),
            _ => bail!("invalid remap {dest:?}"),
        }
    };
    let negative = remap(false)?;
    let positive = remap(true)?;
    Ok(if negative == positive {
        Destination::Action(negative)
    } else {
        Destination::TargetSide { negative, positive }
    })
}

fn only(paths: &Paths) -> Result<Effect> {
    ensure!(
        paths.effects.len() == 1,
        "conditional outcomes {:?}",
        paths.effects
    );
    Ok(*paths.effects.first().unwrap())
}

// The local player handles ground contact. A flight phase can repeat before
// landing, and normal and tired landings can start different motions. Keep
// both only when they lead to the same command.
fn landing(paths: &Paths, step: Step) -> Option<Vec<Step>> {
    if !paths.landing {
        return None;
    }
    let mut variants = Vec::new();
    for &effect in &paths.effects {
        let Effect::Tick(s) = effect else { return None };
        if s == step {
            continue;
        }
        if s.phase != step.phase.checked_add(1)? || s.clip == step.clip || s.timer.is_some() {
            return None;
        }
        variants.push(s);
    }
    (!variants.is_empty()).then_some(variants)
}

fn infer(trace: &Trace<'_>, motions: &BTreeMap<u8, &Asset>) -> Result<Option<Edge>> {
    let entry = trace.run(Step::default(), Probe::Idle, (0, 0))?;
    let first = match only(&entry)? {
        Effect::Tick(first) => first,
        Effect::Queue(dest) => {
            return Ok(Some(Edge {
                entry: EntryGate::Immediate,
                ..Edge::new(route(trace, dest)?)
            }));
        }
        Effect::Resume => return Ok(None),
    };
    let mut pending = vec![(first, false)];
    let mut seen = BTreeSet::new();
    let mut result: Option<Option<Edge>> = None;
    while let Some((step, after_end)) = pending.pop() {
        ensure!(
            seen.insert(step) && seen.len() <= 12,
            "cyclic or complex action phases"
        );
        let clip = step.clip.context("missing motion")?;
        let timer = step.timer.map(|frames| Timer {
            clip,
            frames,
            kind: if after_end {
                TimerKind::AfterEnd
            } else {
                TimerKind::FromStart
            },
        });
        let bank = motions
            .get(&((clip >> 8) as u8))
            .context("missing motion bank")?;
        let end = lmt_clip_end(&bank.data, clip as u8)?;
        let run = |probe| trace.run(step, probe, (0, 0));
        let idle = run(Probe::Idle)?;
        let mut probes = vec![Probe::Idle];
        probes.extend(
            idle.frames
                .iter()
                .filter(|&&f| u32::from(f) <= end)
                .copied()
                .map(Probe::Frame),
        );
        probes.extend(idle.elapsed.iter().copied().map(Probe::Past));
        probes.push(if timer.is_some() {
            Probe::Expired
        } else {
            Probe::End
        });
        let mut idle = Some(idle);
        for probe in probes {
            let paths = if let Some(first) = idle.take() {
                first
            } else {
                run(probe)?
            };
            if let Some(variants) = landing(&paths, step) {
                ensure!(timer.is_none(), "landing with active timer");
                pending.extend(variants.into_iter().rev().map(|s| (s, false)));
                break;
            }
            let edge = match only(&paths)? {
                Effect::Tick(s) if s == step => {
                    ensure!(
                        !matches!(probe, Probe::End | Probe::Expired),
                        "no resolved exit at phase {}",
                        step.phase
                    );
                    continue;
                }
                Effect::Tick(next) => {
                    ensure!(
                        matches!(probe, Probe::Frame(_) | Probe::End) && timer.is_none(),
                        "non-motion phase change"
                    );
                    if let Some(delay) = next.timer {
                        ensure!(
                            probe == Probe::End && next.clip == Some(clip) && delay > 0,
                            "timer without end"
                        );
                    }
                    pending.push((next, next.timer.is_some()));
                    break;
                }
                Effect::Resume => None,
                Effect::Queue(dest) => {
                    let timer = if let Probe::Past(frames) = probe {
                        ensure!(
                            timer.is_none() && paths.frames.is_empty(),
                            "combined scene and motion trigger"
                        );
                        Some(Timer {
                            clip,
                            frames,
                            kind: TimerKind::Past,
                        })
                    } else {
                        timer
                    };
                    ensure!(
                        probe != Probe::Idle,
                        "unconditional in-motion queue {dest:?}"
                    );
                    let markers = if let Probe::Frame(frame) = probe {
                        ensure!(timer.is_none(), "combined timer and motion gate");
                        vec![ActionMarker {
                            clip,
                            frame,
                            when: None,
                        }]
                    } else {
                        Vec::new()
                    };
                    let mut guest_wait = vec![];
                    if paths.reads_owner && probe == Probe::End {
                        let mut guest = trace.clone();
                        guest.inputs.guest = true;
                        let other = only(&guest.run(step, probe, (0, 0))?)?;
                        ensure!(
                            other == Effect::Queue(dest) || matches!(other, Effect::Tick(_)),
                            "guest takes an independent exit"
                        );
                        if let Effect::Tick(wait) = other
                            && wait != step
                        {
                            ensure!(wait.clip != step.clip, "unresolved guest phase");
                            let repeat = wait.clip.context("guest wait without motion")?;
                            ensure!(
                                only(&guest.run(wait, probe, (0, 0))?)? == other
                                    && only(&trace.run(wait, probe, (0, 0))?)?
                                        == Effect::Queue(dest),
                                "guest loop changes destination"
                            );
                            let bank = motions
                                .get(&((repeat >> 8) as u8))
                                .context("missing guest motion bank")?;
                            lmt_clip_end(&bank.data, repeat as u8)?;
                            guest_wait.push((clip, repeat));
                        }
                    }
                    Some(Edge {
                        markers,
                        timer,
                        guest_wait,
                        ..Edge::new(route(trace, dest)?)
                    })
                }
            };
            match (&mut result, edge) {
                (None, edge) => result = Some(edge),
                (Some(None), None) => {}
                (Some(Some(prev)), Some(other))
                    if prev.next == other.next && prev.timer == other.timer =>
                {
                    prev.markers.extend(other.markers);
                    prev.guest_wait.extend(other.guest_wait);
                }
                _ => bail!("landing variants disagree"),
            }
            break;
        }
    }
    result.context("missing action exit")
}

fn describe(edge: &Edge) -> String {
    let mut text = match &edge.next {
        Destination::Action((g, s)) => format!("{g}:{s}"),
        Destination::TargetSide {
            negative: (g, s),
            positive: (h, t),
        } => format!("side(-={g}:{s},+={h}:{t})"),
        Destination::Query {
            selector,
            cases,
            otherwise,
        } => {
            let binding = if *selector == u8::MAX {
                String::new()
            } else {
                format!(" -> query({selector})")
            };
            format!(
                "{:?}{binding} {cases:?} else {otherwise:?}",
                edge.predicate.unwrap()
            )
        }
    };
    if let Some(t) = edge.timer {
        let base = match t.kind {
            TimerKind::FromStart => "start",
            TimerKind::AfterEnd => "end",
            TimerKind::Past => "elapsed>",
        };
        text.push_str(&format!(
            " clip={} {base} {} scene frames",
            t.clip, t.frames
        ));
    } else if edge.markers.is_empty() && edge.entry == EntryGate::Play {
        text.push_str(" end");
    } else {
        for m in &edge.markers {
            text.push_str(&format!(" {}@{}", m.clip, m.frame));
            if let Some((_, value)) = m.when {
                text.push_str(&format!("(if={value})"));
            }
        }
    }
    if let Some(bound) = edge.roll_cutoff {
        text.push_str(&format!(" roll>={bound}"));
    }
    match edge.entry {
        EntryGate::Immediate => text.push_str(" entry"),
        EntryGate::If(_, value) => text.push_str(&format!(" entry(if={value})")),
        EntryGate::Play => {}
    }
    for (clip, repeat) in &edge.guest_wait {
        text.push_str(&format!(" guest={clip}->{repeat}"));
    }
    text
}

pub(super) struct Extraction {
    pub edges: BTreeMap<Action, Edge>,
    pub report: String,
}

pub(super) fn extract(
    elf: Option<&Path>,
    species: u8,
    motions: &BTreeMap<u8, &Asset>,
    emc: &EmcFile,
    ext: Option<&Extensions>,
) -> Result<Extraction> {
    let elf = elf
        .map(Path::to_path_buf)
        .or_else(|| std::env::var_os("MH4U_ELF").map(Into::into))
        .unwrap_or_else(|| "research/mh4u/main.elf".into());
    let bytes = fs::read(&elf).with_context(|| format!("read MH4U ARM ELF {}", elf.display()))?;
    let image = Image::parse(&bytes)?;
    let class = Class::resolve(&image, species)?;
    let mut todo = direct(emc)?;
    let mut visited = BTreeSet::new();
    let mut reviewed = BTreeSet::new();
    let mut explicit = BTreeMap::new();
    if let Some(config) = ext {
        reviewed.extend(config.native_handlers.iter().copied());
        for link in config.action_links {
            explicit.insert(link.from, link.next.owned());
        }
        for c in config.action_chains {
            for pair in c.windows(2) {
                explicit.insert(pair[0], Destination::Action(pair[1]));
            }
        }
    }
    let mut missing = reviewed.clone();
    let mut edges = BTreeMap::new();
    let mut report = format!(
        "# em{species:03}\tconstructor={:#x}\tvtable={:#x}\tdispatch={:#x}\tremap={:#x}\naction\tcase\thandler\targuments\tstatus\tdetail\n",
        class.constructor, class.vtable, class.dispatch, class.remap
    );
    while let Some(id) = todo.pop_first() {
        if !visited.insert(id) {
            continue;
        }
        let (g, s) = id;
        write!(report, "{g}:{s}\t")?;
        let manual = explicit.get(&id);
        if let Some(next) = manual {
            todo.extend(targets(next));
        }
        let entry = match class.entry(&image, id) {
            Ok(e) => e,
            Err(err) => {
                writeln!(report, "-\t-\t-\tunknown\t{err}")?;
                continue;
            }
        };
        let args = entry
            .args
            .map(|v| v.map_or_else(|| "-".into(), |v| v.to_string()))
            .join(",");
        write!(
            report,
            "{:#x}\t{:#x}\t{args}\t",
            entry.slot_pc, entry.handler
        )?;
        let selected = reviewed.contains(&entry.handler);
        if ext.is_some() && !selected && manual.is_none() {
            writeln!(report, "unselected\t-")?;
            continue;
        }
        let trace = Trace {
            image: &image,
            class: &class,
            species,
            action: id,
            entry,
            inputs: Default::default(),
            reads: Default::default(),
        };
        let result = predicates::extract(&trace, motions, ext.filter(|_| selected));
        if let Some(next) = manual {
            let original = match result {
                Ok(Some(edge)) => describe(&edge),
                Ok(None) => "resume".into(),
                Err(err) => err.to_string(),
            };
            writeln!(report, "explicit\t{next:?} / source: {original}")?;
            continue;
        }
        match result {
            Ok(Some(edge)) => {
                todo.extend(targets(&edge.next));
                missing.remove(&entry.handler);
                writeln!(
                    report,
                    "{}\t{}",
                    if selected { "compiled" } else { "candidate" },
                    describe(&edge)
                )?;
                edges.insert(id, edge);
            }
            Ok(None) => writeln!(report, "resume\t-")?,
            Err(err) if selected => {
                return Err(err)
                    .with_context(|| format!("cannot extract {g}:{s} from {:#x}", entry.handler));
            }
            Err(err) => writeln!(report, "unresolved\t{err}")?,
        }
    }
    ensure!(
        missing.is_empty(),
        "no reachable native edges for {missing:#x?}"
    );
    Ok(Extraction { edges, report })
}

/// Inspect one source archive without building a GU monster or invoking the SDK.
pub fn inspect(elf: Option<&Path>, dat: &Path, species: u8) -> Result<String> {
    let arc = mh4u_resource::arc::read_arc(&dat.join(format!("data/em{species:03}.arc")))?;
    let (commands, motions) = source::actions(&arc, species)?;
    let mut emc = EmcFile::parse(&commands.data)?;
    emc.fold_species_checks(species)?;
    Ok(extract(elf, species, &motions, &emc, None)?.report)
}
