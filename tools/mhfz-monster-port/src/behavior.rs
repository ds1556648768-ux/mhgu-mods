//! Shared FZ selection scripts, Vita action traces and GU EMC encoding.
//! Content callbacks choose the script entries and assemble their own states.
use crate::vita::{Vita, word};
use anyhow::{Context, Result, bail, ensure};
use std::{collections::BTreeMap, path::Path};

mod trace;
pub use trace::{Actor, Completion, TraceRequest, Traces};

pub const ACTION_GROUP: u8 = 3;
pub const FIRST_SLOT: u8 = 128;
pub type Action = (u8, u8);
pub type Band = [u8; 32];

pub struct Rage {
    pub threshold: u16,
    pub ticks: u16,
    pub speed: f32,
    pub attack: f32,
    /// 81699694 indexes from full health to below ten percent.
    pub gains: [f32; 11],
}

pub struct Source<'a> {
    pub vita: &'a Vita<'a>,
    pub(super) elf: &'a Path,
    pub(super) emd: &'a [u8],
    pub(super) species: u8,
    pub(super) rank: Option<usize>,
}

impl<'a> Source<'a> {
    /// 81D93538 may name a different species explicitly, even in a single-species quest.
    pub fn action_row(&self, species: u8, row: usize) -> Result<crate::ActionRow> {
        crate::ActionRow::for_species(self.emd, species, row)
    }

    /// 81699812 / 81699828 use the rank-specific pointer at descriptor +72.
    pub fn rage(&self) -> Result<Rage> {
        let rank = self.rank.context("rage requires a quest rank")?;
        ensure!(rank < 12, "invalid rage rank");
        let directory = word(self.emd, 12)? as usize;
        ensure!(directory != 0, "missing species descriptors");
        let base = word(
            self.emd,
            directory + 192 * usize::from(self.species) + 72 + 4 * rank,
        )? as usize;
        ensure!(base != 0, "missing EMD rage row");
        let row = self
            .emd
            .get(base..base + 60)
            .context("short EMD rage row")?;
        let threshold = i16::from_le_bytes(row[0..2].try_into()?);
        let ticks = i16::from_le_bytes(row[2..4].try_into()?);
        let speed = f32::from_bits(word(row, 4)?);
        let attack = f32::from_bits(word(row, 8)?);
        let gains = core::array::from_fn(|i| {
            let at = 16 + 4 * i;
            f32::from_le_bytes(row[at..at + 4].try_into().unwrap())
        });
        ensure!(
            threshold > 0
                && ticks > 0
                && speed.is_finite()
                && attack.is_finite()
                && gains.iter().all(|g| g.is_finite()),
            "invalid EMD rage parameters"
        );
        Ok(Rage {
            threshold: threshold as u16,
            ticks: ticks as u16,
            speed,
            attack,
            gains,
        })
    }

    /// 81693254 resolves a script through EMD root[9].
    pub fn emd_script(&self, slot: u16) -> Result<Script<'a>> {
        let directory = word(self.emd, 36)? as usize;
        ensure!(directory != 0, "missing EMD script directory");
        let table = self
            .emd
            .get(directory..)
            .context("bad EMD script directory")?;
        let offset = word(table, 4 * usize::from(slot))? as usize;
        ensure!(
            offset != 0 && offset < self.emd.len(),
            "missing EMD script {slot}"
        );
        Ok(Script(&self.emd[offset..]))
    }

    /// 816A4310 uses the map directory for the first 132 species and a
    /// native provider for later species.
    pub fn map_descriptor(&self, map: u8) -> Result<u32> {
        ensure!(
            self.species <= 0x83,
            "species requires a native AI descriptor provider"
        );
        let directory = self.vita.ptr(0x82bb0a80 + 4 * u32::from(map))?;
        word(self.vita.at(directory)?, 4 * usize::from(self.species))
    }

    pub fn distances(&self, count: usize) -> Result<Vec<f32>> {
        ensure!((1..=4).contains(&count), "unsupported FZ distance count");
        let table = self
            .vita
            .at(self.vita.ptr(super::species_tables(self.species))?)?;
        let mut limits = vec![0.; count];
        for (i, value) in limits.iter_mut().enumerate() {
            *value = f32::from_bits(word(table, 4 * i)?);
            ensure!(
                value.is_finite() && *value > 0.,
                "invalid FZ distance threshold"
            );
        }
        ensure!(
            limits.windows(2).all(|p| p[0] < p[1]),
            "unordered FZ distance thresholds"
        );
        Ok(limits)
    }

    /// 82 03 slot refers to the descriptor's action script directory.
    pub fn action_script(&self, descriptor: u32, slot: u8) -> Result<Vec<Step>> {
        let table = word(self.vita.at(descriptor)?, 18 * 4)?;
        let address = word(self.vita.at(table)?, 4 * usize::from(slot))?;
        Script(self.vita.at(address)?)
            .steps()
            .with_context(|| format!("action script {slot} at {address:#x}"))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Request(Action),
    IfDistance(u8),
    IfAngle(u8),
    Else,
    End,
}

