//! SDK declarations derived from the actual per-entity resources.
use super::{
    BuiltEntity, Destination,
    commands::{EntryGate, FollowUps},
    effects::ConvertedEffects,
};
use anyhow::{Result, ensure};
use std::{collections::BTreeMap, fmt::Write};

pub(super) fn write(
    out: &mut String,
    role: &str,
    entity: &BuiltEntity,
    effects: &ConvertedEffects,
    primary_joints: &BTreeMap<u8, u8>,
) -> Result<()> {
    let key = role.to_ascii_uppercase();
    out.push_str(&entity.resources);
    if let Some(joint) = entity.parent_joint {
        ensure!(
            primary_joints.contains_key(&joint),
            "parent skeleton lacks joint {joint}"
        );
        writeln!(out, "pub const {key}_PARENT_JOINT: u16 = {joint};")?;
    }
    writeln!(
        out,
        "pub const SOUND_{key}: &CStr = c{:?};",
        entity.sound_srqr_path
    )?;
    writeln!(out, "pub const SURFACE_SETS_{key}: &[&[(u8, &CStr)]] = &[")?;
    for set in &entity.surface_sets {
        writeln!(out, "    &[")?;
        for (bone, path) in set {
            writeln!(out, "        ({bone}, c{path:?}),")?;
        }
        writeln!(out, "    ],")?;
    }
    writeln!(out, "];")?;
    // Unlike ordinary stage SBCs, a rideable monster can provide a
    // separate hunter-only floor, using the original EMD strip order.
    if !entity.strips.is_empty() {
        writeln!(out, "pub const STRIPS_{key}: &[&[(u8,&[[f32;3]])]] = &[")?;
        for set in &entity.strips {
            writeln!(out, "    &[")?;
            for strip in set {
                ensure!(
                    strip.vertices.iter().flatten().all(|f| f.is_finite()),
                    "invalid EMD vertex"
                );
                writeln!(
                    out,
                    "        ({}, &{:?}),",
                    u8::try_from(strip.bone_id)?,
                    strip.vertices
                )?;
            }
            writeln!(out, "    ],")?;
        }
        writeln!(out, "];")?;
    }
    // All actors implement the same MEF event layout. A pair can play events
    // through one handler and still choose an independent particle bank.
    if role == "body" {
        // Compact MEF animation trigger table `(clip_id, start, end, route, logical_bone, gate, mode)`.
        writeln!(out, "#[derive(Clone, Copy)]")?;
        writeln!(out, "pub struct MefSpan {{")?;
        writeln!(out, "    pub clip: u16,")?;
        writeln!(out, "    pub start: u16,")?;
        writeln!(out, "    pub end: u16,")?;
        writeln!(out, "    pub route: u16,")?;
        writeln!(out, "    pub bone: i16,")?;
        writeln!(out, "    pub offset: [f32; 3],")?;
        writeln!(out, "    pub follow: bool,")?;
        writeln!(out, "    pub angles: [u16; 3],")?;
        writeln!(out, "    pub gate: u8,")?;
        writeln!(out, "    pub mode: u8,")?;
        writeln!(out, "}}")?;
    }
    if role != "body" {
        writeln!(out, "pub mod entity_{role} {{ use super::CStr;")?;
        if !effects.routes.is_empty() {
            writeln!(out, "pub use super::MefSpan;")?;
        }
    }
    writeln!(
        out,
        "pub const fn logical_to_physical(logical: u8) -> Option<u16> {{"
    )?;
    writeln!(out, "    match logical {{")?;
    for (log_id, phys_id) in &entity.logical_to_physical {
        writeln!(out, "        {log_id} => Some({phys_id}),")?;
    }
    writeln!(out, "        _ => None,\n    }}\n}}")?;
    for (table, slot, index) in &entity.extra_events {
        writeln!(out, "pub const EMC_EVENT_{table}_{slot}: u8 = {index};")?;
    }
    write_follow_ups(out, &entity.follow_ups)?;
    for (name, row) in &entity.world_rows {
        writeln!(out, "pub const HDE_{name}: u16 = {row};")?;
    }
    if !effects.routes.is_empty() {
        write_effects(out, effects)?;
    }
    if role != "body" {
        writeln!(out, "}}")?;
    }
    Ok(())
}

