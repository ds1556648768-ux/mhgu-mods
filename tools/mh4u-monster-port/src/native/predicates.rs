//! Lift the native predicates seen by a handler to a GU 6F query. An
//! unbound predicate can be inspected, but can't be compiled into a plugin.
use super::{Action, Edge, EntryGate, Extensions, Route, Trace, infer};
use anyhow::{Context, Result, bail, ensure};
use mh4u_resource::arc::Asset;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeQuery {
    /// A signed halfword in the species' work area crosses an immediate.
    WorkAtLeast { offset: u16, minimum: u32 },
    /// Lower ranks, G, or the G alternate selected by the action word.
    RankRoll,
    /// The native target search found a valid actor of this interaction kind.
    Target(u8),
}

pub(super) fn extract(
    trace: &Trace<'_>,
    motions: &BTreeMap<u8, &Asset>,
    ext: Option<&Extensions>,
) -> Result<Option<Edge>> {
    let first = infer(trace, motions);
    if first.is_ok() {
        return first;
    }
    let query = if trace.reads.seed.get().is_some() {
        NativeQuery::RankRoll
    } else if let Some((offset, minimum)) = trace.reads.work.get() {
        NativeQuery::WorkAtLeast { offset, minimum }
    } else if let Some(kind) = trace.reads.target.get() {
        NativeQuery::Target(kind)
    } else {
        return first;
    };
    let selector = match ext {
        Some(config) => config
            .native_queries
            .iter()
            .find(|(q, _)| *q == query)
            .map(|&(_, id)| id)
            .with_context(|| format!("unbound native query {query:?}"))?,
        None => u8::MAX,
    };
    let mut branch = trace.clone();
    let mut variants = Vec::new();
    match query {
        NativeQuery::WorkAtLeast { offset, minimum } => {
            for value in [
                minimum.checked_sub(1).context("zero work comparison")?,
                minimum,
            ] {
                branch.inputs.work = Some((offset, value));
                variants.push(infer(&branch, motions)?);
            }
        }
        NativeQuery::RankRoll => {
            let boundary = u32::from(trace.reads.seed.get().context("unresolved percentage")?);
            for (rank, seed) in [(4, boundary), (5, boundary - 1), (5, boundary)] {
                branch.inputs.rank = Some(rank);
                branch.inputs.seed = Some(seed);
                variants.push(
                    infer(&branch, motions).with_context(|| format!("rank {rank} seed {seed}"))?,
                );
            }
        }
        NativeQuery::Target(_) => {
            for index in [255, 0] {
                branch.inputs.target = Some(index);
                variants.push(infer(&branch, motions)?);
            }
            branch.inputs.target = Some(128);
            ensure!(
                variants[1] == infer(&branch, motions)?,
                "hunter and companion routes differ"
            );
        }
    }
    let mut result = combine(query, selector, &variants)?;
    if query == NativeQuery::RankRoll
        && let Some(edge) = &mut result
    {
        edge.roll_cutoff = trace.reads.seed.get();
    }
    Ok(result)
}

fn combine(query: NativeQuery, selector: u8, variants: &[Option<Edge>]) -> Result<Option<Edge>> {
    if variants.windows(2).all(|p| p[0] == p[1]) {
        return Ok(variants[0].clone());
    }
    let mut routes = Vec::new();
    let mut markers = Vec::new();
    let mut guest_wait = Vec::new();
    let mut entry = EntryGate::Play;
    let timer = variants.iter().flatten().next().and_then(|e| e.timer);
    for (value, variant) in variants.iter().enumerate() {
        let Some(edge) = variant else {
            routes.push(None);
            continue;
        };
        let Route::Action(id) = edge.next else {
            bail!("nested native predicates")
        };
        ensure!(timer == edge.timer, "inconsistent query timer");
        routes.push(Some(id));
        if edge.entry == EntryGate::Immediate {
            ensure!(entry == EntryGate::Play, "ambiguous entry conditions");
            entry = EntryGate::If(selector, value as u8);
        }
        for &mark in &edge.markers {
            let mut mark = mark;
            if matches!(query, NativeQuery::WorkAtLeast { .. }) && value == 1 {
                mark.when = Some((selector, 1));
            }
            if !markers.contains(&mark) {
                markers.push(mark);
            }
        }
        for &pair in &edge.guest_wait {
            if !guest_wait.contains(&pair) {
                guest_wait.push(pair);
            }
        }
    }
    markers.sort_by_key(|m| (m.clip, m.frame));
    // Prefer the most common target as the fallthrough. A missing action
    // can only be expressed as fallthrough, never as a fabricated opcode.
    let otherwise = if routes.contains(&None) {
        None
    } else if routes.len() == 3 && routes[1] == routes[2] {
        routes[1]
    } else {
        routes[0]
    };
    let cases: Vec<(u8, Action)> = routes
        .iter()
        .enumerate()
        .rev()
        .filter_map(|(v, &dest)| {
            if dest == otherwise {
                None
            } else {
                dest.map(|id| (v as u8, id))
            }
        })
        .collect();
    let next = if cases.is_empty() {
        Route::Action(otherwise.context("empty native query")?)
    } else {
        Route::Query {
            selector,
            cases,
            otherwise,
        }
    };
    Ok(Some(Edge {
        markers,
        timer,
        guest_wait,
        predicate: Some(query),
        entry,
        ..Edge::new(next)
    }))
}
