//! MH4U STRQ battle tracks, `SNDB v11` -> GU `SBKR v4`, `SREQ v8` -> GU `SRQR v5`, and `MSS 0x20120123` -> GU `MSS 0x20131015`.
use crate::{u16_le, u32_le};
use anyhow::{Context, Result, ensure};

pub const MH4U_SNDB_KIND: u32 = 0x14b5_c8e6;
pub const MH4U_SREQ_KIND: u32 = 0x2618_de3f;
pub const MH4U_MSS_KIND: u32 = 0x6e17_1a6e;
pub const MH4U_MADP_KIND: u32 = 0x6719_5a2e;

pub const GU_SBKR_KIND: u32 = 0x15d7_82fb;
pub const GU_SRQR_KIND: u32 = 0x1bcc_4966;
pub const GU_MSS_KIND: u32 = 0x10eb_e843;
pub const GU_ADPCM_KIND: u32 = 0x79c4_7b59;

/// Offset added to MH4U sound request IDs when converting to GU `SRQR`/`MSS`.
///
/// Avoids GU `0x4F1974`'s 89-byte material-remap table lookup (`0x162BAA0[base_species_id]`)
/// for `request_id <= 30` on extended species IDs (`>= 89`).
pub const GU_CUSTOM_CUE_OFFSET: u16 = 4096;

/// Convert MH4U `SNDB v11` into GU `SBKR v4`, rewriting wave paths via `rewrite_wave`.
///
/// Returns `(sbkr_bytes, unique_original_wave_paths)` in order of appearance.
pub fn sndb_to_gu_sbkr(
    data: &[u8],
    mut rewrite_wave: impl FnMut(&str) -> String,
) -> Result<(Vec<u8>, Vec<String>)> {
    ensure!(
        data.len() >= 20 && &data[..4] == b"SNDB" && u32_le(data, 4)? == 11,
        "expected MH4U SNDB v11 header"
    );
    let group_count = u32_le(data, 8)? as usize;
    let wave_count = u32_le(data, 12)? as usize;
    let mix_count = u32_le(data, 16)? as usize;

    let groups_end = 20 + group_count * 12;
    ensure!(groups_end <= data.len(), "truncated SNDB group table");

    let mut out = Vec::with_capacity(data.len() + 64);
    out.extend_from_slice(b"SBKR");
    out.extend_from_slice(&4u32.to_le_bytes());
    out.extend_from_slice(&(group_count as u32).to_le_bytes());
    out.extend_from_slice(&(wave_count as u32).to_le_bytes());
    out.extend_from_slice(&(mix_count as u32).to_le_bytes());

    // Group rows (12B): migrate 4-bit mix index from flags[27..31] into +8[24..28]
    // and non-repeat flag bit 31 into bit 27 (verified against 4U CDAA54 / GU 876AB0).
    for g in 0..group_count {
        let off = 20 + g * 12;
        let flags = u32_le(data, off)?;
        let first_wave = u32_le(data, off + 4)?;
        let weight_word = u32_le(data, off + 8)?;
        let mix = (flags >> 27) & 0xF;
        let new_flags = (flags & 0x07ff_ffff) | ((flags >> 4) & 0x0800_0000);
        let new_weight_mix = (weight_word & 0x00ff_ffff) | (mix << 24);
        out.extend_from_slice(&new_flags.to_le_bytes());
        out.extend_from_slice(&first_wave.to_le_bytes());
        out.extend_from_slice(&new_weight_mix.to_le_bytes());
    }

    // Wave rows: NUL-terminated path + 80B voice parameters.
    let mut pos = groups_end;
    let mut unique_waves: Vec<String> = Vec::new();
    for w in 0..wave_count {
        let nul = data[pos..]
            .iter()
            .position(|&b| b == 0)
            .ok_or_else(|| anyhow::anyhow!("unterminated wave path {w} in SNDB"))?;
        let orig_path = std::str::from_utf8(&data[pos..pos + nul])?;
        if !orig_path.is_empty() && !unique_waves.iter().any(|p| p == orig_path) {
            unique_waves.push(orig_path.to_owned());
        }
        let rewritten = if orig_path.is_empty() {
            String::new()
        } else {
            rewrite_wave(orig_path)
        };
        let rec_start = pos + nul + 1;
        ensure!(rec_start + 80 <= data.len(), "truncated SNDB wave row {w}");
        let src = &data[rec_start..rec_start + 80];

        out.extend_from_slice(rewritten.as_bytes());
        out.push(0);

        let mut dst = [0u8; 80];
        let src_hash = u32_le(src, 0)?;
        let dst_hash = if src_hash == MH4U_MADP_KIND {
            GU_ADPCM_KIND
        } else {
            src_hash
        };
        dst[0..4].copy_from_slice(&dst_hash.to_le_bytes());
        dst[4..6].copy_from_slice(&src[4..6]);
        dst[6] = 0; // GU clears 4U's byte-6 flag (0x08 -> 0x00)
        dst[7..16].copy_from_slice(&src[7..16]);
        dst[16..72].copy_from_slice(&src[20..76]);
        // dst[72..75] = 0
        dst[75..79].copy_from_slice(&src[16..20]);
        // dst[79] = 0
        out.extend_from_slice(&dst);

        pos = rec_start + 80;
    }

    let mix_bytes = mix_count * 8;
    ensure!(
        pos + mix_bytes == data.len(),
        "SNDB trailing mix size mismatch: pos={pos}, mix_bytes={mix_bytes}, len={}",
        data.len()
    );
    out.extend_from_slice(&data[pos..]);
    Ok((out, unique_waves))
}

