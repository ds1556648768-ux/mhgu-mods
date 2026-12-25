//! Bake the Tarnished overlay (Starscourge Greatsword & Ruins Greatsword)
//! from retail Elden Ring binders, common FXR archives, and GU templates.
mod blades;
mod effects;
mod motion;
mod presentation;
mod sound;
mod source;

use anyhow::{Context, Result};
use eldenring_resource::vfs::PhysicalFS;
use mhgu_resource::arc::{self, Asset};
use std::{env, fs, path::Path};

pub struct Gravity {
    pub pull: f32,
    pub shock: f32,
}

fn asset(name: &str, kind: u32, data: Vec<u8>) -> Asset {
    Asset {
        name: name.into(),
        kind,
        data,
    }
}

fn template(root: &Path, path: &str, kind: u32, name: &str) -> Result<Vec<u8>> {
    let bytes = fs::read(root.join(path)).with_context(|| path.to_owned())?;
    arc::entries(&bytes)?
        .into_iter()
        .find(|entry| entry.kind == kind && entry.name == name)
        .with_context(|| format!("missing {name} in {path}"))?
        .unpack()
}

fn main() -> Result<()> {
    let [input, romfs, output] = env::args_os()
        .skip(1)
        .collect::<Vec<_>>()
        .try_into()
        .map_err(|_| anyhow::anyhow!("expected <Elden Ring resource root> <GU RomFS> <output>"))?;
    let root = Path::new(&romfs).join("nativeNX/arc");
    let output = Path::new(&output);
    fs::create_dir_all(output)?;
    let dat = source::game_files(PhysicalFS::new(&input).into())
        .with_context(|| Path::new(&input).display().to_string())?;
    let source =
        source::Player::read(&dat).with_context(|| Path::new(&input).display().to_string())?;
    let mut assets = Vec::new();
    let mut starscourge_gen = String::new();
    let mut ruins_gen = String::new();
    let baked = motion::bake_all(&source, &root, &mut assets, &mut starscourge_gen, &mut ruins_gen)?;
    effects::bake(&source, &root, output, baked.scale, &mut assets)?;
    sound::bake(&dat, &mut assets)?;
    fs::write(output.join("icon.tex"), presentation::icon()?)?;
    let bytes = arc::encode(&assets)?;
    fs::write(output.join("starscourge.rs"), starscourge_gen)?;
    fs::write(output.join("ruins.rs"), ruins_gen)?;
    fs::write(output.join("tarnished.arc"), &bytes)?;
    println!(
        "tarnished.arc · {} resources · {} bytes",
        assets.len(),
        bytes.len()
    );
    Ok(())
}
