//! Bind FZ sound events while allocating GU motion slots, before the ARC is encoded.
mod gs;
use anyhow::{Context, Result, ensure};
use mhfz_resource::sound::{Bank, bank_assets};
use mhgu_resource::arc::Asset;
use std::{collections::BTreeSet, path::Path};

// FZ 825B8108 stores peak in eighths and length in 30 Hz ticks. GU's
// rVibration type 2 owns an HD wave for its full duration (B6D9F8/C098F0).
fn pad_bank(namespace: &str) -> Asset {
    let presets = [(2u32, 10u32), (3, 10), (3, 15)];
    let mut rows = vec![0; presets.len() * 16];
    for (slot, (peak, ticks)) in presets.into_iter().enumerate() {
        let length = (ticks * 200).div_ceil(30);
        let offset = rows.len();
        rows[slot * 16..slot * 16 + 4].copy_from_slice(&((offset as u32) << 8 | 2).to_le_bytes());
        rows.resize(offset + 24, 0);
        // Manager time is converted to the resource base rate. 60 kHz gives
        // integral ticks for each 200 Hz sample and for 30/60/120 Hz updates.
        rows[offset + 20..offset + 24].copy_from_slice(&(length * 300).to_le_bytes());
        for word in [4u32, (200 << 16) | 3, length * 4] {
            rows.extend(word.to_le_bytes());
        }
        let peak = 65535 * peak / 8;
        let decrement = peak / (2 * ticks);
        for i in 0..length {
            let level = peak - decrement * (i * 60 / 200);
            let amp = ((level * 255 + 32767) / 65535) as u8;
            rows.extend([amp, 0x8a, amp, 0xaa]);
        }
    }
    let mut file = b"VIB\0".to_vec();
    file.extend(538313479u32.to_le_bytes());
    file.extend((rows.len() as u32).to_le_bytes());
    file.extend(60000u16.to_le_bytes());
    file.extend((presets.len() as u16).to_le_bytes());
    file.extend(rows);
    Asset {
        name: format!(r"sound\se\pl\{namespace}\feedback"),
        kind: 0x358012e8,
        data: file,
    }
}

pub fn great_sword(dat: &Path) -> Result<(Vec<Asset>, Vec<u8>)> {
    let mut assets = vec![pad_bank("frontier_gs")];
    let (timeline, [_, common, _]) = gs::timeline(dat, 0)?;
    for (name, bank) in [
        ("blade", Bank::player(&dat.join("sound/we00.snd"), 0..35)?),
        (
            "common",
            Bank::player(&dat.join("sound/common01.snd"), common)?,
        ),
        ("iron", gs::iron(dat)?),
    ] {
        let path = format!(r"sound\se\pl\frontier_gs\{name}");
        assets.extend(bank_assets(
            &bank,
            bank.voices.keys().copied().collect(),
            &path,
            1,
            |i| format!(r"{path}\w{i:02}"),
        )?);
    }
    Ok((assets, timeline))
}

pub fn gunlance(dat: &Path) -> Result<(Vec<Asset>, Vec<u8>)> {
    hunter_banks(dat, 9, "frontier_gl", "wi000snd.abn", b"wi010.snd\0")
}

pub fn sword_shield(dat: &Path) -> Result<(Vec<Asset>, Vec<u8>)> {
    hunter_banks(dat, 4, "frontier_sns", "wd000snd.abn", b"wd000.snd\0")
}

pub fn dual_blades(dat: &Path) -> Result<(Vec<Asset>, Vec<u8>)> {
    hunter_banks(dat, 6, "frontier_db", "wh000snd.abn", b"wh006.snd\0")
}

pub fn switch_axe(dat: &Path) -> Result<(Vec<Asset>, Vec<u8>)> {
    hunter_banks(dat, 12, "frontier_sa", "wk000snd.abn", b"wk000.snd\0")
}

pub fn long_sword(dat: &Path) -> Result<(Vec<Asset>, Vec<u8>)> {
    hunter_banks(dat, 7, "frontier_ls", "we000snd.abn", b"we000.snd\0")
}

pub fn tonfa(dat: &Path) -> Result<(Vec<Asset>, Vec<u8>)> {
    // 81845A28, mhfdat[0x724][6007] maps this model to its own sound bank.
    model_voice_banks(
        dat,
        11,
        "frontier_tf",
        "wk007.snd",
        "wi000snd.abn",
        "wi010.snd",
    )
}

pub fn magnet_spike(dat: &Path) -> Result<(Vec<Asset>, Vec<u8>)> {
    model_voice_banks(
        dat,
        13,
        "frontier_ms",
        "wk416.snd",
        "wk000snd.abn",
        "wk400.snd",
    )
}

