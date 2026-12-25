//! Extract retail Elden Ring FXR effects (textures, curves, 3D FLVER meshes, and
//! lightning pillars) for both Starscourge Greatsword and Ruins Greatsword.
use crate::{asset, source::Player, template};
use anyhow::{Context, Result};
use eldenring_motion_port::{
    Profile,
    pack::{Effect, Files, Plan, Target, Templates},
};
use mhgu_resource::{
    arc::{self, Asset},
    particle::{self, Template},
};
use std::{collections::BTreeMap, fs, path::Path};

struct RouteSpec {
    fxr_id: u32,
    file: &'static str,
    configs: &'static [usize],
    scale: Option<f32>,
    duration: Option<f32>,
}

struct BankSpec<'a> {
    namespace: &'a str,
    pel_path: &'a str,
    routes_file: &'a Path,
    specs: &'a [RouteSpec],
}

fn bake_bank(
    source: &Player,
    particle_template: Template,
    scale: f32,
    bank: &BankSpec<'_>,
    assets: &mut Vec<Asset>,
) -> Result<()> {
    let mut files = Files::default();
    for (name, data) in &source.sfx {
        files.insert(name, data)?;
    }
    let effects = bank
        .specs
        .iter()
        .map(|spec| Effect {
            file: spec.file.into(),
            duration: spec.duration,
            max_texture_dim: Some(256),
            scale: spec.scale,
            textures: BTreeMap::new(),
            configs: spec.configs.to_vec(),
        })
        .collect();
    let plan = Plan {
        name: bank.namespace.into(),
        scale: Some(scale),
        model: None,
        effects,
        sounds: vec![],
        timelines: vec![],
        combat: None,
    };
    let templates = Templates {
        skin: vec![],
        normal: vec![],
        particles: Some(particle_template),
    };
    let (bytes, index) = plan.build(
        &files,
        Target {
            hunter: None,
            profile: &Profile::default(),
            templates: &templates,
            motion: None,
        },
    )?;
    let pel_source = index
        .particles
        .as_deref()
        .context("FXR plan produced no PEL")?;
    for entry in arc::entries(&bytes)? {
        let data = entry.unpack()?;
        let name = if entry.kind == particle::PEL && entry.name == pel_source {
            bank.pel_path
        } else {
            entry.name
        };
        assets.push(asset(name, entry.kind, data));
    }

    // Build contiguous (first_selector, layer_count) route table in spec order.
    let mut routes = Vec::new();
    let mut cursor = 0usize;
    for spec in bank.specs {
        let count = index.effects[cursor..]
            .iter()
            .take_while(|layer| layer.id == spec.fxr_id)
            .count();
        anyhow::ensure!(
            count > 0,
            "FXR {} produced zero layers in {}",
            spec.fxr_id,
            bank.namespace
        );
        let first = index.effects[cursor].selector;
        routes.extend(first.to_le_bytes());
        routes.extend((count as u16).to_le_bytes());
        cursor += count;
    }
    anyhow::ensure!(
        cursor == index.effects.len(),
        "unassigned FXR layers in {}",
        bank.namespace
    );
    println!(
        "{} · {} retail FXR layers across {} routes",
        bank.pel_path,
        index.effects.len(),
        bank.specs.len()
    );
    fs::write(bank.routes_file, routes)?;
    Ok(())
}

pub fn bake(
    source: &Player,
    root: &Path,
    output: &Path,
    scale: f32,
    assets: &mut Vec<Asset>,
) -> Result<()> {
    let name = r"effect\pl\w00\w00_000";
    let pel = template(
        root,
        "player/quest/w00.arc",
        particle::PEL,
        r"effect\pel\pl\w00_000",
    )?;
    let efl = template(root, "player/quest/w00.arc", particle::EFL, name)?;
    let base_sc = Template::read(&pel, name, &efl)?;
    let base_ruins = Template::read(&pel, name, &efl)?;

    // Starscourge Greatsword retail FXRs:
    // Route 0: 450552 (blade purple gravity lightning attachment)
    // Route 1: 450550 (Starcaller Cry gather vortex)
    // Route 2: 450551 (Starcaller Cry release & contracting pull ring)
    // Route 3: 450553 (Starcaller Cry follow-up shockwave + 3D s83041 dome)
    let starscourge_specs = [
        RouteSpec {
            fxr_id: 450552,
            file: "f000450552.fxr",
            configs: &[3, 5],
            scale: Some(0.55),
            duration: Some(0.5),
        },
        RouteSpec {
            fxr_id: 450550,
            file: "f000450550.fxr",
            configs: &[4, 5, 8],
            scale: Some(1.0),
            duration: Some(0.6),
        },
        RouteSpec {
            fxr_id: 450551,
            file: "f000450551.fxr",
            configs: &[2, 3, 4, 12],
            scale: Some(2.6),
            duration: Some(0.6),
        },
        RouteSpec {
            fxr_id: 450553,
            file: "f000450553.fxr",
            configs: &[4, 5, 6, 9],
            scale: Some(1.5),
            duration: Some(0.8),
        },
    ];
    bake_bank(
        source,
        base_sc,
        scale,
        &BankSpec {
            namespace: "tarnished_fx_sc",
            pel_path: r"effect\pel\tarnished\starscourge",
            routes_file: &output.join("starscourge_routes.bin"),
            specs: &starscourge_specs,
        },
        assets,
    )?;

    // Ruins Greatsword retail FXRs:
    // Route 0: 450115 (Wave of Destruction sword gravity charge)
    // Route 1: 450111 (Charged Heavy Attack gravity burst: lightning pillar + ground ring + smoke)
    // Route 2: 450116 (Wave of Destruction ground eruption node: tall lightning pillar + ring + flash + arcs)
    let ruins_specs = [
        RouteSpec {
            fxr_id: 450115,
            file: "f000450115.fxr",
            configs: &[2, 4],
            scale: Some(0.7),
            duration: Some(0.6),
        },
        RouteSpec {
            fxr_id: 450111,
            file: "f000450111.fxr",
            configs: &[2, 3, 4],
            scale: Some(0.85),
            duration: Some(0.6),
        },
        RouteSpec {
            fxr_id: 450116,
            file: "f000450116.fxr",
            configs: &[2, 4, 5, 12, 16],
            scale: Some(1.15),
            duration: Some(0.75),
        },
    ];
    bake_bank(
        source,
        base_ruins,
        scale,
        &BankSpec {
            namespace: "tarnished_fx_ruins",
            pel_path: r"effect\pel\tarnished\ruins",
            routes_file: &output.join("ruins_routes.bin"),
            specs: &ruins_specs,
        },
        assets,
    )?;
    Ok(())
}
