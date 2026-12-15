//! Decode Android FWSE or MHXR iOS CAFF (Apple IMA4 ADPCM) -> mono i16 PCM -> Switch DSP ADPCM + SBKR v4 + SRQR v5.
//! Author / Credit: knivesphere (Bilibili / B站ID: knivesphere)
use anyhow::{Context, Result, ensure};
use mhgu_resource::arc::Asset;
use std::path::Path;

const REQUEST: u32 = 0x1bcc4966;
const BANK: u32 = 0x15d782fb;
const WAVE: u32 = 0x79c47b59;
const REQUEST_BASE: u16 = 4096;

const IMA_INDEX_TABLE: [i32; 16] = [-1, -1, -1, -1, 2, 4, 6, 8, -1, -1, -1, -1, 2, 4, 6, 8];
const IMA_STEP_TABLE: [i32; 89] = [
    7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66,
    73, 80, 88, 97, 107, 118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449,
    494, 544, 598, 658, 724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066, 2272,
    2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894, 6484, 7132, 7845, 8630, 9493,
    10442, 11487, 12635, 13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086, 29794, 32767,
];

const DSP_FILTERS: [(i32, i32); 8] = [
    (0, 0),
    (2048, 0),
    (3072, -1024),
    (4096, -2048),
    (1536, 0),
    (2560, -768),
    (3584, -1664),
    (1920, -256),
];

/// Decode Apple CAFF (`ima4` mono) into `(sample_rate, pcm)`.
pub fn decode_caff_ima4(data: &[u8]) -> Result<(u32, Vec<i16>)> {
    ensure!(
        data.len() >= 16 && &data[..4] == b"caff",
        "expected CAFF header"
    );
    let mut off = 8;
    let mut rate = 44100u32;
    let mut channels = 1u32;
    let mut audio_bytes: Option<&[u8]> = None;

    while off + 12 <= data.len() {
        let tag = &data[off..off + 4];
        let size = i64::from_be_bytes(data[off + 4..off + 12].try_into()?);
        off += 12;
        let end = if size < 0 {
            data.len()
        } else {
            (off + size as usize).min(data.len())
        };
        let chunk = &data[off..end];
        if tag == b"desc" && chunk.len() >= 32 {
            let sr = f64::from_be_bytes(chunk[0..8].try_into()?);
            if sr > 1000.0 && sr < 192000.0 {
                rate = sr.round() as u32;
            }
            channels = u32::from_be_bytes(chunk[24..28].try_into()?).max(1);
        } else if tag == b"data" && chunk.len() > 4 {
            // CAFF data chunk starts with 4-byte edit_count
            audio_bytes = Some(&chunk[4..]);
        }
        off = end;
    }

    let raw = audio_bytes.context("CAFF missing data chunk")?;
    let mut pcm = Vec::with_capacity((raw.len() / 34) * 64);
    let packet_stride = 34 * (channels as usize);
    for frame in raw.chunks_exact(packet_stride) {
        // Take channel 0 (mono)
        let pkt = &frame[0..34];
        let hdr = u16::from_be_bytes([pkt[0], pkt[1]]);
        let mut pred = ((hdr & 0xFF80) as i16) as i32;
        let mut step_idx = ((hdr & 0x007F) as i32).clamp(0, 88);
        for &byte in &pkt[2..34] {
            for nib in [byte & 0x0F, (byte >> 4) & 0x0F] {
                let step = IMA_STEP_TABLE[step_idx as usize];
                let mut diff = step >> 3;
                if (nib & 1) != 0 {
                    diff += step >> 2;
                }
                if (nib & 2) != 0 {
                    diff += step >> 1;
                }
                if (nib & 4) != 0 {
                    diff += step;
                }
                if (nib & 8) != 0 {
                    pred -= diff;
                } else {
                    pred += diff;
                }
                pred = pred.clamp(-32768, 32767);
                step_idx = (step_idx + IMA_INDEX_TABLE[nib as usize]).clamp(0, 88);
                pcm.push(pred as i16);
            }
        }
    }
    if pcm.is_empty() {
        pcm.resize(64, 0);
    }
    Ok((rate, pcm))
}

