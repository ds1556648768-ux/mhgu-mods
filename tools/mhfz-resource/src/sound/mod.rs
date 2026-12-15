//! Decode Frontier requests and build private GU sound banks.
mod source;
mod wave;
use anyhow::{Result, ensure};
use mhgu_resource::arc::Asset;
pub use source::{Bank, MonsterRequests, Voice, Wave};
use std::collections::BTreeSet;

const REQUEST: u32 = 0x1bcc4966;
const BANK: u32 = 0x15d782fb;
const WAVE: u32 = 0x79c47b59;
// Outside vanilla request IDs and the 0..30 game-side material remap.
const REQUEST_BASE: u16 = 4096;
fn put(b: &mut [u8], p: usize, x: usize) {
    b[p..p + 4].copy_from_slice(&(x as u32).to_le_bytes());
}
fn asset(name: impl Into<String>, kind: u32, data: Vec<u8>) -> Asset {
    Asset {
        name: name.into(),
        kind,
        data,
    }
}
pub fn bank_assets(
    bank: &Bank,
    cues: BTreeSet<u8>,
    path: &str,
    group: u16,
    wave_path: impl Fn(usize) -> String,
) -> Result<Vec<Asset>> {
    let active: Vec<_> = cues
        .into_iter()
        .filter_map(|id| bank.voices.get(&id).map(|v| (id, v)))
        .collect();
    let mut assets = vec![];
    for i in active.iter().map(|(_, v)| v.wave).collect::<BTreeSet<_>>() {
        let wave = &bank.waves[i];
        assets.push(asset(
            wave_path(i),
            WAVE,
            wave::encode(&wave.pcm, wave.rate),
        ));
    }
    // SBKR: one note group; an explicit wave range for each active FZ cue.
    ensure!(active.len() < 128, "too many voices in private sound bank");
    let mut sb = b"SBKR\x04\0\0\0".to_vec();
    for n in [1u32, active.len() as u32, 0] {
        sb.extend(n.to_le_bytes());
    }
    sb.extend(group.to_le_bytes());
    sb.extend([(active.len() * 2) as u8, 8]);
    sb.extend([0; 8]); // first wave and mix index
    for (i, (_, v)) in active.iter().enumerate() {
        sb.extend(wave_path(v.wave).bytes());
        sb.push(0);
        let mut row = [0u8; 80]; // one spatial mono voice
        row[..4].copy_from_slice(&WAVE.to_le_bytes());
        row[5] = 87;
        row[9] = v.gain;
        // Neutral GU spatial playback range, also used by common quest waves.
        row[10..12].fill(127);
        row[13..15].copy_from_slice(&[0xc1, 0x3f]);
        row[16..18].copy_from_slice(&v.cents.to_le_bytes());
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
    assets.push(asset(path, BANK, sb));

    // SRQR: one private bank, no auxiliary paths. There are no inherited
    // request IDs; all motion events and the impact cue address FZ waves.
    let mut sr = vec![0; 52];
    sr[..8].copy_from_slice(b"SRQR\x05\0\0\0");
    put(&mut sr, 8, active.len());
    put(&mut sr, 28, 0x0291df77); // GU request format revision
    for (i, (cue, _)) in active.iter().enumerate() {
        let mut row = [0; 132];
        row[..2].copy_from_slice(&(REQUEST_BASE + u16::from(*cue)).to_le_bytes());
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
    sr.extend(path.bytes());
    sr.push(0);
    sr.resize(sr.len().next_multiple_of(4), 0);
    let end = sr.len();
    for at in (36..52).step_by(4) {
        put(&mut sr, at, end);
    }
    assets.push(asset(path, REQUEST, sr));
    Ok(assets)
}
impl MonsterRequests {
    /// Keep the original request numbers as private GU cues (SRQR ID 4096 + cue).
    pub fn assets(&self, snp: &[u8], path: &str, referenced: &BTreeSet<u8>) -> Result<Vec<Asset>> {
        let bank = self.bank(snp, referenced)?;
        ensure!(
            !bank.voices.is_empty(),
            "no playable requests in monster SNP"
        );
        bank_assets(&bank, bank.voices.keys().copied().collect(), path, 1, |i| {
            format!(r"{path}\w{i:02}")
        })
    }
}
