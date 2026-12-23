//! Mono Switch rSoundSourceADPCM streams.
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

/// Leave 1 dB for DSP quantization overshoot on hot recordings. Keep one
/// gain for the whole cue and leave quieter recordings at their source level.
pub fn reserve_dsp_headroom(pcm: &mut [i16]) {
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