/// Control flow shared by script families. Only the actor knows what a
/// callback return value means and which case to use at runtime.
#[derive(Clone, Copy)]
pub enum Control {
    BindTarget,
    Callback { cases: u8, query: u8 },
    Case(u8),
    DefaultCase,
    EndCallback,
    If(Condition),
    Else(Condition),
    EndIf(Condition),
    Return(u8),
}

#[derive(Clone, Copy)]
pub enum Condition {
    Airborne = 0x09,
    Enraged = 0x35,
}

pub struct Script<'a>(pub &'a [u8]);

impl Script<'_> {
    fn take(&mut self) -> Result<u8> {
        let (&byte, tail) = self.0.split_first().context("truncated FZ script")?;
        self.0 = tail;
        Ok(byte)
    }

    pub fn controls(&mut self, expected: &[Control]) -> Result<()> {
        use Control::*;
        for &op in expected {
            match op {
                BindTarget => self.expect(&[0x13])?,
                Callback { cases, query } => self.expect(&[0x79, 0, cases, query])?,
                Case(result) => self.expect(&[0x79, 1, result])?,
                DefaultCase => self.expect(&[0x79, 2])?,
                EndCallback => self.expect(&[0x79, 3])?,
                If(condition) => self.expect(&[condition as u8, 0])?,
                Else(condition) => self.expect(&[condition as u8, 1])?,
                EndIf(condition) => self.expect(&[condition as u8, 2])?,
                Return(kind) => self.expect(&[255, kind])?,
            }
        }
        Ok(())
    }

    fn expect(&mut self, bytes: &[u8]) -> Result<()> {
        self.0 = self.0.strip_prefix(bytes).with_context(|| {
            format!(
                "expected FZ bytes {bytes:02x?}, found {:02x?}",
                &self.0[..self.0.len().min(bytes.len())]
            )
        })?;
        Ok(())
    }

    pub fn action(&mut self) -> Result<Action> {
        self.expect(&[5])?;
        let id = (self.take()?, self.take()?);
        self.expect(&[0])?;
        Ok(id)
    }

    /// Read an 80 weighted selector covering 32 draws.
    pub fn weights(&mut self) -> Result<Band> {
        self.expect(&[0x80, 0])?;
        let count = self.take()?;
        let mut buckets = [0; 32];
        let mut start = 0;
        for case in 1..=count {
            self.expect(&[0x80, case])?;
            let end = start + usize::from(self.take()?);
            self.expect(&[0x82, 3])?;
            let slot = self.take()?;
            buckets
                .get_mut(start..end)
                .context("invalid FZ weight")?
                .fill(slot);
            start = end;
        }
        ensure!(start == buckets.len(), "incomplete FZ weight band");
        self.expect(&[0x80, 255])?;
        Ok(buckets)
    }

    /// Read an 83 distance selector. Each 80 block covers exactly 32 draws.
    pub fn bands(&mut self) -> Result<Vec<Band>> {
        self.expect(&[0x83, 0])?;
        let thresholds = self.take()?;
        ensure!(
            (1..=4).contains(&thresholds),
            "unsupported FZ distance band count"
        );
        let mut bands = Vec::new();
        for band in 1..=thresholds + 1 {
            self.expect(&[0x83, band])?;
            bands.push(self.weights()?);
        }
        self.expect(&[0x83, 255])?;
        Ok(bands)
    }

    fn steps(&mut self) -> Result<Vec<Step>> {
        let mut out = Vec::new();
        let mut branch = None;
        loop {
            match self
                .0
                .first()
                .copied()
                .context("unterminated FZ action script")?
            {
                5 => out.push(Step::Request(self.action()?)),
                op @ (0x14 | 0x22) => {
                    self.take()?;
                    match self.take()? {
                        0 if branch.is_none() => {
                            branch = Some((op, false));
                            let n = self.take()?;
                            out.push(if op == 0x14 {
                                Step::IfAngle(n)
                            } else {
                                Step::IfDistance(n)
                            });
                        }
                        1 if branch == Some((op, false)) => {
                            branch = Some((op, true));
                            out.push(Step::Else);
                        }
                        2 if branch.is_some_and(|(start, _)| start == op) => {
                            branch = None;
                            out.push(Step::End);
                        }
                        case => bail!("invalid FZ conditional {op:02x} case {case}"),
                    }
                }
                255 => {
                    self.expect(&[255, 2])?;
                    ensure!(
                        branch.is_none() && !out.is_empty(),
                        "unfinished or empty FZ action script"
                    );
                    return Ok(out);
                }
                op => bail!("unmapped FZ leaf opcode {op:02x}"),
            }
        }
    }
}

