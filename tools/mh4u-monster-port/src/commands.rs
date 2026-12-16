//! Optional transformations of a species' folded MH4U commands.
use anyhow::{Context, Result, bail, ensure};
use mh4u_resource::{
    arc::Asset,
    effect::lmt_clip_end,
    emc::{EmcFile, MHGU_TABLE_COUNT, instructions},
};
use std::collections::{BTreeMap, BTreeSet};

pub(super) type Action = (u8, u8);

/// A local LMT sample that hands the action back to GU. A conditional
/// marker permits a later exit on the same clip if its query fails.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActionMarker {
    pub clip: u16,
    pub frame: u16,
    /// (selector, expected value), evaluated only when crossing this sample.
    pub when: Option<(u8, u8)>,
}

/// An edge at every occurrence of an action, including steps produced by other edges.
#[derive(Clone, Copy, Debug)]
pub struct ActionLink {
    pub from: Action,
    /// An empty list leaves completion to the player's end or landing signal.
    pub markers: &'static [ActionMarker],
    pub next: Destination,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Destination<C = &'static [(u8, Action)]> {
    Action(Action),
    /// Native 2E on target slot 0. Bit 15 clear selects the positive side.
    TargetSide {
        negative: Action,
        positive: Action,
    },
    /// Native 6F. An unmatched query with no default rejoins the caller.
    Query {
        selector: u8,
        cases: C,
        otherwise: Option<Action>,
    },
}

pub(super) type Route = Destination<Vec<(u8, Action)>>;

impl Destination {
    pub(super) fn owned(self) -> Route {
        match self {
            Self::Action(id) => Route::Action(id),
            Self::TargetSide { negative, positive } => Route::TargetSide { negative, positive },
            Self::Query {
                selector,
                cases,
                otherwise,
            } => Route::Query {
                selector,
                cases: cases.to_vec(),
                otherwise,
            },
        }
    }
}

/// The compiled graph owns both case lists and markers extracted from the executable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Edge {
    pub markers: Vec<ActionMarker>,
    pub next: Route,
    pub timer: Option<Timer>,
    /// Finished clip and the local loop used while waiting for the next owner packet.
    pub guest_wait: Vec<(u16, u16)>,
    pub predicate: Option<crate::NativeQuery>,
    pub roll_cutoff: Option<u8>,
    pub entry: EntryGate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum EntryGate {
    Play,
    Immediate,
    If(u8, u8),
}

