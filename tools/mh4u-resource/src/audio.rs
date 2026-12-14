//! MH4U 3DS audio codecs:
//! - `MADP` v5 mono DSP ADPCM -> lossless GU Switch `0x79C47B59` DSP ADPCM v2 repack
//! - `MCA` (`MADP` v5) stereo interleaved DSP ADPCM -> stereo i16 PCM decoder (with loop points)
use crate::{f32_le, i16_le, u16_le, u32_le};
use anyhow::{Result, ensure};

#[derive(Clone, Debug)]
pub struct MadpHeader {
    pub channels: u16,
    pub interleave: u16,
    pub sample_count: u32,
    pub sample_rate: u32,
    pub loop_start: u32,
    pub loop_end: u32,
    pub data_size: u32,
    pub duration_sec: f32,
    pub seek_count: u32,
    pub data_offset: u32,
    pub coeffs: Vec<[i16; 16]>,
}

pub fn parse_madp_header(data: &[u8]) -> Result<MadpHeader> {
    ensure!(
        data.len() >= 0x60 && &data[..4] == b"MADP",
        "expected MADP header"
    );
    let version = u32_le(data, 4)?;
    ensure!(version == 5, "expected MADP v5, got v{version}");
    let channels = u16_le(data, 8)?;
    let interleave = u16_le(data, 10)?;
    let sample_count = u32_le(data, 12)?;
    let sample_rate = u32_le(data, 16)?;
    let loop_start = u32_le(data, 20)?;
    let loop_end = u32_le(data, 24)?;
    let data_size = u32_le(data, 32)?;
    let duration_sec = f32_le(data, 36)?;
    let seek_count = u32_le(data, 40)?;
    let data_offset = u32_le(data, 44)?;
    ensure!(
        matches!(channels, 1 | 2) && sample_count > 0 && sample_rate > 0,
        "invalid MADP parameters: ch={channels}, samples={sample_count}, rate={sample_rate}"
    );
    let coeff_base = 0x30usize + (seek_count as usize) * 20;
    ensure!(
        coeff_base + usize::from(channels) * 48 <= data_offset as usize
            && (data_offset as usize) <= data.len(),
        "truncated MADP DSP coefficient blocks"
    );
    let mut coeffs = Vec::with_capacity(usize::from(channels));
    for ch in 0..usize::from(channels) {
        let base = coeff_base + ch * 48;
        let mut c = [0i16; 16];
        for (i, slot) in c.iter_mut().enumerate() {
            *slot = i16_le(data, base + i * 2)?;
        }
        coeffs.push(c);
    }
    Ok(MadpHeader {
        channels,
        interleave,
        sample_count,
        sample_rate,
        loop_start,
        loop_end,
        data_size,
        duration_sec,
        seek_count,
        data_offset,
        coeffs,
    })
}

/// Losslessly repack a mono unlooped MH4U `MADP` v5 wave into a GU Switch
/// `rSoundSourceADPCM` (`0x79C47B59`, version 2) binary preserving all 16 DSP
/// coefficients and raw ADPCM frames with zero re-encoding loss.
pub fn madp_to_gu_switch_adpcm(data: &[u8]) -> Result<Vec<u8>> {
    let hdr = parse_madp_header(data)?;
    ensure!(
        hdr.channels == 1,
        "lossless GU ADPCM repack requires mono MADP (got {} channels)",
        hdr.channels
    );
    let n = hdr.sample_count as usize;
    let exact_bytes = (n / 14) * 8
        + if n % 14 == 0 {
            0
        } else {
            1 + (n % 14).div_ceil(2)
        };
    let src_start = hdr.data_offset as usize;
    ensure!(
        src_start + exact_bytes <= data.len(),
        "truncated MADP DSP frames: need {exact_bytes} bytes from 0x{src_start:x}, len={}",
        data.len()
    );

    let padded = exact_bytes.next_multiple_of(256);
    let mut out = vec![0u8; 120 + padded];
    out[0..8].copy_from_slice(&[2, 0, 0, 0, 1, 0, 0, 1]);
    out[8..12].copy_from_slice(&(exact_bytes as u32).to_le_bytes());
    let dur = (n as f32) / (hdr.sample_rate as f32);
    out[12..16].copy_from_slice(&dur.to_le_bytes());
    out[16..24].copy_from_slice(&[0xe1, 0x07, 0x08, 0x02, 0x0c, 0x0c, 0x19, 0x00]);
    for (i, &c) in hdr.coeffs[0].iter().enumerate() {
        out[24 + i * 2..26 + i * 2].copy_from_slice(&c.to_le_bytes());
    }
    out[96..100].copy_from_slice(&hdr.sample_count.to_le_bytes());
    out[100..104].copy_from_slice(&hdr.sample_rate.to_le_bytes());
    out[112..116].copy_from_slice(&(hdr.sample_count.saturating_sub(1)).to_le_bytes());
    out[120..120 + exact_bytes].copy_from_slice(&data[src_start..src_start + exact_bytes]);
    Ok(out)
}