#[derive(Default)]
pub struct Program {
    pub states: Vec<Vec<u8>>,
    pub macros: Vec<Vec<u8>>,
    pub motions: Vec<Binding>,
    pub bindings: String,
}

pub type Motion = (u16, u32, u8, u8);
#[derive(Clone, PartialEq, Eq)]
pub struct Binding {
    pub motion: Motion,
    pub source: Option<Action>,
    pub handoff: u32,
}

pub fn action_slot(index: usize) -> Result<u8> {
    FIRST_SLOT
        .checked_add(u8::try_from(index)?)
        .context("private action slots exhausted")
}

impl Program {
    pub(super) fn validate_motions(&self, clips: &crate::motion::Clips) -> Result<()> {
        for action in &self.motions {
            let (clip, start, _, _) = action.motion;
            let frames = clips
                .get(&usize::from(clip))
                .with_context(|| {
                    format!(
                        "FZ handler {:?} requested missing LMT slot {clip}",
                        action.source
                    )
                })?
                .frames;
            ensure!(start < frames, "start frame outside clip {clip}");
            ensure!(action.handoff < frames, "continuation outside clip {clip}");
        }
        Ok(())
    }

    pub(super) fn encode(&self) -> Result<Vec<u8>> {
        fn write(data: &mut [u8], off: usize, n: usize) -> Result<()> {
            data[off..off + 4].copy_from_slice(&u32::try_from(n)?.to_le_bytes());
            Ok(())
        }
        ensure!(
            !self.states.is_empty() && self.states.len() <= 256 && self.macros.len() <= 256,
            "invalid GU command directory"
        );
        let mut data = vec![0; 16 + 21 * 16];
        data[..8].copy_from_slice(b"EMC\0\x04\x08\x12\x20");
        write(&mut data, 8, 21)?;
        for i in 0..21 {
            let group: &[Vec<u8>] = match i {
                0 => &self.states,
                1 => &self.macros,
                _ => &[],
            };
            let table = data.len();
            write(&mut data, 16 + i * 16, group.len())?;
            write(&mut data, 20 + i * 16, table)?;
            data.resize(table + 16 * group.len(), 0);
            for (j, script) in group.iter().enumerate() {
                let start = data.len();
                write(&mut data, table + j * 16, script.len())?;
                write(&mut data, table + j * 16 + 4, start)?;
                data.extend(script);
                data.resize(data.len().next_multiple_of(16), 0);
            }
        }
        Ok(data)
    }
}

