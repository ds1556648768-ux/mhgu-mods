//! Bake the Tarnished overlay from the supplied character binders and GU templates.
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

struct Gravity {
    pull: f32,
    shock: f32,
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
    let mut generated = String::new();
    let gravity = motion::bake(&source, &root, &mut assets, &mut generated)?;
    effects::bake(&root, output, &mut assets, gravity)?;
    sound::bake(&dat, &mut assets)?;
    fs::write(output.join("icon.tex"), presentation::icon()?)?;
    let bytes = arc::encode(&assets)?;
    fs::write(output.join("starscourge.rs"), generated)?;
    fs::write(output.join("tarnished.arc"), &bytes)?;
    println!(
        "tarnished.arc · {} resources · {} bytes",
        assets.len(),
        bytes.len()
    );
    Ok(())
}