/// Leave 1 dB for DSP quantization overshoot on hot recordings. Keep one
/// gain for the whole cue and leave quieter recordings at their source level.
fn reserve_dsp_headroom(pcm: &mut [i16]) {
    const LIMIT: u16 = 29204;
    let peak = pcm.iter().map(|v| v.unsigned_abs()).max().unwrap_or(0);
    if peak > LIMIT {
        let gain = f32::from(LIMIT) / f32::from(peak);
        for sample in pcm {
            *sample = (f32::from(*sample) * gain).round() as i16;
        }
    }
}

/// Encode mono i16 PCM into GU Switch DSP ADPCM (`0x79c47b59`).
pub fn encode_switch_adpcm(pcm: &[i16], rate: u32) -> Vec<u8> {
    let n = pcm.len().max(14);
    let mut out = vec![0u8; 120];
    out[..8].copy_from_slice(&[2, 0, 0, 0, 1, 0, 0, 1]);
    let size = n / 14 * 8
        + if n.is_multiple_of(14) {
            0
        } else {
            1 + (n % 14).div_ceil(2)
        };
    out[8..12].copy_from_slice(&(size as u32).to_le_bytes());
    out[12..16].copy_from_slice(&(n as f32 / rate as f32).to_le_bytes());
    out[16..24].copy_from_slice(&[0xe1, 7, 8, 2, 12, 3, 35, 0]);
    for (i, (a, b)) in DSP_FILTERS.into_iter().enumerate() {
        out[24 + 4 * i..26 + 4 * i].copy_from_slice(&(a as i16).to_le_bytes());
        out[26 + 4 * i..28 + 4 * i].copy_from_slice(&(b as i16).to_le_bytes());
    }
    for (at, val) in [
        (96, n as u32),
        (100, rate),
        (112, (n as u32).saturating_sub(1)),
    ] {
        out[at..at + 4].copy_from_slice(&val.to_le_bytes());
    }
    let mut history = [0i32; 2];
    for block in pcm.chunks(14) {
        let mut best = (i64::MAX, [0u8; 8], history);
        for (pred, (a, b)) in DSP_FILTERS.into_iter().enumerate() {
            let mut h = history;
            let mut peak = 0;
            for &x in block {
                let x = i32::from(x);
                peak = peak.max((x - ((a * h[0] + b * h[1] + 1024) >> 11)).abs());
                h = [x, h[0]];
            }
            let scale = (0u8..=12).find(|s| peak <= 7 << s).unwrap_or(12);
            for exp in scale.saturating_sub(1)..=scale {
                let step = 1 << exp;
                let mut h = history;
                let mut data = [0u8; 8];
                data[0] = (pred as u8) << 4 | exp;
                let mut err = 0i64;
                for (i, &x) in block.iter().enumerate() {
                    let base = (a * h[0] + b * h[1] + 1024) >> 11;
                    let delta = i32::from(x) - base;
                    let q = ((delta + step / 2).div_euclid(step)).clamp(-8, 7);
                    let y = (base + q * step).clamp(-32768, 32767);
                    err += i64::from(i32::from(x) - y).pow(2);
                    data[1 + i / 2] |= (q as u8 & 15) << (4 * (1 - i % 2));
                    h = [y, h[0]];
                }
                if err < best.0 {
                    best = (err, data, h);
                }
            }
        }
        history = best.2;
        out.extend(best.1);
    }
    out.resize(120 + size.next_multiple_of(256), 0);
    out
}

fn put(b: &mut [u8], p: usize, x: usize) {
    b[p..p + 4].copy_from_slice(&(x as u32).to_le_bytes());
}

/// Linearly pitch-shift mono PCM by `pitch_ratio` (`>1.0` = brighter/higher, `<1.0` = deeper/lower).
fn pitch_shift_pcm(pcm: &[i16], pitch_ratio: f32) -> Vec<i16> {
    if (pitch_ratio - 1.0).abs() < 0.005 || pcm.len() < 2 {
        return pcm.to_vec();
    }
    let out_len = ((pcm.len() as f32) / pitch_ratio).round().max(14.0) as usize;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let pos = (i as f32) * pitch_ratio;
        let idx = pos.floor() as usize;
        let frac = pos - (idx as f32);
        let a = f32::from(pcm[idx.min(pcm.len() - 1)]);
        let b = f32::from(pcm[(idx + 1).min(pcm.len() - 1)]);
        out.push((a + (b - a) * frac).round().clamp(-32768.0, 32767.0) as i16);
    }
    out
}