// GU 85814 takes a fresh u16 modulo 100. Residues 0..35 have 656
// preimages apiece, residues 36..99 have 655. Divide each uniform range
// independently. At the root the four leftover residues each select a group
// of eight FZ buckets. The only further splits are 8 -> 2 -> direct call.
fn weighted_selector(out: &mut Vec<u8>, buckets: &[u8]) {
    if buckets.iter().all(|slot| *slot == buckets[0]) {
        out.extend([0x14, buckets[0]]);
        return;
    }
    out.extend([0x02, 0]);
    for residues in [36, 64] {
        let per_bucket = residues / buckets.len();
        for equal in buckets.chunk_by(|a, b| a == b) {
            out.extend([0x02, 1, (per_bucket * equal.len()) as u8, 0x14, equal[0]]);
        }
        let remainder = residues % buckets.len();
        if let Some(width) = buckets.len().checked_div(remainder) {
            for subset in buckets.chunks_exact(width) {
                out.extend([0x02, 1, 1]);
                weighted_selector(out, subset);
            }
        }
    }
    out.extend([0x02, 255]);
}

/// Lower 816ABB2E's XYZ distance bands to GU 16 and remap macro IDs in
/// first-use order. The caller supplies state transitions around this block.
pub fn emc_selector(limits: &[f32], bands: &[Band]) -> Result<(Vec<u8>, Vec<u8>)> {
    ensure!(
        (2..=5).contains(&bands.len()) && limits.len() + 1 == bands.len(),
        "invalid distance selector"
    );
    let mut body = vec![0x16, 0, 0];
    let mut macros = Vec::new();
    let mut indices = BTreeMap::new();
    for (i, band) in bands.iter().enumerate() {
        if i + 1 < bands.len() {
            let distance = limits[i];
            ensure!(
                distance > 0. && distance <= 25500. && distance % 100. == 0.,
                "unrepresentable FZ distance"
            );
            body.extend([0x16, 1, (distance / 100.) as u8]);
        } else {
            body.extend([0x16, 2]);
        }
        let slots = band.map(|id| {
            *indices.entry(id).or_insert_with(|| {
                let index = macros.len() as u8;
                macros.push(id);
                index
            })
        });
        weighted_selector(&mut body, &slots);
    }
    body.extend([0x16, 255]);
    Ok((body, macros))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bands_consume_only_the_selector_and_reject_bad_weights() {
        let mut bytes = [
            0x83, 0, 1, 0x83, 1, 0x80, 0, 2, 0x80, 1, 0, 0x82, 3, 99, 0x80, 2, 32, 0x82, 3, 8,
            0x80, 255, 0x83, 2, 0x80, 0, 1, 0x80, 1, 32, 0x82, 3, 4, 0x80, 255, 0x83, 255, 0x35, 1,
        ];
        let mut script = Script(&bytes);
        let bands = script.bands().unwrap();
        assert_eq!(bands, [[8; 32], [4; 32]]);
        script
            .controls(&[Control::Else(Condition::Enraged)])
            .unwrap();
        let (emc, slots) = emc_selector(&[900.], &bands).unwrap();
        assert_eq!(slots, [8, 4]);
        assert_eq!(
            emc,
            [0x16, 0, 0, 0x16, 1, 9, 0x14, 0, 0x16, 2, 0x14, 1, 0x16, 255]
        );
        assert!(emc_selector(&[], &bands).is_err());
        for weight in [31, 33, 255] {
            bytes[16] = weight;
            assert!(Script(&bytes).bands().is_err());
        }
    }

    #[test]
    fn action_branches_keep_their_operand_and_validate_their_terminator() {
        let mut bytes = [
            0x14, 0, 45, 5, 2, 12, 0, 0x14, 1, 5, 3, 1, 0, 0x14, 2, 255, 2,
        ];
        let mut expected = [
            Step::IfAngle(45),
            Step::Request((2, 12)),
            Step::Else,
            Step::Request((3, 1)),
            Step::End,
        ];
        assert_eq!(Script(&bytes).steps().unwrap(), expected);
        bytes[13] = 0x22;
        assert!(Script(&bytes).steps().is_err());
        bytes[0] = 0x22;
        bytes[7] = 0x22;
        expected[0] = Step::IfDistance(45);
        assert_eq!(Script(&bytes).steps().unwrap(), expected);
        for end in 0..bytes.len() {
            assert!(Script(&bytes[..end]).steps().is_err());
        }
    }
}