fn write_follow_ups(out: &mut String, plan: &FollowUps) -> Result<()> {
    if plan.links.is_empty() {
        return Ok(());
    }
    writeln!(out, "use mhgu_sdk::monster::ActionId;")?;
    if plan
        .links
        .values()
        .any(|edge| edge.entry != EntryGate::Play)
    {
        writeln!(
            out,
            "pub fn emc_at_entry(id:ActionId, _query:impl FnOnce(u8)->i32)->bool {{\n    match (id.group,id.slot) {{"
        )?;
        for (id, edge) in &plan.links {
            match edge.entry {
                EntryGate::Play => {}
                EntryGate::Immediate => writeln!(out, "        {id:?} => true,")?,
                EntryGate::If(q, v) => writeln!(out, "        {id:?} => _query({q}) == {v},")?,
            }
        }
        writeln!(out, "        _ => false,\n    }}\n}}")?;
    }
    if plan.links.values().any(|edge| edge.roll_cutoff.is_some()) {
        writeln!(
            out,
            "pub fn emc_rank_roll(id:ActionId, g_rank:bool, seed:u16)->i32 {{\n    if !g_rank {{ return 0; }}\n    let cutoff = match (id.group,id.slot) {{"
        )?;
        for (id, edge) in &plan.links {
            if let Some(cutoff) = edge.roll_cutoff {
                writeln!(out, "        {id:?} => {cutoff},")?;
            }
        }
        writeln!(
            out,
            "        _ => return 1,\n    }};\n    1 + i32::from(seed % 100 >= cutoff)\n}}"
        )?;
    }
    writeln!(
        out,
        "pub fn emc_crossed(id: ActionId, clip: u16, _crossed: impl Fn(u16) -> bool, _query: impl Fn(u8) -> i32) -> bool {{"
    )?;
    writeln!(out, "    match (id.group, id.slot, clip) {{")?;
    for (&(g, s), link) in &plan.links {
        for marker in &link.markers {
            write!(out, "        ({g}, {s}, {})", marker.clip)?;
            if let Some((selector, value)) = marker.when {
                writeln!(
                    out,
                    " if _crossed({}) && _query({selector}) == {value} => true,",
                    marker.frame
                )?;
            } else {
                writeln!(out, " => _crossed({}),", marker.frame)?;
            }
        }
    }
    writeln!(out, "        _ => false,\n    }}\n}}")?;
    if plan.links.values().any(|link| link.timer.is_some()) {
        writeln!(
            out,
            "pub enum EmcTimer {{ FromStart(f32), AfterEnd(f32), Past(f32), None }}"
        )?;
        writeln!(
            out,
            "pub fn emc_timer(id: ActionId, clip: u16) -> EmcTimer {{\n    match (id.group, id.slot, clip) {{"
        )?;
        for (&(g, s), link) in &plan.links {
            if let Some(t) = link.timer {
                let kind = t.kind;
                writeln!(
                    out,
                    "        ({g}, {s}, {}) => EmcTimer::{kind:?}({}.),",
                    t.clip, t.frames
                )?;
            }
        }
        writeln!(out, "        _ => EmcTimer::None,\n    }}\n}}")?;
    }
    if plan.links.values().any(|link| !link.guest_wait.is_empty()) {
        writeln!(
            out,
            "pub fn emc_guest_wait(id: ActionId, clip:u16) -> Option<u16> {{\n    match (id.group,id.slot,clip) {{"
        )?;
        for (&(g, s), link) in &plan.links {
            for &(clip, repeat) in &link.guest_wait {
                writeln!(
                    out,
                    "        ({g}, {s}, {clip} | {repeat}) => Some({repeat}),"
                )?;
            }
        }
        writeln!(out, "        _ => None,\n    }}\n}}")?;
    }
    if plan
        .links
        .values()
        .any(|link| matches!(link.predicate, Some(crate::NativeQuery::Target(_))))
    {
        writeln!(
            out,
            "pub fn emc_target_kind(id:ActionId) -> Option<u8> {{\n    match (id.group,id.slot) {{"
        )?;
        for (id, link) in &plan.links {
            if let Some(crate::NativeQuery::Target(kind)) = link.predicate {
                writeln!(out, "        {id:?} => Some({kind}),")?;
            }
        }
        writeln!(out, "        _ => None,\n    }}\n}}")?;
    }
    writeln!(out, "pub enum EmcStep {{ Native, Continue, Detached }}")?;
    writeln!(
        out,
        "pub fn emc_step(id: ActionId, pos: Option<(u8, u8, u32)>) -> EmcStep {{"
    )?;
    writeln!(
        out,
        "    let (step, sites): (EmcStep, &[(u8, u8, u32)]) = match (id.group, id.slot) {{"
    )?;
    for (id, sites) in &plan.sites {
        let step = if plan.links.contains_key(id) {
            "Continue"
        } else {
            "Native"
        };
        writeln!(out, "        {id:?} => (EmcStep::{step}, &{sites:?}),")?;
    }
    writeln!(
        out,
        "        _ => return EmcStep::Native,\n    }};\n    if pos.is_some_and(|pc| sites.contains(&pc)) {{ step }} else {{ EmcStep::Detached }}\n}}"
    )?;

    // Only used when a direct request or an ownership change lacks the original cursor.
    writeln!(
        out,
        "pub fn emc_follow_up(id: ActionId, _query: impl FnOnce(u8) -> i32, _positive: impl FnOnce() -> bool) -> Option<ActionId> {{"
    )?;
    writeln!(out, "    let (group, slot) = match (id.group, id.slot) {{")?;
    for (from, link) in &plan.links {
        write!(out, "        {from:?} => ")?;
        match &link.next {
            Destination::Action(next) => writeln!(out, "{next:?},")?,
            Destination::TargetSide { negative, positive } => {
                writeln!(
                    out,
                    "if _positive() {{ {positive:?} }} else {{ {negative:?} }},"
                )?;
            }
            Destination::Query {
                selector,
                cases,
                otherwise,
            } => {
                writeln!(out, "match _query({selector}) {{")?;
                for (value, next) in cases {
                    writeln!(out, "            {value} => {next:?},")?;
                }
                match otherwise {
                    Some(next) => writeln!(out, "            _ => {next:?},")?,
                    None => writeln!(out, "            _ => return None,")?,
                }
                writeln!(out, "        }},")?;
            }
        }
    }
    writeln!(
        out,
        "        _ => return None,\n    }};\n    Some(ActionId::new(group, slot))\n}}"
    )?;
    Ok(())
}

