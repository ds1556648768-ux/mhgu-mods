//! Convert MH4U stereo `.mca` DSP ADPCM streams into Switch MHGU Nintendo Opus `.opus`
//! containers (`0x80000001` OpusHeader + `0x80000004` OpusData, 48 kHz CBR 240-byte packets)
//! and update `STQR` v8 stream tables with exact sample counts, loop points, and byte sizes.
use crate::audio::{DecodedPcm, decode_madp_pcm};
use anyhow::{Context, Result, bail, ensure};
use std::{
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

const TARGET_RATE: u32 = 48_000;
const OPUS_PACKET_BYTES: usize = 240;
const SWITCH_FRAME_BYTES: usize = OPUS_PACKET_BYTES + 8;
const SWITCH_PRESKIP: u16 = 120;

#[derive(Clone, Copy, Debug)]
pub struct SwitchOpusMeta {
    pub data_size: u32,
    pub total_samples: u32,
    pub channels: u32,
    pub sample_rate: u32,
    pub loop_start: u32,
    pub loop_end: u32,
}

/// Extract raw Opus packets from an Ogg-Opus byte stream (skipping `OpusHead` & `OpusTags`).
fn extract_ogg_opus_packets(ogg: &[u8]) -> Result<Vec<Vec<u8>>> {
    let mut packets = Vec::new();
    let mut cur_pkt = Vec::new();
    let mut off = 0usize;
    let mut header_packets_skipped = 0usize;

    while off + 27 <= ogg.len() {
        ensure!(&ogg[off..off + 4] == b"OggS", "invalid OggS page at 0x{off:x}");
        let seg_count = usize::from(ogg[off + 26]);
        ensure!(off + 27 + seg_count <= ogg.len(), "truncated Ogg segment table");
        let segs = &ogg[off + 27..off + 27 + seg_count];
        let mut data_off = off + 27 + seg_count;
        for &seg_len in segs {
            let n = usize::from(seg_len);
            ensure!(data_off + n <= ogg.len(), "truncated Ogg segment data");
            cur_pkt.extend_from_slice(&ogg[data_off..data_off + n]);
            data_off += n;
            if seg_len < 255 {
                if header_packets_skipped < 2 {
                    header_packets_skipped += 1;
                } else if !cur_pkt.is_empty() {
                    packets.push(std::mem::take(&mut cur_pkt));
                }
                cur_pkt.clear();
            }
        }
        off = data_off;
    }
    ensure!(!packets.is_empty(), "Ogg-Opus stream produced zero audio packets");
    Ok(packets)
}

fn encode_pcm_to_ogg_opus(pcm: &DecodedPcm) -> Result<Vec<u8>> {
    let mut raw_pcm = Vec::with_capacity(pcm.samples.len() * 2);
    for &s in &pcm.samples {
        raw_pcm.extend_from_slice(&s.to_le_bytes());
    }
    let mut child = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-f",
            "s16le",
            "-ar",
            &pcm.sample_rate.to_string(),
            "-ac",
            &pcm.channels.to_string(),
            "-i",
            "pipe:0",
            "-ar",
            &TARGET_RATE.to_string(),
            "-ac",
            "2",
            "-c:a",
            "libopus",
            "-b:a",
            "96000",
            "-vbr",
            "off",
            "-frame_duration",
            "20",
            "-application",
            "audio",
            "-f",
            "ogg",
            "pipe:1",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("spawn ffmpeg for MCA -> Switch Opus transcoding")?;

    let mut stdin = child.stdin.take().context("missing ffmpeg stdin pipe")?;
    let (write_res, output_res) = std::thread::scope(|s| {
        let writer = s.spawn(move || -> std::io::Result<()> {
            stdin.write_all(&raw_pcm)?;
            drop(stdin);
            Ok(())
        });
        let output = child.wait_with_output();
        (writer.join(), output)
    });
    let output = output_res.context("wait for ffmpeg")?;
    if !output.status.success() {
        bail!(
            "ffmpeg failed ({}): {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
    }
    write_res
        .map_err(|_| anyhow::anyhow!("ffmpeg stdin writer thread panicked"))?
        .context("write PCM to ffmpeg")?;
    Ok(output.stdout)
}

/// Convert an MH4U `.mca` file into a Switch MHGU `.opus` container with rescaled loop points.
pub fn convert_mca_to_switch_opus(mca_bytes: &[u8]) -> Result<(Vec<u8>, SwitchOpusMeta)> {
    let pcm = decode_madp_pcm(mca_bytes)?;
    encode_switch_opus(&pcm)
}

/// Encode a prepared stereo stream, including mixdowns with the source sample clock.
pub fn encode_switch_opus(pcm: &DecodedPcm) -> Result<(Vec<u8>, SwitchOpusMeta)> {
    let ogg = encode_pcm_to_ogg_opus(pcm)?;
    let packets = extract_ogg_opus_packets(&ogg)?;

    let scale = |s: u32| -> u32 {
        (((u64::from(s) * u64::from(TARGET_RATE)) + (u64::from(pcm.sample_rate) / 2))
            / u64::from(pcm.sample_rate)) as u32
    };
    let encoded_total = (packets.len() as u32) * 960;
    let total_samples = scale(pcm.sample_count).min(encoded_total).max(960);
    let loop_start = scale(pcm.loop_start).min(total_samples.saturating_sub(960));
    let loop_end = if pcm.loop_end > pcm.loop_start {
        scale(pcm.loop_end).clamp(loop_start + 960, total_samples)
    } else {
        total_samples
    };

    let data_size = (packets.len() * SWITCH_FRAME_BYTES) as u32;
    let mut out = Vec::with_capacity(0x58 + data_size as usize);

    // Capcom Switch Opus wrapper header (0x30 bytes, matching retail `m16a00d.opus`).
    out.extend_from_slice(&total_samples.to_le_bytes()); // +0x00
    out.extend_from_slice(&2u32.to_le_bytes()); // +0x04 channels
    out.extend_from_slice(&loop_start.to_le_bytes()); // +0x08
    out.extend_from_slice(&loop_end.to_le_bytes()); // +0x0C
    out.extend_from_slice(&(SWITCH_FRAME_BYTES as u32).to_le_bytes()); // +0x10
    out.extend_from_slice(&0u32.to_le_bytes()); // +0x14 seek_count
    out.extend_from_slice(&0u32.to_le_bytes()); // +0x18
    out.extend_from_slice(&0x30u32.to_le_bytes()); // +0x1C OpusHeader offset
    out.extend_from_slice(&0x02c1_7700u32.to_le_bytes()); // +0x20
    out.extend_from_slice(&4u32.to_le_bytes()); // +0x24
    out.extend_from_slice(&[0xe1, 0x07, 0x08, 0x02, 0x0b, 0x3a, 0x37, 0x00]); // +0x28

    // Nintendo OpusHeader chunk (0x20 bytes at 0x30).
    out.extend_from_slice(&0x8000_0001u32.to_le_bytes()); // +0x30 tag
    out.extend_from_slice(&0x18u32.to_le_bytes()); // +0x34 size
    out.push(0); // +0x38 version
    out.push(2); // +0x39 channels
    out.extend_from_slice(&(OPUS_PACKET_BYTES as u16).to_le_bytes()); // +0x3A frame_size (CBR 240)
    out.extend_from_slice(&TARGET_RATE.to_le_bytes()); // +0x3C sample_rate
    out.extend_from_slice(&0x20u32.to_le_bytes()); // +0x40 data_offset relative to 0x30
    out.extend_from_slice(&0u32.to_le_bytes()); // +0x44
    out.extend_from_slice(&0u32.to_le_bytes()); // +0x48
    out.extend_from_slice(&SWITCH_PRESKIP.to_le_bytes()); // +0x4C pre_skip
    out.extend_from_slice(&0u16.to_le_bytes()); // +0x4E

    // Nintendo OpusData chunk header (8 bytes at 0x50).
    out.extend_from_slice(&0x8000_0004u32.to_le_bytes()); // +0x50 tag
    out.extend_from_slice(&data_size.to_le_bytes()); // +0x54 payload size

    for pkt in packets {
        let len = pkt.len().min(OPUS_PACKET_BYTES);
        out.extend_from_slice(&(len as u32).to_be_bytes());
        out.extend_from_slice(&0u32.to_be_bytes());
        out.extend_from_slice(&pkt[..len]);
        if len < OPUS_PACKET_BYTES {
            out.resize(out.len() + (OPUS_PACKET_BYTES - len), 0);
        }
    }

    let meta = SwitchOpusMeta {
        data_size: data_size + 0x58,
        total_samples,
        channels: 2,
        sample_rate: TARGET_RATE,
        loop_start,
        loop_end,
    };
    Ok((out, meta))
}

/// Patch the two 36-byte wave rows in GU `bgm_m{id}d` (`STQR` v8, based on `m16d` template)
/// so their sample counts, loop bounds, and stream sizes match converted `.opus` files.
pub fn patch_stage_stqr_v8(stqr: &mut [u8], waves: &[SwitchOpusMeta; 2]) -> Result<()> {
    ensure!(
        stqr.len() >= 0x80 && &stqr[..4] == b"STQR",
        "expected GU STQR v8 header"
    );
    let wave_count = u32::from_le_bytes(stqr[8..12].try_into()?);
    let wave_off = u32::from_le_bytes(stqr[0x20..0x24].try_into()?) as usize;
    ensure!(
        wave_count == 2 && wave_off + 72 <= stqr.len(),
        "unexpected stage STQR wave table (count={wave_count}, off=0x{wave_off:x})"
    );
    for (i, w) in waves.iter().enumerate() {
        let row = wave_off + i * 36;
        stqr[row + 4..row + 8].copy_from_slice(&w.data_size.to_le_bytes());
        stqr[row + 8..row + 12].copy_from_slice(&w.total_samples.to_le_bytes());
        stqr[row + 12..row + 16].copy_from_slice(&w.channels.to_le_bytes());
        stqr[row + 16..row + 20].copy_from_slice(&w.sample_rate.to_le_bytes());
        stqr[row + 20..row + 24].copy_from_slice(&w.loop_start.to_le_bytes());
        stqr[row + 24..row + 28].copy_from_slice(&w.loop_end.to_le_bytes());
    }
    Ok(())
}

/// Build a standalone GU `STQR v8` battle BGM bank cloned from retail `bgm_bt.stqr`'s
/// looping multi-phase battle track template (`track 58`, type 1, priority 100, fade 1000).
///
/// Each tuple `(track_id, wave_path, meta)` creates one 36B wave row (kind `0x15542770`)
/// and one 140B request row pointing to that wave.
pub fn build_battle_stqr_v8(
    bgm_bt_template: &[u8],
    tracks: &[(u16, &str, SwitchOpusMeta)],
) -> Result<Vec<u8>> {
    stream_bank(bgm_bt_template, 58, tracks, None)
}

/// Prepare a bank of one-shot event tracks sharing GU's native group.
pub fn event_stqr(template: &[u8], tracks: &[(u16, &str, SwitchOpusMeta)]) -> Result<Vec<u8>> {
    // 14D93C -> 4DF678 starts the prepared event through the type-11
    // group request. Without it the wave is queued but never released.
    let mut tracks = tracks.to_vec();
    for (_, _, meta) in &mut tracks {
        meta.loop_start = u32::MAX;
        meta.loop_end = u32::MAX;
    }
    stream_bank(template, 100, &tracks, Some(1000))
}

fn stream_bank(
    bgm_bt_template: &[u8],
    template_id: u16,
    tracks: &[(u16, &str, SwitchOpusMeta)],
    start_request: Option<u16>,
) -> Result<Vec<u8>> {
    ensure!(!tracks.is_empty(), "STQR requires at least one track");
    ensure!(
        bgm_bt_template.len() >= 56
            && &bgm_bt_template[..4] == b"STQR"
            && u32::from_le_bytes(bgm_bt_template[4..8].try_into()?) == 8,
        "expected GU bgm_bt.stqr v8 template"
    );
    let tpl_req_count = u32::from_le_bytes(bgm_bt_template[12..16].try_into()?) as usize;
    let tpl_req_off = u32::from_le_bytes(bgm_bt_template[36..40].try_into()?) as usize;
    ensure!(
        tpl_req_off + tpl_req_count * 140 <= bgm_bt_template.len(),
        "truncated bgm_bt.stqr request table"
    );
    // The requested track supplies type, priority and fade parameters.
    let requests = &bgm_bt_template[tpl_req_off..tpl_req_off + tpl_req_count * 140];
    let find = |id: u16| {
        requests
            .chunks_exact(140)
            .find(|row| row[..2] == id.to_le_bytes())
            .with_context(|| format!("missing STQR request {id}"))
    };
    let tpl_row = find(template_id)?;
    let start = start_request.map(find).transpose()?;
    if let Some(row) = start {
        ensure!(
            row[8..12] == 11u32.to_le_bytes() && row[92..96] == u32::MAX.to_le_bytes(),
            "unexpected STQR start request"
        );
    }

    let n = tracks.len();
    let wave_off = 56usize;
    let req_off = wave_off + n * 36;
    let request_count = n + usize::from(start.is_some());
    let strings_off = req_off + request_count * 140;

    let mut out = vec![0u8; strings_off];
    out[0..4].copy_from_slice(b"STQR");
    out[4..8].copy_from_slice(&8u32.to_le_bytes());
    out[8..12].copy_from_slice(&(n as u32).to_le_bytes()); // wave_count
    out[12..16].copy_from_slice(&(request_count as u32).to_le_bytes());
    // Copy header revision/flags at +16..32 from bgm_bt.stqr (keeping aux counts = 0).
    out[28..32].copy_from_slice(&bgm_bt_template[28..32]);
    out[32..36].copy_from_slice(&(wave_off as u32).to_le_bytes());
    out[36..40].copy_from_slice(&(req_off as u32).to_le_bytes());

    for (i, &(track_id, wave_path, meta)) in tracks.iter().enumerate() {
        let str_pos = out.len() as u32;
        out.extend_from_slice(wave_path.as_bytes());
        out.push(0);

        let w = wave_off + i * 36;
        out[w..w + 4].copy_from_slice(&str_pos.to_le_bytes());
        out[w + 4..w + 8].copy_from_slice(&meta.data_size.to_le_bytes());
        out[w + 8..w + 12].copy_from_slice(&meta.total_samples.to_le_bytes());
        out[w + 12..w + 16].copy_from_slice(&meta.channels.to_le_bytes());
        out[w + 16..w + 20].copy_from_slice(&meta.sample_rate.to_le_bytes());
        out[w + 20..w + 24].copy_from_slice(&meta.loop_start.to_le_bytes());
        out[w + 24..w + 28].copy_from_slice(&meta.loop_end.to_le_bytes());
        out[w + 28..w + 32].copy_from_slice(&0x1554_2770u32.to_le_bytes()); // battle opus kind
        out[w + 32..w + 36].copy_from_slice(&0u32.to_le_bytes());

        let r = req_off + i * 140;
        out[r..r + 140].copy_from_slice(tpl_row);
        out[r..r + 2].copy_from_slice(&track_id.to_le_bytes());
        out[r + 92..r + 96].copy_from_slice(&(i as u32).to_le_bytes()); // wave_index
        out[r + 136..r + 140].fill(0); // runtime wave ptr
    }

    if let Some(start) = start {
        out[req_off + n * 140..strings_off].copy_from_slice(start);
    }
    while out.len() % 16 != 0 {
        out.push(0);
    }
    let end = out.len() as u32;
    for off in [40, 44, 48, 52] {
        out[off..off + 4].copy_from_slice(&end.to_le_bytes());
    }
    Ok(out)
}

pub fn convert_mca_file(src: &Path, dst: &Path) -> Result<SwitchOpusMeta> {
    let raw = std::fs::read(src).with_context(|| format!("read {}", src.display()))?;
    let (opus_bytes, meta) = convert_mca_to_switch_opus(&raw)?;
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(dst, opus_bytes).with_context(|| format!("write {}", dst.display()))?;
    Ok(meta)
}
