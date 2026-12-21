//! GU wave, bank, cue and motion-call resources for one actor.
use anyhow::{Context, Result};
use mh4u_resource::{
    arc::{self as m4_arc, Asset as ArcAsset},
    audio, sound,
};
use mhgu_resource::arc::Asset as GuAsset;

pub(super) fn convert(
    em_arc: &[ArcAsset],
    request: &ArcAsset,
    tag_name: &str,
    assets: &mut Vec<GuAsset>,
) -> Result<String> {
    let sound_path = format!(r"sound\se\em\{tag_name}\snd_{tag_name}");
    let wave_prefix = format!(r"sound\se\em\{tag_name}\wav");
    bank(
        em_arc,
        request,
        &sound_path,
        &wave_prefix,
        sound::GU_CUSTOM_CUE_OFFSET,
        assets,
    )?;
    if let Some(mss) = em_arc.iter().find(|a| a.kind == sound::MH4U_MSS_KIND) {
        let mss_bytes = sound::mss_to_gu_mss(&mss.data, sound::GU_CUSTOM_CUE_OFFSET)?;
        let mss_path = format!(r"sound\call\em\{tag_name}");
        assets.push(GuAsset {
            name: mss_path,
            kind: sound::GU_MSS_KIND,
            data: mss_bytes,
        });
    }

    Ok(sound_path)
}

pub(super) fn bank(
    em_arc: &[ArcAsset],
    request: &ArcAsset,
    sound_path: &str,
    wave_prefix: &str,
    cue_offset: u16,
    assets: &mut Vec<GuAsset>,
) -> Result<()> {
    let sndb_raw = &m4_arc::find_asset(em_arc, &request.name, sound::MH4U_SNDB_KIND)?.data;
    let sreq_raw = &request.data;
    let (sbkr_bytes, orig_waves) = sound::sndb_to_gu_sbkr(sndb_raw, |w| {
        let leaf = w.rsplit('\\').next().unwrap_or(w);
        format!(r"{wave_prefix}\{leaf}")
    })?;
    for orig_w in &orig_waves {
        let wave_asset = m4_arc::find_asset(em_arc, orig_w, sound::MH4U_MADP_KIND)
            .with_context(|| format!("missing MADP wave {orig_w}"))?;
        let leaf = orig_w.rsplit('\\').next().unwrap_or(orig_w);
        assets.push(GuAsset {
            name: format!(r"{wave_prefix}\{leaf}"),
            kind: sound::GU_ADPCM_KIND,
            data: audio::madp_to_gu_switch_adpcm(&wave_asset.data)?,
        });
    }
    let srqr_bytes = sound::sreq_to_gu_srqr(sreq_raw, sound_path, cue_offset)?;
    assets.push(GuAsset {
        name: sound_path.to_owned(),
        kind: sound::GU_SBKR_KIND,
        data: sbkr_bytes,
    });
    assets.push(GuAsset {
        name: sound_path.to_owned(),
        kind: sound::GU_SRQR_KIND,
        data: srqr_bytes,
    });
    Ok(())
}
