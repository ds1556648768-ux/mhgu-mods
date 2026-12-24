//! Audit PC directories, loose resources or DCX records without exporting game data.
#[path = "inspect/assets.rs"]
mod assets;
#[path = "inspect/index.rs"]
mod index;
use anyhow::{Context, Result, bail, ensure};
use binrw::BinWrite;
use eldenring_resource::{
    asset_name,
    bnd4::Binder,
    dcx::{Dcx, read_record},
    hkx::{Compendium, Hkx, animation::SplineAnimation},
    regulation,
    tae::Tae,
    vfs,
};
use std::{
    env,
    io::{Cursor, Read, Seek},
};

const LIMIT: usize = 512 << 20;

#[derive(Clone, Copy)]
enum Mode {
    Summary,
    Sample,
    Animation(i64),
}

fn events(name: &str, data: &[u8], id: i64) -> Result<bool> {
    let tae = Tae::parse(data)?;
    let Some(anim) = tae.animations.iter().find(|a| a.record.id == id) else {
        return Ok(false);
    };
    println!(
        "{name}  animation={id}  bank={}  events={}",
        tae.header.event_bank,
        anim.events.len()
    );
    for e in &anim.events {
        let end = if e.end_seconds == f32::MAX {
            "end".into()
        } else {
            format!("{:.5}s", e.end_seconds)
        };
        print!(
            "  {:.5}s..{end}  type={}  ",
            e.start_seconds, e.data.event_type
        );
        match e.decode(tae.header.event_bank)?.fields {
            Some(fields) => println!("{fields:?}"),
            None => println!("raw={:02x?}", e.parameters.bytes),
        }
    }
    Ok(true)
}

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

fn inspect_samples(animation: &SplineAnimation<'_>, name: &str) -> Result<()> {
    let clip = animation.decode()?;
    for issue in clip.invalid_components() {
        eprintln!("{name}   neutral component {issue:?}");
    }
    for (index, frame) in clip.frames().enumerate() {
        let frame = frame.with_context(|| format!("frame {index}"))?;
        ensure!(
            frame.transforms.iter().all(|v| v.translation.is_finite()
                && v.scale.is_finite()
                && v.rotation.is_normalized())
                && frame.floats.iter().all(|f| f.is_finite()),
            "invalid track value in frame {index}"
        );
        if let Some(motion) = frame.root_motion {
            ensure!(
                motion.translation.is_finite() && motion.rotation.is_normalized(),
                "invalid root motion in frame {index}"
            );
        }
        ensure!(
            frame == clip.sample(frame.time)?,
            "frame and time disagree at {index}"
        );
    }
    println!(
        "  sampled {} frames, {} float tracks, {} neutral replacements",
        clip.frame_count(),
        clip.float_track_count(),
        clip.invalid_components().len()
    );
    Ok(())
}

fn inspect_binder(data: &[u8], mode: Mode) -> Result<()> {
    let b = Binder::parse(data)?;
    if let Mode::Animation(id) = mode {
        let mut found = false;
        for m in &b.members {
            let path = m.path();
            if let Some(name) = asset_name(&path)
                && name.to_ascii_lowercase().ends_with(".tae")
            {
                let data = m.unpack(LIMIT)?;
                found |= events(name, &data, id)?;
            }
        }
        ensure!(found, "missing TAE animation {id}");
        return Ok(());
    }
    ensure!(b.to_bytes()? == data, "BND4 reconstruction mismatch");
    println!("BND4   {} members", b.members.len());
    let model_binder = b
        .members
        .iter()
        .any(|m| m.path().to_ascii_lowercase().ends_with(".flver"));
    let tables = b
        .members
        .iter()
        .filter(|m| m.path().to_ascii_lowercase().ends_with(".compendium"))
        .map(|m| m.unpack(LIMIT).with_context(|| m.path()))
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
        if let Some(name) = asset_name(name) {
            let data = m.unpack(LIMIT).with_context(|| path.clone())?;
            inspect(&data, name, mode).with_context(|| path.clone())?;
        } else if !model_binder && lower.ends_with(".hkx") {
            let data = m.unpack(LIMIT).with_context(|| path.clone())?;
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
                if matches!(mode, Mode::Sample) {
                    inspect_samples(&animation, name).with_context(|| path.clone())?;
                }
            }
        }
    }
    Ok(())
}