#[derive(Clone, Debug)]
pub struct DecodedPcm {
    pub channels: u16,
    pub sample_rate: u32,
    pub sample_count: u32,
    pub loop_start: u32,
    pub loop_end: u32,
    /// Interleaved i16 PCM samples (`L, R, L, R, ...` for stereo).
    pub samples: Vec<i16>,
}

fn decode_dsp_frame(frame: &[u8; 8], coeffs: &[i16; 16], hist: &mut [i32; 2], out: &mut Vec<i16>, count: usize) {
    let header = frame[0];
    let pred = usize::from((header >> 4) & 0x7);
    let scale = 1i32 << (header & 0xf);
    let c1 = i32::from(coeffs[pred * 2]);
    let c2 = i32::from(coeffs[pred * 2 + 1]);
    for i in 0..count {
        let byte = frame[1 + i / 2];
        let raw = if i % 2 == 0 {
            (byte >> 4) & 0xf
        } else {
            byte & 0xf
        };
        let nibble = if raw >= 8 {
            i32::from(raw) - 16
        } else {
            i32::from(raw)
        };
        let predicted = (c1 * hist[0] + c2 * hist[1] + 1024) >> 11;
        let sample = (predicted + nibble * scale).clamp(-32768, 32767);
        hist[1] = hist[0];
        hist[0] = sample;
        out.push(sample as i16);
    }
}

/// Decode mono or stereo-interleaved MH4U `MADP` v5 / `.mca` DSP ADPCM stream into interleaved i16 PCM.
pub fn decode_madp_pcm(data: &[u8]) -> Result<DecodedPcm> {
    let hdr = parse_madp_header(data)?;
    let ch_count = usize::from(hdr.channels);
    let total_samples = hdr.sample_count as usize;
    let payload = data
        .get(hdr.data_offset as usize..)
        .ok_or_else(|| anyhow::anyhow!("MADP payload offset out of range"))?;

    let mut ch_pcm: Vec<Vec<i16>> = (0..ch_count)
        .map(|_| Vec::with_capacity(total_samples))
        .collect();
    let mut hists = vec![[0i32; 2]; ch_count];

    if ch_count == 1 {
        let mut pos = 0usize;
        let mut rem = total_samples;
        while rem > 0 {
            let take = rem.min(14);
            let mut frame = [0u8; 8];
            let avail = payload.len().saturating_sub(pos).min(8);
            frame[..avail].copy_from_slice(&payload[pos..pos + avail]);
            decode_dsp_frame(&frame, &hdr.coeffs[0], &mut hists[0], &mut ch_pcm[0], take);
            pos += 8;
            rem -= take;
        }
    } else {
        let interleave = usize::from(hdr.interleave).max(8);
        ensure!(
            interleave % 8 == 0,
            "unexpected MCA interleave {interleave}"
        );
        let frames_per_block = interleave / 8;
        let mut block_off = 0usize;
        let mut rem = total_samples;
        while rem > 0 {
            let block_samples = rem.min(frames_per_block * 14);
            // Check if final block uses shortened interleave (standard Nintendo MCA tail).
            let remaining_bytes = payload.len().saturating_sub(block_off);
            let ch_stride = if remaining_bytes >= interleave * ch_count {
                interleave
            } else {
                remaining_bytes / ch_count
            };
            for ch in 0..ch_count {
                let mut pos = block_off + ch * ch_stride;
                let mut ch_rem = block_samples;
                while ch_rem > 0 {
                    let take = ch_rem.min(14);
                    let mut frame = [0u8; 8];
                    let avail = payload.len().saturating_sub(pos).min(8);
                    frame[..avail].copy_from_slice(&payload[pos..pos + avail]);
                    decode_dsp_frame(&frame, &hdr.coeffs[ch], &mut hists[ch], &mut ch_pcm[ch], take);
                    pos += 8;
                    ch_rem -= take;
                }
            }
            block_off += ch_stride * ch_count;
            rem -= block_samples;
        }
    }

    let mut samples = Vec::with_capacity(total_samples * ch_count);
    for i in 0..total_samples {
        for ch in &ch_pcm {
            samples.push(ch[i]);
        }
    }

    Ok(DecodedPcm {
        channels: hdr.channels,
        sample_rate: hdr.sample_rate,
        sample_count: hdr.sample_count,
        loop_start: hdr.loop_start,
        loop_end: hdr.loop_end,
        samples,
    })
}
