//! GU private mono sound banks with one SBKR range per SRQR request.
use crate::{arc::Asset, binary::Fields};
use anyhow::{Result, ensure};
use std::collections::BTreeMap;

pub const WAVE: u32 = 0x79c47b59;
const BANK: u32 = 0x15d782fb;
const REQUEST: u32 = 0x1bcc4966;

pub struct Voice {
    pub request: u16,
    pub wave: String,
    pub gain: u8,
    pub cents: i16,
}

/// Emit the bank before its request table. The caller supplies the final GU
/// request IDs and must place the referenced ADPCM waves before both assets.
pub fn private_bank(path: &str, group: u16, voices: &[Voice]) -> Result<[Asset; 2]> {
    ensure!(voices.len() < 128, "too many voices in private sound bank");
    let mut sb = b"SBKR\x04\0\0\0".to_vec();
    sb.u32(1);
    sb.u32(voices.len() as u32);
    sb.u32(0);
    sb.u16(group);
    sb.extend([(voices.len() * 2) as u8, 8]);
    sb.extend([0; 8]);

    let mut sr = vec![0; 52];
    sr[..8].copy_from_slice(b"SRQR\x05\0\0\0");
    sr.patch(8, voices.len() as u32);
    sr.patch(28, 0x0291df77);
    let mut groups = BTreeMap::new();
    for (i, voice) in voices.iter().enumerate() {
        let note = (i + 1) as u8;
        sb.extend(voice.wave.bytes());
        sb.push(0);
        let mut range = [0; 80];
        range[..4].copy_from_slice(&WAVE.to_le_bytes());
        range[5] = 87;
        range[9] = voice.gain;
        range[10..12].fill(127);
        range[13..15].copy_from_slice(&[0xc1, 0x3f]);
        range[16..18].copy_from_slice(&voice.cents.to_le_bytes());
        range[25] = 127;
        range[27] = 127;
        range[28..32].copy_from_slice(&(1f32 / 3.).to_le_bytes());
        range[32..36].copy_from_slice(&(2f32 / 3.).to_le_bytes());
        range[42..44].copy_from_slice(&350u16.to_le_bytes());
        range[52] = 127;
        range[64..66].copy_from_slice(&u16::MAX.to_le_bytes());
        range[67] = 24;
        range[70..72].copy_from_slice(&2000u16.to_le_bytes());
        range[75..78].fill(note);
        sb.extend(range);

        let mut row = [0; 132];
        row[..2].copy_from_slice(&voice.request.to_le_bytes());
        row[2] = note;
        row[3] = 127;
        row[8] = 1;
        // BF3050 / BF3F18 mode 0 limits voices by resource, actor and the
        // three signed keys at +14/+16/+18. Reuse the first note's key for
        // gain aliases only. The SBKR group at +30 selects the instrument.
        row[16] = 100;
        row[18] = *groups.entry((&voice.wave, voice.cents)).or_insert(note);
        row[20] = 100;
        row[21] = 1;
        row[24] = 1;
        row[28..30].fill(255);
        row[30..32].copy_from_slice(&group.to_le_bytes());
        row[32..34].fill(255);
        row[36..40].copy_from_slice(&(-2.1f32).to_le_bytes());
        row[40..44].copy_from_slice(&(-2.1f32).to_le_bytes());
        row[56] = 47;
        row[60] = 47;
        row[96..100].copy_from_slice(&(-96f32).to_le_bytes());
        row[100..104].fill(255);
        row[104] = 100;
        row[124..128].fill(255);
        sr.extend(row);
    }
    let table = sr.len() as u32;
    sr.patch(32, table);
    sr.u32(table + 4);
    sr.extend(path.bytes());
    sr.push(0);
    sr.align(4);
    for at in (36..52).step_by(4) {
        sr.patch(at, sr.len() as u32);
    }
    let asset = |kind, data| Asset {
        name: path.into(),
        kind,
        data,
    };
    Ok([asset(BANK, sb), asset(REQUEST, sr)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_limits_distinguish_waves_and_pitch_but_share_gain_aliases() -> Result<()> {
        let voice = |request, wave: &str, gain, cents| Voice {
            request,
            wave: wave.into(),
            gain,
            cents,
        };
        let voices = [
            voice(4105, "a", 100, 0),
            voice(4145, "b", 90, 0),
            voice(4150, "b", 90, -100),
            voice(4185, "b", 75, 0),
        ];
        let [bank, requests] = private_bank("private", 11, &voices)?;
        assert_eq!((bank.kind, requests.kind), (BANK, REQUEST));
        let table = 52 + 132 * voices.len();
        assert_eq!(&requests.data[table + 4..], b"private\0");
        for (i, voice) in voices.iter().enumerate() {
            let row = &requests.data[52 + 132 * i..];
            let range = &bank.data[32 + 82 * i + 2..];
            assert_eq!(row[..2], voice.request.to_le_bytes());
            assert_eq!(row[2], (i + 1) as u8);
            assert_eq!(range[75..78], [row[2]; 3]);
            assert_eq!(range[9], voice.gain);
            assert_eq!(range[16..18], voice.cents.to_le_bytes());
            assert_eq!(row[12..18], [0, 0, 0, 0, 100, 0]);
            assert_eq!(row[18..22], [[1, 2, 3, 2][i], 0, 100, 1]);
            assert_eq!(row[24], 1);
            assert_eq!(row[30..32], 11u16.to_le_bytes());
        }
        Ok(())
    }
}