/// MHXR Android rSoundSourceADPCM::decodeMono (0x2716260). The predictor
/// keeps its full precision. NativeVoiceSeAndroid (0x25bfcbc) scales the output.
fn decode_fwse(raw: &[u8]) -> Result<(u32, Vec<i16>)> {
    const INDEX: [i32; 16] = [8, 6, 4, 2, -1, -1, -1, -1, -1, -1, -1, -1, 2, 4, 6, 8];
    ensure!(
        raw.len() >= 32 && raw.starts_with(b"FWSE"),
        "short or invalid FWSE"
    );
    let field = |at: usize| u32::from_le_bytes(raw[at..at + 4].try_into().unwrap());
    ensure!(
        field(4) == 3 && field(16) == 1 && field(28) == 16,
        "expected mono FWSE v3, 16-bit"
    );
    let size = field(8) as usize;
    let start = field(12) as usize;
    let count = field(20) as usize;
    let rate = field(24);
    ensure!((8000..=96000).contains(&rate), "invalid FWSE sample rate");
    // Odd sample counts leave a spare low nibble. tIME and ver. follow the audio.
    ensure!(
        count > 0
            && start >= 32
            && size <= raw.len()
            && size.saturating_sub(start) >= count.div_ceil(2),
        "invalid FWSE sample range"
    );
    let mut pcm = Vec::with_capacity(count);
    let mut predictor = 0i32;
    let mut index = 0i32;
    for code in raw[start..size]
        .iter()
        .flat_map(|b| [b >> 4, b & 15])
        .take(count)
    {
        let delta = (2 * i32::from(code) - 15) * IMA_STEP_TABLE[index as usize];
        predictor = predictor
            .checked_add(delta)
            .context("FWSE predictor overflow")?;
        index = (index + INDEX[code as usize]).clamp(0, 88);
        pcm.push((predictor / 15).clamp(-32768, 32767) as i16);
    }
    Ok((rate, pcm))
}