impl Edge {
    pub fn new(next: Route) -> Self {
        Self {
            next,
            markers: vec![],
            timer: None,
            guest_wait: vec![],
            predicate: None,
            roll_cutoff: None,
            entry: EntryGate::Play,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Timer {
    pub clip: u16,
    pub frames: u16,
    pub kind: TimerKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TimerKind {
    FromStart,
    AfterEnd,
    Past,
}

#[derive(Default)]
pub(super) struct FollowUps {
    pub links: BTreeMap<Action, Edge>,
    // A continuation is identified by its position in the *rewritten* slot,
    // never by a process address or the first opcode of an unrelated branch.
    pub sites: BTreeMap<Action, Vec<(usize, usize, usize)>>,
}

fn has_ops(script: &[&[u8]], ops: &[u8]) -> bool {
    ops.iter().all(|op| script.iter().any(|cmd| cmd[0] == *op))
}

/// Replace only the route dispatcher of a verified single-area encounter.
/// Both 61 and 54 must call the same route. Macro and state numbers vary by species.
pub fn single_area(emc: &mut EmcFile) -> Result<()> {
    let script = |table: usize, slot: usize| {
        let bytes = emc
            .tables
            .get(table)
            .and_then(|t| t.get(slot))
            .with_context(|| format!("missing area script {table}:{slot}"))?;
        instructions(bytes)
    };
    let main = script(0, 0)?;
    let [[0x61, 0], [0x14, route], [0x61, 2], ..] = main.as_slice() else {
        bail!("unrecognized MH4U area dispatcher");
    };
    let route = *route;
    let init = main
        .windows(5)
        .find_map(|window| match window {
            [[0x3f, 0], [0x20, state], [0x3f, 2], [0x54, 0], [0x14, m]] if *m == route => {
                Some(usize::from(*state))
            }
            _ => None,
        })
        .context("no matching area initialization state and route macro")?;
    let init_ops = script(0, init)?;
    let route_ops = script(1, usize::from(route))?;
    let calls = |ops: &[&[u8]]| ops.iter().filter(|&&cmd| cmd == [0x14, route]).count();
    ensure!(
        init != 0
            && calls(&main) == 2
            && calls(&init_ops) == 1
            && has_ops(&init_ops, &[0x2a, 0x07, 0x03, 0x49])
            && init_ops.ends_with(&[&[0x14, route], &[0xff]])
            && has_ops(&route_ops, &[0x2a, 0x07, 0x49, 0x06])
            && !has_ops(&route_ops, &[0x00]),
        "unrecognized area initialization {init} or route macro {route}"
    );
    let mut update = None;
    for cmd in &main {
        if let [0x20, state] = **cmd {
            let slot = usize::from(state);
            if has_ops(&script(0, slot)?, &[0x2a, 0x07, 0x4e, 0x36, 0x4d]) {
                ensure!(
                    update.is_none_or(|old| old == slot),
                    "ambiguous area update state"
                );
                update = Some(slot);
            }
        }
    }
    let update = update.context("missing area update state")?;
    ensure!(
        update != 0
            && update != init
            && emc.tables.get(20).is_some_and(|t| t.len() == 1)
            && has_ops(&script(20, 0)?, &[0x2a, 0x07, 0x22]),
        "unrecognized area reset"
    );
    // Replacing a shared helper would silently rewrite unrelated combat branches.
    for (t, slots) in emc.tables.iter().enumerate() {
        for (s, bytes) in slots.iter().enumerate() {
            for cmd in instructions(bytes)? {
                match *cmd {
                    [0x14, m] if m == route => ensure!(
                        t == 0 && (s == 0 || s == init),
                        "route macro {route} also called from {t}:{s}"
                    ),
                    [0x20, dest] if t == 0 && s != 0 => ensure!(
                        ![init, update].contains(&usize::from(dest)),
                        "area state {dest} also called from state {s}"
                    ),
                    _ => {}
                }
            }
        }
    }
    // GU area init/enter, update/finish, route and reset. Keep the original callers.
    emc.tables[0][init] = vec![0x94, 0, 0, 0x95, 0, 0, 0xff];
    emc.tables[0][update] = vec![0x4e, 0, 0x4e, 2, 0x96, 0, 0, 0x4e, 0xff, 0x97, 0, 0xff];
    emc.tables[1][usize::from(route)] = vec![0x9e, 0, 0, 0xff];
    emc.tables[20][0] = vec![0x88, 0xa0, 0, 0, 0xa1, 0, 0xff];
    Ok(())
}

impl FollowUps {
    fn insert(&mut self, from: Action, link: Edge, motions: &BTreeMap<u8, &Asset>) -> Result<()> {
        ensure!(
            from.0 != 13 && from != (0, 255),
            "GU cannot resume a chain at {from:?}"
        );
        if let Destination::Query { cases, .. } = &link.next {
            let mut keys = BTreeSet::new();
            ensure!(
                !cases.is_empty() && cases.iter().all(|(k, _)| keys.insert(*k)),
                "empty or repeated query case for {from:?}"
            );
        }
        for (i, &ActionMarker { clip, frame, when }) in link.markers.iter().enumerate() {
            ensure!(
                link.markers[..i]
                    .iter()
                    .filter(|m| m.clip == clip)
                    .all(|m| m.when.is_some() && m.when != when && m.frame < frame),
                "duplicate or unreachable marker for {from:?} clip {clip}"
            );
            let lmt = motions
                .get(&((clip >> 8) as u8))
                .with_context(|| format!("missing bank for {from:?} clip {clip}"))?;
            let end = lmt_clip_end(&lmt.data, clip as u8)
                .with_context(|| format!("{from:?} clip {clip}"))?;
            ensure!(
                frame > 0 && u32::from(frame) <= end,
                "unreachable {from:?} clip {clip} frame {frame} (end {end})"
            );
        }
        ensure!(
            self.links.insert(from, link).is_none(),
            "ambiguous follow-up for {from:?}"
        );
        Ok(())
    }

    // Expand in place, without adding a 14 call or changing the macro
    // history read by 6E. Only the current path must be acyclic: two paths
    // may share a landing, and a landing may also have independent callers.
    fn emit(
        &mut self,
        action: Action,
        site: (usize, usize),
        path: &mut BTreeSet<Action>,
        out: &mut Vec<u8>,
    ) -> Result<()> {
        ensure!(action != (0, 255), "empty action in follow-up");
        out.extend([0, action.0, action.1]);
        // GU branch handlers such as 87520 return a signed halfword skip.
        ensure!(
            out.len() <= i16::MAX as usize,
            "oversized expanded EMC slot {site:?}"
        );
        self.sites
            .entry(action)
            .or_default()
            .push((site.0, site.1, out.len()));
        let Some(link) = self.links.get(&action) else {
            return Ok(());
        };
        ensure!(path.insert(action), "cyclic EMC follow-up at {action:?}");
        match link.next.clone() {
            Destination::Action(next) => self.emit(next, site, path, out)?,
            Destination::TargetSide { negative, positive } => {
                out.extend([0x2e, 0, 0]);
                self.emit(positive, site, path, out)?;
                out.extend([0x2e, 2]);
                self.emit(negative, site, path, out)?;
                out.extend([0x2e, 0xff]);
            }
            Destination::Query {
                selector,
                cases,
                otherwise,
            } => {
                out.extend([0x6f, 0, selector]);
                for (value, next) in cases {
                    out.extend([0x6f, 1, value]);
                    self.emit(next, site, path, out)?;
                }
                out.extend([0x6f, 2]);
                if let Some(next) = otherwise {
                    self.emit(next, site, path, out)?;
                }
                out.extend([0x6f, 0xff]);
            }
        }
        path.remove(&action);
        Ok(())
    }
}

pub(super) fn expand_chains(
    emc: &mut EmcFile,
    chains: &[&[Action]],
    links: &[ActionLink],
    motions: &BTreeMap<u8, &Asset>,
    native: BTreeMap<Action, Edge>,
) -> Result<FollowUps> {
    let mut plan = FollowUps::default();
    for (from, edge) in native {
        plan.insert(from, edge, motions)?;
    }
    let mut heads = BTreeSet::new();
    for chain in chains {
        ensure!(chain.len() >= 2, "a fixed chain needs at least two actions");
        heads.insert(chain[0]);
        for pair in chain.windows(2) {
            plan.insert(pair[0], Edge::new(Route::Action(pair[1])), motions)?;
        }
    }
    for &link in links {
        plan.insert(
            link.from,
            Edge {
                markers: link.markers.to_vec(),
                ..Edge::new(link.next.owned())
            },
            motions,
        )?;
    }
    if plan.links.is_empty() {
        return Ok(plan);
    }
    let mut edits = Vec::new();
    let mut standalone = Vec::new();
    for (t, table) in emc.tables.iter_mut().enumerate().take(MHGU_TABLE_COUNT) {
        for (s, bytes) in table.iter_mut().enumerate() {
            let mut out = Vec::with_capacity(bytes.len());
            let mut path = BTreeSet::new();
            let mut offset = 0;
            for cmd in instructions(bytes)? {
                offset += cmd.len();
                if let [0, group, slot] = *cmd {
                    let id = (group, slot);
                    heads.remove(&id);
                    if plan.links.contains_key(&id) {
                        let start = out.len() + cmd.len();
                        plan.emit(id, (t, s), &mut path, &mut out)?;
                        // An existing first action conflicts even if its tail
                        // differs. For a block, compare the whole condition and
                        // both arms: the next query may reuse the selector.
                        let added = &out[start..];
                        let prefix = if added[0] == 0 { &added[..3] } else { added };
                        ensure!(
                            !bytes[offset..].starts_with(prefix),
                            "follow-up for {id:?} already present at {t}:{s}+{offset}"
                        );
                        continue;
                    }
                    standalone.push((id, (t, s, out.len() + cmd.len())));
                }
                out.extend_from_slice(cmd);
            }
            if out.len() != bytes.len() {
                ensure!(
                    out.len() <= i16::MAX as usize,
                    "oversized expanded EMC slot {t}:{s}"
                );
                edits.push((bytes, out));
            }
        }
    }
    ensure!(
        heads.is_empty(),
        "no EMC entry for fixed chain(s) {heads:?}"
    );
    for id in plan.links.keys() {
        ensure!(
            plan.sites.contains_key(id),
            "unreachable EMC transition {id:?}"
        );
    }
    // A terminal action may also be entered independently. Preserve those
    // real callers, but never return a detached chain to an unrelated PC.
    for (id, site) in standalone {
        if let Some(sites) = plan.sites.get_mut(&id) {
            sites.push(site);
        }
    }
    for (bytes, out) in edits {
        *bytes = out;
    }
    Ok(plan)
}

#[cfg(test)]
mod tests;
