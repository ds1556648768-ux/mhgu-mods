//! Frontier 82031336 resolves request -> program key range -> Smpl -> Vagi.
use super::Rule;
use crate::pac;
use anyhow::{Context, Result, ensure};
use lewton::inside_ogg::OggStreamReader;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Cursor,
    path::Path,
};

fn half(b: &[u8], p: usize) -> Result<u16> {
    Ok(u16::from_le_bytes(
        b.get(p..p + 2)
            .context("short FZ sound field")?
            .try_into()?,
    ))
}
fn word(b: &[u8], p: usize) -> Result<usize> {
    Ok(u32::from_le_bytes(
        b.get(p..p + 4)
            .context("short FZ sound field")?
            .try_into()?,
    ) as usize)
}

#[derive(Clone, Copy)]
pub struct Voice {
    pub(super) rule: Rule,
    pub wave: usize,
    pub gain: u8,
    pub cents: i16,
}
#[derive(Clone)]
pub struct Wave {
    pub pcm: Vec<i16>,
    pub rate: u32,
}
pub struct Bank {
    pub voices: BTreeMap<u8, Voice>,
    pub(super) releases: BTreeMap<u8, Rule>,
    pub waves: Vec<Wave>,
}

fn member(file: &[u8], i: usize) -> Result<Vec<u8>> {
    ensure!(file.starts_with(b"MOMO"), "expected FZ sound envelope");
    ensure!(i < word(file, 4)?, "missing FZ sound member {i}");
    let start = word(file, 8 + 8 * i)?;
    let size = word(file, 12 + 8 * i)?;
    pac::decode(
        file.get(start..start + size)
            .context("truncated FZ sound member")?
            .to_vec(),
    )
}

// A monster SNP has one instrument in a sparse Prog directory. The last
// index is a bound, not necessarily the instrument to play.
fn monster_program(head: &[u8], prog: usize) -> Result<u8> {
    let last = word(head, prog + 8)?;
    ensure!(
        last <= u8::MAX as usize,
        "invalid monster program directory"
    );
    let start = prog + 16;
    let end = start + 4 * (last + 1);
    let entries = head
        .get(start..end)
        .context("short monster program directory")?;
    let mut program = None;
    for (i, entry) in entries.as_chunks::<4>().0.iter().enumerate() {
        let offset = u32::from_le_bytes(*entry);
        if offset == u32::MAX {
            continue;
        }
        let pos = prog + offset as usize;
        ensure!(
            pos >= end && pos + 8 <= head.len(),
            "invalid monster program offset"
        );
        ensure!(program.is_none(), "ambiguous monster SNP programs");
        program = Some(i as u8);
    }
    program.context("empty monster SNP program directory")
}

pub struct MonsterRequests {
    seq: Vec<u8>,
    direct: BTreeSet<u8>,
}

impl MonsterRequests {
    pub fn parse(requests: &[u8]) -> Result<Self> {
        let seq = member(requests, 2)?;
        let count = word(&seq, 12)?;
        ensure!(
            seq.starts_with(b"dbsT") && count > 0 && seq.len() == 16 + 32 * count,
            "invalid monster dbsT request directory"
        );
        // Keep the first em999 request group for direct native calls. Later
        // groups reuse notes at different gains. Preserve their actual IDs
        // when a timeline uses them, without filling the GU bank with aliases.
        let rows = seq[16..].as_chunks::<32>().0;
        let group = rows.iter().take_while(|r| r[8] == rows[0][8]).count();
        let direct = (0..group).map(u8::try_from).collect::<Result<_, _>>()?;
        Ok(Self { seq, direct })
    }

    pub(super) fn bank(&self, file: &[u8], referenced: &BTreeSet<u8>) -> Result<Bank> {
        ensure!(word(file, 4)? == 2, "expected a two-member monster SNP");
        let cues = self.direct.union(referenced).copied();
        Bank::parse(file, &self.seq, cues, Program::Monster)
    }
}

enum Program {
    Request,
    Monster,
}