/// Build Switch sound bank (`ADPCM` waves + `SBKR v4` + `SRQR v5`) from a list of `(sample path, pitch_ratio)`.
/// Cue IDs are `0..entries.len()` (addressed in GU via `4096 + cue`).
pub fn build_bank(entries: &[(&Path, f32)], bank_path: &str, group: u16) -> Result<Vec<Asset>> {
    ensure!(
        !entries.is_empty() && entries.len() < 128,
        "invalid cue count"
    );
    let mut assets = Vec::new();
    let mut wave_paths = Vec::with_capacity(entries.len());

    for (i, &(p, pitch)) in entries.iter().enumerate() {
        let raw = std::fs::read(p).with_context(|| format!("read sample {}", p.display()))?;
        let (rate, pcm_raw) = if raw.starts_with(b"FWSE") {
            decode_fwse(&raw).with_context(|| format!("decode {}", p.display()))?
        } else {
            decode_caff_ima4(&raw)?
        };
        let mut pcm = pitch_shift_pcm(&pcm_raw, pitch);
        reserve_dsp_headroom(&mut pcm);
        let wp = format!(r"{bank_path}\w{i:02}");
        assets.push(Asset {
            name: wp.clone(),
            kind: WAVE,
            data: encode_switch_adpcm(&pcm, rate),
        });
        wave_paths.push(wp);
    }

    // SBKR v4
    let mut sb = b"SBKR\x04\0\0\0".to_vec();
    for n in [1u32, entries.len() as u32, 0] {
        sb.extend(n.to_le_bytes());
    }
    sb.extend(group.to_le_bytes());
    sb.extend([(entries.len() * 2) as u8, 8]);
    sb.extend([0; 8]);
    for (i, wp) in wave_paths.iter().enumerate() {
        sb.extend(wp.bytes());
        sb.push(0);
        let mut row = [0u8; 80];
        row[..4].copy_from_slice(&WAVE.to_le_bytes());
        row[5] = 87;
        row[9] = 115; // gain
        row[10..12].fill(127);
        row[13..15].copy_from_slice(&[0xc1, 0x3f]);
        row[25] = 127;
        row[27] = 127;
        row[28..32].copy_from_slice(&(1f32 / 3.).to_le_bytes());
        row[32..36].copy_from_slice(&(2f32 / 3.).to_le_bytes());
        row[42..44].copy_from_slice(&350u16.to_le_bytes());
        row[52] = 127;
        row[64..66].copy_from_slice(&u16::MAX.to_le_bytes());
        row[67] = 24;
        row[70..72].copy_from_slice(&2000u16.to_le_bytes());
        row[75..78].fill((i + 1) as u8);
        sb.extend(row);
    }
    assets.push(Asset {
        name: bank_path.to_owned(),
        kind: BANK,
        data: sb,
    });

    // SRQR v5
    let mut sr = vec![0u8; 52];
    sr[..8].copy_from_slice(b"SRQR\x05\0\0\0");
    put(&mut sr, 8, entries.len());
    put(&mut sr, 28, 0x0291df77);
    for i in 0..entries.len() {
        let mut row = [0u8; 132];
        row[..2].copy_from_slice(&(REQUEST_BASE + i as u16).to_le_bytes());
        row[2] = (i + 1) as u8;
        row[3] = 127;
        for (index, value) in [
            (8, 1),
            (16, 100),
            (18, 1),
            (20, 100),
            (21, 1),
            (24, 1),
            (104, 100),
        ] {
            row[index] = value;
        }
        row[28..30].fill(255);
        row[30..32].copy_from_slice(&group.to_le_bytes());
        row[32..34].fill(255);
        row[36..40].copy_from_slice(&(-2.1f32).to_le_bytes());
        row[40..44].copy_from_slice(&(-2.1f32).to_le_bytes());
        row[56] = 47;
        row[60] = 47;
        row[96..100].copy_from_slice(&(-96f32).to_le_bytes());
        row[100..104].fill(255);
        row[124..128].fill(255);
        sr.extend(row);
    }
    let table = sr.len();
    put(&mut sr, 32, table);
    sr.extend(((table + 4) as u32).to_le_bytes());
    sr.extend(bank_path.bytes());
    sr.push(0);
    sr.resize(sr.len().next_multiple_of(4), 0);
    let end = sr.len();
    for at in (36..52).step_by(4) {
        put(&mut sr, at, end);
    }
    assets.push(Asset {
        name: bank_path.to_owned(),
        kind: REQUEST,
        data: sr,
    });

    Ok(assets)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fwse(count: usize) -> Vec<u8> {
        let mut raw = b"FWSE".to_vec();
        for field in [3u32, 0, 64, 1, count as u32, 44100, 16] {
            raw.extend(field.to_le_bytes());
        }
        raw.resize(64, 0);
        raw.extend([0x00, 0x08, 0xf4, 0x69, 0x8a, 0x70]);
        raw.extend(b"tIME\x08\0\0\0abcdefghver.\x04\0\0\0\x03\0\0\0");
        let size = raw.len();
        put(&mut raw, 8, size);
        raw
    }

    #[test]
    fn fwse_keeps_predictor_precision_and_skips_padding_and_tags() {
        let expected = [-7, -23, -57, -52, 13, -52, -78, -55, -48, -15, -21, -101];
        for count in [11, 12] {
            let (rate, samples) = decode_fwse(&fwse(count)).unwrap();
            assert_eq!(rate, 44100);
            assert_eq!(samples, expected[..count]);
        }
    }

    #[test]
    fn fwse_rejects_truncated_payload() {
        let mut raw = fwse(11);
        raw.truncate(69);
        put(&mut raw, 8, 69);
        assert!(decode_fwse(&raw).is_err());
    }

    #[test]
    fn dsp_headroom_only_attenuates_loud_cues() {
        let mut pcm = [i16::MIN, 16384, 0];
        reserve_dsp_headroom(&mut pcm);
        assert_eq!(pcm, [-29204, 14602, 0]);
        let mut quiet = [-1024, 1, 42];
        reserve_dsp_headroom(&mut quiet);
        assert_eq!(quiet, [-1024, 1, 42]);
    }

    #[test]
    fn dsp_silent_frame_uses_zero_scale() {
        let wave = encode_switch_adpcm(&[0; 14], 44100);
        assert_eq!(&wave[120..128], &[0; 8]);
    }
}
