//! Decode Frontier requests and build private GU sound banks.
mod source;
mod wave;
use anyhow::{Result, ensure};
use mhgu_resource::{arc::Asset, sound};
pub use source::{Bank, MonsterRequests, Voice, Wave};
use std::collections::BTreeSet;

// Outside vanilla request IDs and the 0..30 game-side material remap.
const REQUEST_BASE: u16 = 4096;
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
        assets.push(Asset {
            name: wave_path(i),
            kind: sound::WAVE,
            data: wave::encode(&wave.pcm, wave.rate),
        });
    }
    let voices: Vec<_> = active
        .into_iter()
        .map(|(cue, v)| sound::Voice {
            request: REQUEST_BASE + u16::from(cue),
            wave: wave_path(v.wave),
            gain: v.gain,
            cents: v.cents,
        })
        .collect();
    assets.extend(sound::private_bank(path, group, &voices)?);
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
