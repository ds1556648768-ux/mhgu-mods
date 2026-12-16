//! SDK declarations derived from the actual per-entity resources.
use super::{BuiltEntity, effects::ConvertedEffects};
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
    if role != "body" {
        writeln!(out, "pub mod entity_{role} {{ use super::CStr;")?;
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
    for (name, row) in &entity.world_rows {
        writeln!(out, "pub const HDE_{name}: u16 = {row};")?;
    }
    if effects.route_count > 0 {
        write_effects(out, effects)?;
    }
    if role != "body" {
        writeln!(out, "}}")?;
    }
    Ok(())
}

fn write_effects(out: &mut String, effects: &ConvertedEffects) -> Result<()> {
    // Effects bank & named route constants.
    writeln!(
        out,
        "pub const EFFECT_PEL: &CStr = c{:?};",
        effects.pel_path
    )?;
    let mut route_bytes = Vec::with_capacity(effects.route_count * 4);
    for idx in 0..effects.route_count {
        let sel = idx as u16;
        route_bytes.extend(sel.to_le_bytes());
        route_bytes.extend(1u16.to_le_bytes());
    }
    writeln!(
        out,
        "pub static EFFECTS: mhgu_sdk::particle::Bank = mhgu_sdk::particle::Bank::new(EFFECT_PEL, &{route_bytes:?});"
    )?;
    for (efl_leaf, route_idx) in &effects.named_routes {
        let ident = efl_leaf.to_ascii_uppercase();
        writeln!(out, "pub const FX_{ident}: usize = {route_idx};")?;
    }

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
    let mut flags = vec![0u32; effects.route_count];
    for (&key, &route) in &effects.mef_routes {
        flags[usize::from(route)] = effects.mef_defs[&key].flags;
    }
    writeln!(out, "pub const MEF_FLAGS: &[u32] = &{flags:?};")?;

    Ok(())
}