/// Convert MH4U `SREQ v8` (92B rows) into GU `SRQR v5` (132B rows), applying `cue_offset`
/// to every request ID and pointing the bank table to `sbkr_path`.
pub fn sreq_to_gu_srqr(data: &[u8], sbkr_path: &str, cue_offset: u16) -> Result<Vec<u8>> {
    ensure!(
        data.len() >= 16 && &data[..4] == b"SREQ" && u32_le(data, 4)? == 8,
        "expected MH4U SREQ v8 header"
    );
    let count = u32_le(data, 8)? as usize;
    let tbl_off = u32_le(data, 12)? as usize;
    ensure!(
        tbl_off == 16 + count * 92 && tbl_off <= data.len(),
        "unexpected SREQ table offset {tbl_off} for {count} rows"
    );

    let bank_tbl_off = 52 + count * 132;
    let mut out = vec![0u8; 52];
    out[0..4].copy_from_slice(b"SRQR");
    out[4..8].copy_from_slice(&5u32.to_le_bytes());
    out[8..12].copy_from_slice(&(count as u32).to_le_bytes());
    out[28..32].copy_from_slice(&0x0291_df77u32.to_le_bytes());
    out[32..36].copy_from_slice(&(bank_tbl_off as u32).to_le_bytes());

    for i in 0..count {
        let src = &data[16 + i * 92..16 + (i + 1) * 92];
        let orig_id = u16_le(src, 0)?;
        let new_id = orig_id
            .checked_add(cue_offset)
            .ok_or_else(|| anyhow::anyhow!("SREQ cue {orig_id} + {cue_offset} overflows u16"))?;

        let mut dst = [0u8; 132];
        dst[0..34].copy_from_slice(&src[0..34]);
        dst[0..2].copy_from_slice(&new_id.to_le_bytes());
        // [34..36] cleared to 0 across all retail GU SRQRs.
        dst[36..84].copy_from_slice(&src[36..84]);
        // [84..88] bank index = 0 (single bank in bank table).
        // [88..96] cleared (runtime SBKR pointer populated by GU B67AE4).
        dst[96..100].copy_from_slice(&(-96.0f32).to_le_bytes());
        dst[100..104].copy_from_slice(&(-1i32).to_le_bytes());
        dst[104..108].copy_from_slice(&100u32.to_le_bytes());
        if orig_id == 199 {
            dst[108..112].copy_from_slice(&(-1i32).to_le_bytes());
        }
        dst[124..128].copy_from_slice(&(-1i32).to_le_bytes());
        out.extend_from_slice(&dst);
    }

    ensure!(out.len() == bank_tbl_off);
    let path_off = (bank_tbl_off + 4) as u32;
    out.extend_from_slice(&path_off.to_le_bytes());
    out.extend_from_slice(sbkr_path.as_bytes());
    out.push(0);
    while out.len() % 16 != 0 {
        out.push(0);
    }
    let end = out.len() as u32;
    for off in [36, 40, 44, 48] {
        out[off..off + 4].copy_from_slice(&end.to_le_bytes());
    }
    Ok(out)
}

/// Convert MH4U `MSS 0x20120123` into GU `MSS 0x20131015`, shifting all `0x63` sound
/// command request IDs by `cue_offset` while keeping all frames, bones, flags, and control
/// commands byte-for-byte intact.
pub fn mss_to_gu_mss(data: &[u8], cue_offset: u16) -> Result<Vec<u8>> {
    transcode_mss(data, Some(cue_offset), false)
}

/// Preserve the event-only 0x68 (equipment) and 0x83 (actor request)
/// instructions. Player requests use GU's existing voice bank; only
/// requests to a converted actor bank move into the custom cue range.
pub fn event_mss(data: &[u8], actor_offset: Option<u16>) -> Result<Vec<u8>> {
    transcode_mss(data, actor_offset, true)
}

