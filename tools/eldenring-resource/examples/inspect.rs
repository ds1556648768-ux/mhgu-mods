//! Audit loose PC resources or DCX records at known offsets without exporting game data.
use anyhow::{Context, Result, bail, ensure};
use binrw::{BinRead, BinWrite};
use eldenring_resource::{
    bnd4::Binder,
    dcx::{Dcx, Header},
    hkx::{Compendium, Hkx},
    tae::Tae,
};
use std::{
    env,
    fs::File,
    io::{Cursor, Read, Seek, SeekFrom},
};

const LIMIT: usize = 512 << 20;

fn inspect_tae(data: &[u8]) -> Result<()> {
    let tae = Tae::parse(data)?;
    ensure!(tae.to_bytes()? == data, "TAE reconstruction mismatch");
    let mut count = 0;
    let mut typed = 0;
    for event in tae.animations.iter().flat_map(|a| &a.events) {
        let p = event.decode(tae.header.event_bank)?;
        let mut out = Cursor::new(Vec::new());
        if let Some(fields) = p.fields {
            fields.write_le(&mut out)?;
            typed += 1;
        }
        p.tail.bytes.write_le(&mut out)?;
        ensure!(
            out.into_inner() == event.parameters.bytes,
            "event parameter mismatch"
        );
        count += 1;
    }
    println!(
        "TAE {} bank {}   {} animations, {count} events, {typed} typed",
        tae.header.id,
        tae.header.event_bank,
        tae.animations.len()
    );
    Ok(())
}

fn inspect_binder(data: &[u8]) -> Result<()> {
    let b = Binder::parse(data)?;
    ensure!(b.to_bytes()? == data, "BND4 reconstruction mismatch");
    println!("BND4   {} members", b.members.len());
    let tables = b
        .members
        .iter()
        .filter(|m| m.path().to_ascii_lowercase().ends_with(".compendium"))
        .map(|m| m.unpack(LIMIT))
        .collect::<Result<Vec<_>>>()?;
    let compendia = tables
        .iter()
        .map(|data| {
            let c = Compendium::parse(data)?;
            ensure!(
                c.file.to_bytes()? == data.as_ref(),
                "TCM0 reconstruction mismatch"
            );
            Ok(c)
        })
        .collect::<Result<Vec<_>>>()?;
    for m in &b.members {
        let path = m.path();
        let lower = path.to_ascii_lowercase();
        let name = path.rsplit(['/', '\\']).next().unwrap_or(&path);
        if lower.ends_with(".tae") {
            inspect_tae(&m.unpack(LIMIT)?).with_context(|| path.clone())?;
        } else if lower.ends_with(".hkx") {
            let data = m.unpack(LIMIT)?;
            let hkx = Hkx::parse(&data, &compendia).with_context(|| path.clone())?;
            ensure!(
                hkx.file.to_bytes()? == data.as_ref(),
                "TAG0 reconstruction mismatch"
            );
            let container = hkx.animation_container().with_context(|| path.clone())?;
            for skeleton in container.skeletons {
                println!(
                    "{name}   {}   {} bones",
                    skeleton.name,
                    skeleton.bones.len()
                );
            }
            for animation in container.animations {
                let h = &animation.header;
                let mut remaining = animation.data;
                for i in 0..h.block_count {
                    let block = animation
                        .block(i as usize)
                        .with_context(|| format!("{path} block {i}"))?;
                    ensure!(
                        block.transform_tail.is_empty(),
                        "unclassified transform data in {path} block {i}"
                    );
                    let encoded = block.to_bytes()?;
                    remaining = remaining
                        .strip_prefix(encoded.as_slice())
                        .context("spline reconstruction mismatch")?;
                }
                ensure!(remaining.is_empty(), "unaccounted spline bytes");
                let samples = animation
                    .extracted_motion
                    .as_ref()
                    .map_or(0, |f| f.samples.len());
                println!(
                    "{name}   {} frames, {:.5}s, {} tracks, {} blocks, {samples} root samples",
                    h.frame_count,
                    h.animation.duration,
                    h.animation.transform_tracks,
                    h.block_count
                );
            }
        }
    }
    Ok(())
}

fn inspect(data: &[u8]) -> Result<()> {
    let unpacked;
    let data = if data.starts_with(b"DCX\0") {
        let dcx = Dcx::parse(data)?;
        ensure!(dcx.to_bytes()? == data, "DCX reconstruction mismatch");
        unpacked = dcx.unpack(LIMIT)?;
        &unpacked[..]
    } else {
        data
    };
    match data.get(..4) {
        Some(b"BND4") => inspect_binder(data),
        Some(b"TAE ") => inspect_tae(data),
        _ => bail!("expected a PC animation binder or TAE"),
    }
}

fn main() -> Result<()> {
    let mut args = env::args().skip(1);
    let path = args
        .next()
        .context("usage: inspect <ANIBND[.dcx] | TAE | BDT> [decimal DCX offsets ...]")?;
    let mut file = File::open(&path)?;
    if args.len() == 0 {
        ensure!(
            file.metadata()?.len() <= LIMIT as u64,
            "large archive requires explicit DCX offsets"
        );
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        return inspect(&bytes);
    }
    for arg in args {
        let offset = arg.parse::<u64>()?;
        file.seek(SeekFrom::Start(offset))?;
        let mut bytes = vec![0; Dcx::HEADER_SIZE];
        file.read_exact(&mut bytes)?;
        let header = Header::read_be(&mut Cursor::new(&bytes))?;
        let size = header.packed_size as usize;
        ensure!(size <= LIMIT, "DCX input too large");
        bytes.resize(Dcx::HEADER_SIZE + size, 0);
        file.read_exact(&mut bytes[Dcx::HEADER_SIZE..])?;
        println!("{path} @ {offset}");
        inspect(&bytes).with_context(|| format!("DCX at {offset}"))?;
    }
    Ok(())
}
