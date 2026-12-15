//! Convert the Frontier quest picker's species image to a standalone GU sprite.
use anyhow::{Context, Result, ensure};
use clap::Parser;
use mhfz_resource::{image, pac};
use std::{fs, path::PathBuf};

#[derive(Parser)]
struct Args {
    #[arg(long)]
    dat: PathBuf,
    #[arg(long)]
    species: u8,
    #[arg(long)]
    output: PathBuf,
}

fn main() -> Result<()> {
    let args = Args::parse();
    let header = pac::decode(fs::read(args.dat.join("mhfdat.bin"))?)?;
    // 81156C5E reads the halfword table at Vita header +1308 (PC file +0x51c).
    let table = u32::from_le_bytes(
        *header
            .get(0x51c..)
            .and_then(|s| s.first_chunk())
            .context("missing quest icon table pointer")?,
    ) as usize;
    let row = header
        .get(table..)
        .and_then(|s| s.get(2 * usize::from(args.species)..))
        .and_then(|s| s.first_chunk())
        .context("missing species icon row")?;
    let member = u16::from_le_bytes(*row);
    ensure!(
        args.species < 177 && member < 142 && member != 132,
        "no species-specific quest image"
    );
    let pack = pac::decode(fs::read(args.dat.join("micon128.bin"))?)?;
    let icon = image::decode(&pac::member(&pack, usize::from(member))?)?;
    ensure!(
        (icon.width, icon.height) == (128, 128),
        "unexpected quest image dimensions"
    );
    let tex = mhgu_resource::tex::rgba8_unmipped(icon.width, icon.height, &icon.rgba)?;
    fs::write(args.output, tex)?;
    println!(
        "species {} → micon128 member {member} (128×128 RGBA)",
        args.species
    );
    Ok(())
}