fn model_voice_banks(
    dat: &Path,
    weapon: usize,
    namespace: &str,
    member: &str,
    trial_archive: &str,
    trial_member: &str,
) -> Result<(Vec<Asset>, Vec<u8>)> {
    let (timeline, [blade, common, model]) = gs::timeline(dat, weapon)?;
    let archive = std::fs::read(dat.join("extend/wk000snd.abn"))?;
    let file = mhfz_resource::pac::mha_member(&archive, member)?;
    let other;
    let trial = if trial_archive == "wk000snd.abn" {
        &archive
    } else {
        other = std::fs::read(dat.join("extend").join(trial_archive))?;
        &other
    };
    let effects =
        |data: &[u8]| Bank::player_bytes(data, model.iter().copied().filter(|&cue| cue < 32));
    let voice = |name: &str| {
        Bank::model_voice(
            &dat.join("sound").join(name),
            file,
            model.iter().copied().filter(|&cue| cue >= 32),
        )
    };
    let mut assets = Vec::new();
    if weapon == 13 {
        assets.push(pad_bank(namespace));
    }
    for (name, bank) in [
        (
            "blade",
            Bank::player(&dat.join(format!("sound/we{weapon:02}.snd")), blade)?,
        ),
        (
            "common",
            Bank::player(&dat.join("sound/common01.snd"), common)?,
        ),
        ("weapon", effects(file)?),
        (
            "trial",
            effects(mhfz_resource::pac::mha_member(trial, trial_member)?)?,
        ),
        ("voice_m", voice("vom00.snd")?),
        ("voice_f", voice("vof00.snd")?),
    ] {
        let path = format!(r"sound\se\pl\{namespace}\{name}");
        assets.extend(bank_assets(
            &bank,
            bank.voices.keys().copied().collect(),
            &path,
            1,
            |i| format!(r"{path}\w{i:02}"),
        )?);
    }
    Ok((assets, timeline))
}

fn hunter_banks(
    dat: &Path,
    id: usize,
    namespace: &str,
    archive: &str,
    model: &[u8],
) -> Result<(Vec<Asset>, Vec<u8>)> {
    let (timeline, [blade, common, weapon]) = gs::timeline(dat, id)?;
    let mut model_bank = gs::model_bank(
        dat,
        archive,
        model,
        weapon.iter().copied().filter(|&id| id < 32),
    )?;
    if id == 9 {
        // wi010 lacks zones for 20/28 and points 3/12/13 to a silent placeholder.
        for (model, cues) in [
            (b"wi037.snd\0", &[20, 28][..]),
            (b"wi011.snd\0", &[3, 12, 13][..]),
        ] {
            let mut alternate = gs::model_bank(dat, archive, model, cues.iter().copied())?;
            for &cue in cues {
                let mut voice = alternate
                    .voices
                    .remove(&cue)
                    .with_context(|| format!("missing gunlance weapon cue {cue}"))?;
                let wave = &alternate.waves[voice.wave];
                ensure!(
                    voice.gain != 0 && wave.pcm.iter().any(|s| s.unsigned_abs() > 256),
                    "silent gunlance weapon cue {cue}"
                );
                voice.wave = model_bank.waves.len();
                model_bank.waves.push(wave.clone());
                model_bank.voices.insert(cue, voice);
            }
        }
    }
    let mut assets = vec![pad_bank(namespace)];
    if id == 9 {
        let bytes = std::fs::read(dat.join("extend").join(archive))?;
        let name = std::ffi::CStr::from_bytes_with_nul(model)?.to_str()?;
        let member = mhfz_resource::pac::mha_member(&bytes, name)?;
        for (name, file) in [("voice_m", "vom00.snd"), ("voice_f", "vof00.snd")] {
            let cues = weapon.iter().copied().filter(|&cue| cue >= 32);
            let bank = Bank::model_voice(&dat.join("sound").join(file), member, cues.clone())?;
            ensure!(
                cues.clone().all(|cue| bank.voices.contains_key(&cue)),
                "missing w09 voice zone"
            );
            let path = format!(r"sound\se\pl\{namespace}\{name}");
            assets.extend(bank_assets(&bank, cues.collect(), &path, 1, |i| {
                format!(r"{path}\w{i:02}")
            })?);
        }
    }

    for (name, bank) in [
        (
            "blade",
            Bank::player(&dat.join(format!("sound/we{id:02}.snd")), blade)?,
        ),
        (
            "common",
            Bank::player(&dat.join("sound/common01.snd"), common)?,
        ),
        ("weapon", model_bank),
    ] {
        if bank.voices.is_empty() {
            continue;
        }
        let path = format!(r"sound\se\pl\{namespace}\{name}");
        assets.extend(bank_assets(
            &bank,
            bank.voices.keys().copied().collect(),
            &path,
            1,
            |i| format!(r"{path}\w{i:02}"),
        )?);
    }
    Ok((assets, timeline))
}
