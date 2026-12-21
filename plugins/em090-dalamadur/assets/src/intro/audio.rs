//! GU has one stream on the quest intro channel. Render the 4U event,
//! party-size sound mix, and stage-music cue on the original 60 Hz timeline.
use super::*;
use mh4u_resource::{audio::decode_madp_pcm, opus, sound};
use mhgu_resource::sdl::{Scene, Values};

fn stream(scene: &Scene, name: &str) -> Result<(u32, u16)> {
    let root = scene
        .nodes
        .iter()
        .position(|n| n.name == name)
        .context("missing event stream")?;
    let property = |key: &str| {
        scene
            .nodes
            .iter()
            .find(|n| n.name == key && n.parent as usize == root)
            .context("missing event stream parameter")
    };
    let calls = property("mStreamCallFlag")?;
    let Values::Bytes(values) = &calls.values else {
        anyhow::bail!("bad event calls")
    };
    let trigger = values
        .iter()
        .position(|&v| v == 1)
        .context("missing stream trigger")?;
    let frame = calls.times[trigger] & 0xffffff;
    let ids = property("mStreamId")?;
    let Values::Bytes(ids) = &ids.values else {
        anyhow::bail!("bad stream IDs")
    };
    Ok((
        frame,
        u32::from_le_bytes(ids[trigger * 4..trigger * 4 + 4].try_into()?).try_into()?,
    ))
}

pub(super) fn convert(ctx: &SceneBuilder<'_>, tag: &str, scene: &Scene) -> Result<()> {
    let bgm = ctx.dat.join("sound/bgm");
    let music = decode_madp_pcm(&fs::read(bgm.join(format!("event/bgm/wav/{tag}_bgm.mca")))?)?;
    let (entry, _) = stream(scene, "BgmEventStream")?;
    let (se, _) = stream(scene, "SeEventStream")?;
    let (battle, track) = stream(scene, "BgmBattleStream")?;
    let bank = fs::read(bgm.join("stage/bgm_st_08.stq"))?;
    let wave = sound::stream_wave(&bank, track, r"sound\bgm\stage\wav\")?;
    let phase = decode_madp_pcm(&fs::read(bgm.join(format!("stage/wav/{wave}.mca")))?)?;
    let path = ctx.output.join("sound/bgm/event/quest");
    fs::create_dir_all(path.join("wav"))?;
    let mut tracks = Vec::new();
    for count in 1..=4 {
        let mut mix = decode_madp_pcm(&fs::read(
            bgm.join(format!("event/se/wav/{tag}_0{count}_se.mca")),
        )?)?;
        ensure!(
            mix.channels == 2
                && [&music, &phase]
                    .iter()
                    .all(|pcm| pcm.channels == 2 && pcm.sample_rate == mix.sample_rate),
            "incompatible clocks in {tag}"
        );
        let sample = |t: u32| ((t as usize * mix.sample_rate as usize + 30) / 60) * 2;
        let length = sample(scene.duration);
        let mut combined = vec![0i32; length];
        for (t, pcm) in [(entry, &music), (se, &mix), (battle, &phase)] {
            ensure!(t < scene.duration, "invalid stream trigger in {tag}");
            for (out, &v) in combined[sample(t)..].iter_mut().zip(&pcm.samples) {
                *out += i32::from(v);
            }
        }
        // One gain for the whole stream preserves the relative levels.
        let peak = combined
            .iter()
            .map(|v| v.abs())
            .max()
            .unwrap_or(0)
            .max(32767);
        mix.samples = combined
            .into_iter()
            .map(|v| (i64::from(v) * 32767 / i64::from(peak)) as i16)
            .collect();
        mix.sample_count = (length / 2).try_into()?;
        let (wave, meta) = opus::encode_switch_opus(&mix)?;
        let base = if count == 1 {
            tag.to_owned()
        } else {
            format!("{tag}_{count}")
        };
        fs::write(path.join(format!("wav/{base}.opus")), wave)?;
        tracks.push((
            99 + count,
            format!(r"sound\bgm\event\quest\wav\{base}"),
            meta,
        ));
    }
    let rows: Vec<_> = tracks
        .iter()
        .map(|(id, path, meta)| (*id, path.as_str(), *meta))
        .collect();
    let tmpl = fs::read(
        ctx.romfs
            .join("nativeNX/sound/bgm/event/quest/event_quest.stqr"),
    )?;
    let bank = opus::event_stqr(&tmpl, &rows)?;
    fs::write(path.join(format!("{tag}.stqr")), &bank)?;
    Ok(())
}

/// Nine GU voices omit the last two calls of the first event. Look
/// up the deficit on the local GU bank before adding its 4U equivalent.
pub(super) fn voices(
    ctx: &SceneBuilder<'_>,
    bindings: &mut String,
    assets: &mut Vec<Asset>,
) -> Result<()> {
    use std::fmt::Write;
    writeln!(
        bindings,
        "pub const INTRO_VOICES: &[mhgu_sdk::quest::intro::VoiceBank] = &["
    )?;
    for gender in ["f", "m"] {
        // The two games have matching normal slots 01..20. GU's special
        // voice slots 51..54 have their own complete banks.
        for id in 1..=20 {
            let name = format!("{gender}{id:02}");
            let original = format!(r"sound\se\pl\vo\{name}\snd_pl_vo_{name}");
            let path = format!("nativeNX/arc/player/com/{gender}/vo/{id:02}.arc");
            let raw = fs::read(ctx.romfs.join(path))?;
            let request = arc::entries(&raw)?
                .into_iter()
                .find(|e| e.kind == sound::GU_SRQR_KIND && e.name == original)
                .context("missing GU voice request")?
                .unpack()?;
            ensure!(
                request.starts_with(b"SRQR\x05\0\0\0") && request.len() >= 52,
                "bad GU voice bank"
            );
            let count = u32::from_le_bytes(request[8..12].try_into()?) as usize;
            let rows = request
                .get(52..52 + 132 * count)
                .context("short GU voice bank")?;
            if [140, 150, 220, 230].iter().all(|id| {
                rows.chunks_exact(132)
                    .any(|r| u16::from_le_bytes([r[0], r[1]]) == *id)
            }) {
                continue;
            }
            let archive = m4::read_arc(
                &ctx.dat
                    .join(format!("data/pl_{gender}_vo{:03}.arc", id - 1)),
            )?;
            let source = m4::find_asset(&archive, &original, sound::MH4U_SREQ_KIND)?;
            let scene = format!(r"sound\se\event\d0801\vo_{name}");
            assets.extend(ctx.sound_bank(&archive, source, &scene)?);
            writeln!(
                bindings,
                "    mhgu_sdk::quest::intro::VoiceBank {{ original: c{original:?}, scene: c{scene:?} }},"
            )?;
        }
    }
    writeln!(bindings, "];")?;
    Ok(())
}