fn inspect(data: &[u8], name: &str, mode: Mode) -> Result<()> {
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
        Some(b"BHD5") => index::inspect(data, None, &[], mode),
        Some(b"BND4") => inspect_binder(data, mode),
        Some(b"TAE ") if let Mode::Animation(id) = mode => {
            ensure!(events(name, data, id)?, "missing TAE animation {id}");
            Ok(())
        }
        Some(b"TAE ") => inspect_tae(data),
        _ if assets::inspect(name, data, matches!(mode, Mode::Sample))? => Ok(()),
        _ => bail!("unsupported PC resource {name}"),
    }
}

fn inspect_file(file: &vfs::VfsPath, path: &str, mode: Mode) -> Result<()> {
    ensure!(
        file.metadata()?.len <= LIMIT as u64,
        "large archive requires explicit DCX offsets"
    );
    let mut bytes = vfs::read(file, LIMIT)?;
    if file.filename().eq_ignore_ascii_case("regulation.bin")
        && !bytes.starts_with(b"DCX\0")
        && !bytes.starts_with(b"BND4")
    {
        bytes = regulation::decrypt(&bytes)?;
    }
    inspect(&bytes, asset_name(path).unwrap_or(path), mode)
}

fn inspect_offset(file: &mut (impl Read + Seek), offset: u64, mode: Mode) -> Result<()> {
    let bytes = read_record(file, offset, LIMIT + Dcx::HEADER_SIZE)?;
    inspect(&bytes, &offset.to_string(), mode)
}

fn inspect_bdt_paths(data: &vfs::VfsPath, paths: &[String], mode: Mode) -> Result<()> {
    let name = data.filename();
    let stem = name.rsplit_once('.').context("missing BDT extension")?.0;
    let index = data.parent().join(format!("{stem}.bhd"))?;
    let refs: Vec<&str> = paths.iter().map(String::as_str).collect();
    let tree = vfs::archive(&index, data, &refs, LIMIT)?;
    for path in paths {
        let member = tree.join(path.trim_start_matches(['/', '\\']))?;
        ensure!(member.exists()?, "missing BHD5 path {path}");
        println!("{} :: {path}", data.filename());
        let bytes = vfs::read(&member, LIMIT).with_context(|| path.clone())?;
        inspect(&bytes, asset_name(path).unwrap_or(path), mode).with_context(|| path.clone())?;
    }
    Ok(())
}

fn main() -> Result<()> {
    let mut args = env::args().skip(1).peekable();
    let mode = if args.next_if(|s| s == "--animation").is_some() {
        Mode::Animation(args.next().context("expected an animation ID")?.parse()?)
    } else if args.next_if(|s| s == "--sample").is_some() {
        Mode::Sample
    } else {
        Mode::Summary
    };
    let path = args.next().context(
        "usage: inspect [--sample | --animation ID] <resource | BHD [game paths ... | --dictionary FILE] | BDT [game paths or decimal DCX offsets ...]>",
    )?;
    let input = vfs::physical_file(path.as_ref())?;
    if input
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("bhd"))
    {
        return index::inspect_file(&input, &args.collect::<Vec<_>>(), mode).context(path);
    }
    let rest: Vec<String> = args.collect();
    if rest.is_empty() {
        return inspect_file(&input, &path, mode).context(path);
    }
    let mut offsets = Vec::new();
    let mut game_paths = Vec::new();
    for arg in rest {
        if let Ok(offset) = arg.parse::<u64>() {
            offsets.push(offset);
        } else {
            game_paths.push(arg);
        }
    }
    if !game_paths.is_empty() {
        inspect_bdt_paths(&input, &game_paths, mode).context(path.clone())?;
    }
    if !offsets.is_empty() {
        let mut file = input.open_file().with_context(|| path.clone())?;
        for offset in offsets {
            println!("{path} @ {offset}");
            inspect_offset(&mut file, offset, mode).with_context(|| format!("{path} @ {offset}"))?;
        }
    }
    Ok(())
}
