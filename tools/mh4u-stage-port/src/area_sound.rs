//! Speartip Crag's positional environment emitters and area cue bank.
use anyhow::{Context, Result, ensure};
use mh4u_resource::{arc as source, audio, sound};
use mhgu_resource::arc::Asset;

const SES_GU: u32 = 0x2543b93e;

fn calls(data: &[u8], old_path: &str, new_path: &str) -> Result<Vec<u8>> {
    ensure!(
        data.len() >= 16 && data.starts_with(b"SES\0\x23\x06\x12\x20"),
        "expected MH4U SES 20120623"
    );
    ensure!(new_path.len() < 64, "area sound path too long");
    let count = u32::from_le_bytes(data[8..12].try_into()?) as usize;
    ensure!(count <= (data.len() - 16) / 8, "truncated SES directory");
    let start = 16 + 8 * count;
    let mut out = data[..start].to_vec();
    out[4..8].copy_from_slice(&0x20160706u32.to_le_bytes());
    for i in 0..count {
        let p = 20 + i * 8;
        let offset = u32::from_le_bytes(data[p..p + 4].try_into()?) as usize;
        ensure!(offset >= start, "invalid SES record {i}");
        let row = data
            .get(offset..)
            .filter(|r| r.len() >= 88)
            .context("truncated SES header")?;
        let n = usize::from(row[5]);
        ensure!(
            matches!(row[4], 1 | 2) && n > 0 && row[6] == 1,
            "unexpected area emitter {i}"
        );
        ensure!(
            row[24..88].split(|x| *x == 0).next() == Some(old_path.as_bytes()),
            "unknown SES bank"
        );
        let points = row.get(88..88 + 16 * n).context("truncated SES geometry")?;
        let pos = u32::try_from(out.len())?;
        out[p..p + 4].copy_from_slice(&pos.to_le_bytes());
        out.extend(&row[..12]); // shape, point count, request and radius
        out.extend([0; 4]); // GU's second attenuation pair
        out.extend(&row[12..16]); // original near / far
        out.extend([0; 8]); // runtime resource pointer and reserved word
        out.extend(new_path.as_bytes());
        out.resize(out.len() + 64 - new_path.len(), 0);
        out.extend(points);
    }
    out.resize(out.len().next_multiple_of(16), 0);
    Ok(out)
}

pub(super) fn convert(src: &[source::Asset], map: u8, area: u8) -> Result<Vec<Asset>> {
    let old = format!(r"sound\se\map\m08\m08a{area:02}d\snd_m08a{area:02}d");
    let dir = format!(r"sound\se\map\m{map:02}d\m{map:02}a{area:02}d");
    let new = format!(r"{dir}\snd_m{map:02}a{area:02}d");
    let wave_path = |w: &str| format!(r"{dir}\wav\{}", w.rsplit('\\').next().unwrap_or(w));
    let sndb = source::find_asset(src, &old, sound::MH4U_SNDB_KIND)?;
    let sreq = source::find_asset(src, &old, sound::MH4U_SREQ_KIND)?;
    let ses = source::find_asset(
        src,
        &format!(r"sound\call\map\m08\m08_a{area:02}d"),
        source::SOUND_SES,
    )?;
    let (bank, waves) = sound::sndb_to_gu_sbkr(&sndb.data, &wave_path)?;
    let mut assets = Vec::with_capacity(waves.len() + 3);
    for wave in waves {
        let source = source::find_asset(src, &wave, sound::MH4U_MADP_KIND)?;
        assets.push(Asset {
            name: wave_path(&wave),
            kind: sound::GU_ADPCM_KIND,
            data: audio::madp_to_gu_switch_adpcm(&source.data)?,
        });
    }
    assets.push(Asset {
        name: new.clone(),
        kind: sound::GU_SBKR_KIND,
        data: bank,
    });
    // Area IDs are also referenced by stage objects and hunter damage.
    // Keep the native IDs (including the arena's 35 and 36).
    assets.push(Asset {
        name: new.clone(),
        kind: sound::GU_SRQR_KIND,
        data: sound::sreq_to_gu_srqr(&sreq.data, &new, 0)?,
    });
    assets.push(Asset {
        name: format!(r"sound\call\map\m{map:02}d\m{map:02}a{area:02}d"),
        kind: SES_GU,
        data: calls(&ses.data, &old, &new)?,
    });
    Ok(assets)
}