fn write_effects(out: &mut String, effects: &ConvertedEffects) -> Result<()> {
    // Effects bank & named route constants.
    writeln!(
        out,
        "pub const EFFECT_PEL: &CStr = c{:?};",
        effects.pel_path
    )?;
    let mut route_bytes = Vec::with_capacity(effects.routes.len() * 4);
    for &(first, count) in &effects.routes {
        route_bytes.extend(first.to_le_bytes());
        route_bytes.extend(count.to_le_bytes());
    }
    writeln!(
        out,
        "pub static EFFECTS: mhgu_sdk::particle::Bank = mhgu_sdk::particle::Bank::new(EFFECT_PEL, &{route_bytes:?});"
    )?;
    for (efl_leaf, route_idx) in &effects.named_routes {
        let ident = efl_leaf.to_ascii_uppercase();
        writeln!(out, "pub const FX_{ident}: usize = {route_idx};")?;
    }

    writeln!(out, "pub const MEF_SPANS: &[MefSpan] = &[")?;
    for sp in &effects.spans {
        let Some(def) = effects.mef_defs.get(&sp.mef_key) else {
            continue;
        };
        let Some(&route) = effects.mef_routes.get(&sp.mef_key) else {
            continue;
        };
        let offset = if def.flags & 0x200 != 0 {
            def.offset
        } else {
            [0.; 3]
        };
        let rotation = if def.flags & 0x200 != 0 {
            def.rotation
        } else {
            [0.; 3]
        };
        writeln!(
            out,
            "    MefSpan {{ clip: {}, start: {}, end: {}, route: {}, bone: {}, offset: {:?}, follow: {}, angles: {:?}, gate: {}, mode: {} }},",
            sp.clip_id,
            sp.start_frame,
            sp.end_frame,
            route,
            def.joint,
            offset,
            def.flags & 1 != 0,
            rotation.map(|deg| (deg * (65536.0 / 360.0)) as i32 as u16),
            def.gate,
            def.mode,
        )?;
    }
    writeln!(out, "];")?;

    // One definition can be used by many clips. Keep placement flags per
    // route so plugins that only need follow don't grow their event tables.
    let mut flags = vec![0u32; effects.routes.len()];
    for (&key, &route) in &effects.mef_routes {
        flags[usize::from(route)] = effects.mef_defs[&key].flags;
    }
    writeln!(out, "pub const MEF_FLAGS: &[u32] = &{flags:?};")?;

    Ok(())
}