impl Bank {
    pub fn player(path: &Path, cues: impl IntoIterator<Item = u8>) -> Result<Self> {
        let file = fs::read(path)?;
        Self::player_bytes(&file, cues)
    }
    pub fn player_bytes(file: &[u8], cues: impl IntoIterator<Item = u8>) -> Result<Self> {
        Self::parse(file, &member(file, 2)?, cues, Program::Request)
    }
    /// Model requests 32..47 target the second instrument loaded by 818E058C,
    /// the hunter voice. Preserve the model request's note and gain.
    pub fn model_voice(
        path: &Path,
        model: &[u8],
        cues: impl IntoIterator<Item = u8>,
    ) -> Result<Self> {
        Self::parse(&fs::read(path)?, &member(model, 2)?, cues, Program::Request)
    }
    fn parse(
        file: &[u8],
        seq: &[u8],
        cues: impl IntoIterator<Item = u8>,
        program: Program,
    ) -> Result<Self> {
        let h = member(file, 0)?;
        ensure!(
            h.starts_with(b"Head") && seq.starts_with(b"dbsT"),
            "unexpected FZ sound bank"
        );
        let mut ogg = OggStreamReader::new(Cursor::new(member(file, 1)?))?;
        ensure!(
            ogg.ident_hdr.audio_channels == 1,
            "expected mono Frontier audio"
        );
        let mut pcm = vec![];
        while let Some(packet) = ogg.read_dec_packet_itl()? {
            pcm.extend(packet);
        }
        let prog = word(&h, 20)?;
        let smpl = word(&h, 24)?;
        let vagi = word(&h, 28)?;
        ensure!(
            h.get(prog..prog + 4) == Some(b"Prog")
                && h.get(smpl..smpl + 4) == Some(b"Smpl")
                && h.get(vagi..vagi + 4) == Some(b"Vagi"),
            "missing FZ instrument tables"
        );
        let fixed = match program {
            Program::Request => None,
            Program::Monster => Some(monster_program(&h, prog)?),
        };
        let mut waves = Vec::new();
        for i in 0..=word(&h, vagi + 8)? {
            let p = vagi + 16 + 20 * i;
            let byte = word(&h, p)?;
            let n = word(&h, p + 4)?;
            // 82031336 resolves Vagi, then 82031432 reads the playback
            // rate at +18. The packed Ogg stream can contain mixed rates.
            let rate = u32::from(half(&h, p + 18)?);
            ensure!(
                byte.is_multiple_of(2) && n > 0 && rate != 0,
                "invalid FZ sample slice"
            );
            let slice = pcm
                .get(byte / 2..byte / 2 + n)
                .context("short FZ waveform")?;
            waves.push(Wave {
                pcm: slice.to_vec(),
                rate,
            });
        }
        ensure!(
            seq.len() >= 16
                && (seq.len() - 16).is_multiple_of(32)
                && (seq.len() - 16) / 32 == word(seq, 12)?,
            "invalid dbsT length"
        );
        let mut voices = BTreeMap::new();
        let mut releases = BTreeMap::new();
        for cue in cues {
            let p = 16 + 32 * usize::from(cue);
            let r = seq
                .get(p..)
                .and_then(|tail| tail.first_chunk::<32>())
                .with_context(|| format!("missing FZ sound request {cue}"))?;
            let rule = Rule::parse(r).with_context(|| format!("dbsT request {cue}"))?;
            if fixed.is_none() && r[0] == 2 {
                // A release selects existing voices. There is no instrument to resolve.
                releases.insert(cue, rule);
                continue;
            }
            ensure!(
                r[0] == 1 && (fixed.is_none() || r[6] == 0),
                "unsupported FZ request {cue}"
            );
            let program = usize::from(fixed.unwrap_or(r[6]));
            ensure!(
                program <= word(&h, prog + 8)?,
                "invalid instrument {program}"
            );
            let inst = prog + word(&h, prog + 16 + 4 * program)?;
            let instrument = h.get(inst..inst + 8).context("missing Frontier program")?;
            let note = r[7];
            for i in 0..usize::from(instrument[0]) {
                let p = inst + 8 + 14 * i;
                let zone = h.get(p..p + 14).context("truncated instrument zone")?;
                if !(zone[2]..=zone[3]).contains(&note) {
                    continue;
                }
                let p = smpl + 16 + 12 * usize::from(half(zone, 12)?);
                let sample = h.get(p..p + 12).context("invalid sample index")?;
                let wave = usize::from(half(sample, 10)?);
                ensure!(wave < waves.len(), "invalid waveform");
                let gain = (u32::from(instrument[2]) * u32::from(zone[8]) / 127
                    * u32::from(sample[6])
                    / 127
                    * u32::from(r[12])
                    / 127) as u8;
                let semis = |x: u8| i16::from(x as i8) * 100;
                let cents = semis(instrument[4])
                    + semis(zone[10])
                    + semis(sample[8])
                    + 100 * (i16::from(note) - i16::from(sample[5]))
                    + i16::from(zone[11] as i8)
                    + i16::from(instrument[5] as i8)
                    + i16::from(sample[9] as i8);
                ensure!(
                    voices
                        .insert(
                            cue,
                            Voice {
                                rule,
                                wave,
                                gain,
                                cents
                            }
                        )
                        .is_none(),
                    "layered Frontier voice"
                );
            }
        }
        Ok(Self {
            voices,
            waves,
            releases,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sparse_program_directory_requires_one_valid_instrument() -> Result<()> {
        let mut head = [0; 44];
        head[8..12].copy_from_slice(&2u32.to_le_bytes());
        head[16..28].fill(0xff);
        assert!(monster_program(&head, 0).is_err());
        head[20..24].copy_from_slice(&28u32.to_le_bytes());
        assert_eq!(monster_program(&head, 0)?, 1);
        assert!(monster_program(&head[..35], 0).is_err());
        head[24..28].copy_from_slice(&36u32.to_le_bytes());
        assert!(monster_program(&head, 0).is_err());
        Ok(())
    }

    #[test]
    #[ignore = "requires MHFZ_DAT"]
    fn local_monster_programs_and_sample_rates() -> Result<()> {
        let dir = Path::new(&std::env::var("MHFZ_DAT")?).join("sound");
        let requests = MonsterRequests::parse(&fs::read(dir.join("em999.snd"))?)?;
        assert_eq!(requests.direct, (0..100).collect());
        let mut decoded = 0;
        for entry in fs::read_dir(dir)? {
            let path = entry?.path();
            let name = path.file_name().unwrap().to_string_lossy();
            if !name.starts_with("em") || !name.ends_with(".snp") || path.metadata()?.len() == 0 {
                continue;
            }
            let file = fs::read(&path)?;
            let bank = requests
                .bank(&file, &BTreeSet::new())
                .with_context(|| name.to_string())?;
            assert!(!bank.voices.is_empty(), "{name}");
            if name == "em100_plus.snp" {
                let rates: BTreeSet<_> = bank.waves.iter().map(|wave| wave.rate).collect();
                assert_eq!(rates, BTreeSet::from([44100, 48000]));
            }
            decoded += 1;
        }
        ensure!(decoded > 0, "no monster sound banks");
        eprintln!("Decoded {decoded} monster SNPs");
        Ok(())
    }
}
