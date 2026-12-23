//! Map w15 sound resources and authored motion calls to the port's clip IDs.
use anyhow::{Context, Result, ensure};
use mhgu_resource::{arc::Asset, sound::Command};
use mhxr_resource::sound::{build_bank, weapon_events};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
    fs,
    path::Path,
};

// Compare axe001 and axe_com in both games. Weapon and material hits use
// different GU mixer indices, independent of the request matching keys.
pub(super) fn mixer_route(value: u32) -> Result<u32> {
    match value {
        12 => Ok(16),
        15 => Ok(11),
        u32::MAX => Ok(u32::MAX),
        other => anyhow::bail!("unmapped w15 sound route {other}"),
    }
}

pub(super) fn build(root: &Path, out: &Path) -> Result<Vec<Asset>> {
    let mut assets = Vec::new();
    let mut playable = BTreeSet::new();
    for (source, target, bank, zero) in [
        ("001/snd_wp_acaxe001", "weapon", 1, Command::Noop),
        ("com/snd_wp_acaxe_com", "common", 0, Command::Stop),
    ] {
        let src = format!("sound/se/pl/wp/acaxe/{source}");
        let dst = format!(r"sound\se\pl\xr_ax\{target}");
        let mut converted =
            build_bank(root, &src, &dst, mixer_route).with_context(|| format!("convert {src}"))?;
        ensure!(
            converted.commands.remove(&0) == Some(zero),
            "expected w15 {zero:?} in {src} at request 0"
        );
        for (id, command) in converted.commands {
            ensure!(
                matches!(command, Command::Play { .. }) && id <= 255,
                "unexpected w15 sound command at {bank}/{id}"
            );
            playable.insert((bank, id));
        }
        assets.extend(converted.assets);
    }
    for cue in [5, 8, 12, 13, 14, 15, 16, 17, 18, 20, 21, 22, 23] {
        ensure!(
            playable.contains(&(0, cue)),
            "missing w15 controller cue {cue}"
        );
    }
    let mss = fs::read(root.join("sound/call/pl/pl_wp15.mss")).context("read w15 MSS")?;
    let mut tracks = BTreeMap::<u16, Vec<_>>::new();
    for e in weapon_events(&mss)? {
        ensure!(
            matches!(e.route, 0 | 2) && e.joint >= -1 && playable.contains(&(e.bank, e.request)),
            "unresolved w15 sound {e:?}"
        );
        let clip = match e.motion {
            1000..=1027 => e.motion,
            1028 => continue, // strong dash start is not part of the GU motion bank
            1100..=1143 => e.motion + 300,
            1301..=1302 => e.motion + 150,
            _ => anyhow::bail!("unmapped w15 sound motion {}", e.motion),
        };
        // The two crouches and the second burst have deliberately retimed
        // visual/hit windows in the GU controller. Keep their source requests.
        let frame = match (clip, e.frame, e.bank, e.request) {
            (1414, 48, 0, 6) => 50,
            (1415, 56, 0, 2) => 52,
            (1418, 32, 0, 2) => 30,
            _ => e.frame,
        };
        let bank = if e.bank == 1 { "Weapon" } else { "Common" };
        tracks
            .entry(clip)
            .or_default()
            .push((frame, format!("{bank}({}, {})", e.request, e.joint)));
    }

    // Both borrowed animations below need their original sound tracks.
    for clip in [1403, 1451] {
        ensure!(
            tracks.contains_key(&clip),
            "missing w15 MSS track for clip {clip}"
        );
    }

    // Merge fixed calls with MSS before sorting. Same-frame calls keep their
    // source order. The charge change still depends on the hunter's live timer.
    // 225EE0C -> 2263254, 225FDB4, 22620B4 and 22623E0 respectively.
    for (clip, frame, cue) in [
        (1404, 26, "Shot"),
        (1419, 0, "Common(12, 2)"),
        (1420, 0, "BurstStart"),
        (1420, 24, "BurstTrail"),
        (1420, 48, "BurstTrail"),
        (1420, 99, "BurstTrail"),
        (1420, 106, "BurstFinish"),
        (1422, 20, "Common(20, 2)"),
        (1452, 0, "Common(21, 2)"),
        (1452, 70, "Common(22, 2)"),
        (1452, 140, "Common(23, 2)"),
    ] {
        tracks.entry(clip).or_default().push((frame, cue.into()));
    }
    let mut code = String::from("fn events(clip:u16) -> &'static [Event] { match clip {\n");
    for (clip, mut events) in tracks {
        events.sort_by_key(|e| e.0);
        // Synthetic 1453 uses 1301's swing. 1455 is another entry to 1103.
        let alias = match clip {
            1451 => " | 1453",
            1403 => " | 1455",
            _ => "",
        };
        writeln!(code, "{clip}{alias} => &[")?;
        for (frame, cue) in events {
            writeln!(code, "({frame}, Cue::{cue}),")?;
        }
        writeln!(code, "],")?;
    }
    code.push_str("_ => &[], } }\n");
    fs::write(out.join("sounds.rs"), code)?;
    Ok(assets)
}