fn transcode_mss(data: &[u8], offset: Option<u16>, event: bool) -> Result<Vec<u8>> {
    ensure!(
        data.len() >= 1040 && &data[..4] == b"MSS\0" && u32_le(data, 4)? == 0x2012_0123,
        "expected MH4U MSS 0x20120123 header"
    );
    let timeline_count = usize::from(u16_le(data, 8)?);
    ensure!(
        1040 + timeline_count * 8 <= data.len(),
        "truncated MSS timeline directory"
    );
    let mut out = data.to_vec();
    out[4..8].copy_from_slice(&0x2013_1015u32.to_le_bytes());

    if event {
        // GU 4D5E90 treats type 1 as a live large monster (6FF44
        // reads +29664). A uFestActorModel is only 5520 bytes.
        out[11] = if offset.is_some() { 0 } else { 2 };
    }
    let mut matched = 0usize;
    for t in 0..timeline_count {
        let dir = 1040 + t * 8;
        let t_off = u32_le(data, dir + 4)? as usize;
        ensure!(t_off + 16 <= data.len(), "truncated MSS timeline {t}");
        let frame_count = usize::from(u16_le(data, t_off + 4)?);
        if event {
            let motion = u32_le(data, t_off)?;
            // A zero-length slot 0 may precede the bank 15 sequences.
            ensure!(
                motion == u32_le(data, dir)?
                    && ((motion == 0 && frame_count == 0) || (15000..=15255).contains(&motion)),
                "invalid event motion {motion}"
            );
        }
        let special_rel = u32_le(data, t_off + 12)? as usize;

        let mut frame_offs: Vec<usize> = Vec::with_capacity(frame_count + 1);
        for f in 0..frame_count {
            let rel = u32_le(data, t_off + 16 + f * 8 + 4)? as usize;
            frame_offs.push(t_off + rel);
        }
        frame_offs.push(t_off + special_rel);

        for f_abs in frame_offs {
            ensure!(
                f_abs + 4 <= data.len(),
                "truncated MSS frame at 0x{f_abs:x}"
            );
            let cmd_count = usize::from(u16_le(data, f_abs + 2)?);
            ensure!(
                f_abs + 4 + cmd_count * 4 <= data.len(),
                "truncated MSS command offsets at 0x{f_abs:x}"
            );
            for c in 0..cmd_count {
                let c_rel = u32_le(data, f_abs + 4 + c * 4)? as usize;
                let c_abs = f_abs + c_rel;
                ensure!(
                    c_abs + 4 <= data.len(),
                    "truncated MSS command at 0x{c_abs:x}"
                );
                let cmd = u16_le(data, c_abs)?;
                let cue = match (event, cmd) {
                    (false, 0x163) => {
                        ensure!(c_abs + 22 <= out.len(), "truncated MSS 0x63 command");
                        c_abs + 16
                    }
                    (false, _) => continue,
                    (true, 0x168) if offset.is_none() => {
                        ensure!(
                            c_abs + 16 <= out.len() && u16_le(data, c_abs + 2)? == 2,
                            "invalid actor equipment sound"
                        );
                        matched += 1;
                        continue;
                    }
                    (true, 0x183) => {
                        ensure!(
                            c_abs + 28 <= out.len() && u16_le(data, c_abs + 2)? == 4,
                            "invalid actor request"
                        );
                        ensure!(
                            u16_le(data, c_abs + 20)? == u16::from(offset.is_none()),
                            "unexpected event sound bank"
                        );
                        c_abs + 22
                    }
                    _ => anyhow::bail!("unhandled event MSS instruction {cmd:#x}"),
                };
                let req = u16_le(data, cue)?;
                let shifted = req
                    .checked_add(offset.unwrap_or(0))
                    .with_context(|| format!("MSS request {req} overflow"))?;
                out[cue..cue + 2].copy_from_slice(&shifted.to_le_bytes());
                matched += 1;
            }
        }
    }
    ensure!(matched > 0, "no sound commands found in MSS");
    Ok(out)
}

/// Resolve one named battle wave in MH4U's STRQ v34 bank. Track IDs
/// are not wave indices, and a subspecies can share its parent's track.
pub fn battle_wave(data: &[u8], track: u16) -> Result<&str> {
    stream_wave(data, track, "sound\\bgm\\battle\\wav\\")
}

pub fn stream_wave<'a>(data: &'a [u8], track: u16, directory: &str) -> Result<&'a str> {
    ensure!(
        data.len() >= 24 && &data[..4] == b"STRQ" && u32_le(data, 4)? == 34,
        "expected MH4U STRQ v34"
    );
    let waves = u32_le(data, 8)? as usize;
    let tracks = u32_le(data, 12)? as usize;
    let wave_table = u32_le(data, 16)? as usize;
    let track_table = u32_le(data, 20)? as usize;
    ensure!(
        wave_table == 24
            && track_table == wave_table + waves * 36
            && track_table + tracks * 100 <= data.len(),
        "invalid STRQ directory"
    );
    let descriptions = &data[track_table..track_table + tracks * 100];
    let row = descriptions
        .chunks_exact(100)
        .find(|row| row[..4] == u32::from(track).to_le_bytes())
        .context("missing battle track")?;
    let wave = u32_le(row, 92)? as usize;
    ensure!(wave < waves, "invalid STRQ wave index {wave}");
    let offset = u32_le(data, wave_table + wave * 36)? as usize;
    ensure!(
        offset >= track_table + tracks * 100 && offset < data.len(),
        "invalid STRQ name offset"
    );
    let name = std::ffi::CStr::from_bytes_until_nul(&data[offset..])?.to_str()?;
    let base = name
        .strip_prefix(directory)
        .context("unexpected battle wave folder")?;
    ensure!(
        !base.is_empty() && base.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_'),
        "invalid wave name"
    );
    Ok(base)
}
