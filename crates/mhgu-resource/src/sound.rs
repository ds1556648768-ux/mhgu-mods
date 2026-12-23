//! GU single-bank sound resources. Request identity, voice limits, instrument
//! ranges and wave identity are independent in SRQR v5 / SBKR v4.
mod adpcm;
pub use adpcm::{encode_switch_adpcm, reserve_dsp_headroom};
use crate::{arc::Asset, binary::Fields};
use anyhow::{Context, Result, ensure};
use std::collections::{BTreeMap, BTreeSet};

pub const WAVE: u32 = 0x79c47b59;
pub const BANK: u32 = 0x15d782fb;
pub const REQUEST: u32 = 0x1bcc4966;
pub const PRIVATE_BASE: u16 = 4096;

/// BF3F18 gives ResourceOwner precedence if either side has that scope.
/// Resource matches only another Resource voice in the same SRQR.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Scope {
    ResourceOwner = 0,
    Global = 1,
    Owner = 2,
    Resource = 3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limit {
    pub scope: Scope,
    pub keys: [i16; 3],
    pub priority: u8,
    pub replace_equal: bool,
    /// BF3070 tests the incoming request's limit. Zero skips this count check.
    pub max: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Noop,
    Play {
        program: u16,
        note: u8,
        velocity: u8,
    },
    Stop,
    Kill,
}

pub struct Request {
    pub id: u16,
    pub command: Command,
    pub limit: Limit,
    pub next: Option<u16>,
    /// GU +36..84, including gain, pitch, retrigger delay and routing.
    pub params: [u8; 48],
}

impl Request {
    pub fn new(id: u16, command: Command, limit: Limit) -> Self {
        let mut params = [0; 48];
        params[..4].copy_from_slice(&(-2.1f32).to_le_bytes());
        params[4..8].copy_from_slice(&(-2.1f32).to_le_bytes());
        params[20] = 47;
        params[24] = 47;
        Self {
            id,
            command,
            limit,
            next: None,
            params,
        }
    }

    fn encode(&self) -> [u8; 132] {
        let mut row = [0; 132];
        row[..2].copy_from_slice(&self.id.to_le_bytes());
        row[2] = 255;
        row[3] = 127;
        row[8] = match self.command {
            Command::Noop => 0,
            Command::Play {
                program,
                note,
                velocity,
            } => {
                row[2] = note;
                row[3] = velocity;
                row[30..32].copy_from_slice(&program.to_le_bytes());
                1
            }
            Command::Stop => 2,
            Command::Kill => 3,
        };
        row[12] = self.limit.scope as u8;
        row[14..20].copy_from_slice(self.limit.keys.map(i16::to_le_bytes).as_flattened());
        row[20] = self.limit.priority;
        row[21] = u8::from(self.limit.replace_equal);
        row[24] = self.limit.max;
        row[28..30].copy_from_slice(&self.next.unwrap_or(u16::MAX).to_le_bytes());
        row[32..34].fill(255);
        row[36..84].copy_from_slice(&self.params);
        // Single bank index 0. B67AE4 fills the runtime pointer.
        row[96..100].copy_from_slice(&(-96f32).to_le_bytes());
        row[100..104].fill(255);
        row[104] = 100;
        row[124..128].fill(255);
        row
    }
}

/// The low 16 bits of flags are the program ID, bits 17..26 the range count.
pub struct Program {
    pub flags: u32,
    pub first: u32,
    pub weight_mix: u32,
}

pub struct Zone {
    pub wave: String,
    pub params: [u8; 80],
}

impl Zone {
    pub fn mono(wave: String, note: u8, gain: u8, cents: i16) -> Self {
        let mut range = [0; 80];
        range[..4].copy_from_slice(&WAVE.to_le_bytes());
        range[5] = 87;
        range[9] = gain;
        range[10..12].fill(127);
        range[13..15].copy_from_slice(&[0xc1, 0x3f]);
        range[16..18].copy_from_slice(&cents.to_le_bytes());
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
        Self {
            wave,
            params: range,
        }
    }
}

// BF1ED0 follows signed request IDs. Verify every chain before writing
// the table, including silent commands that have no associated instrument.
fn validate_links(requests: &[Request]) -> Result<()> {
    let links: BTreeMap<_, _> = requests.iter().map(|r| (r.id, r.next)).collect();
    ensure!(links.len() == requests.len(), "duplicate SRQR request");
    let mut checked = BTreeSet::new();
    for (&id, next) in &links {
        // B67CF0 stores max ID + 1 as a u16 and reserves 0xffff for holes.
        ensure!(
            (PRIVATE_BASE..u16::MAX).contains(&id),
            "invalid private SRQR request {id}"
        );
        if next.is_none() {
            continue;
        }
        let mut path = BTreeSet::new();
        let mut current = id;
        while !checked.contains(&current) {
            ensure!(path.insert(current), "cyclic SRQR link at {current}");
            let Some(next) = *links
                .get(&current)
                .with_context(|| format!("missing SRQR request {current}"))?
            else {
                break;
            };
            ensure!(next <= i16::MAX as u16, "invalid SRQR link {next}");
            current = next;
        }
        checked.extend(path);
    }
    Ok(())
}

/// Emit the bank before its request table. The caller places the referenced
/// ADPCM waves before both assets and supplies final GU IDs, including links.
pub fn private_bank(
    path: &str,
    programs: &[Program],
    zones: &[Zone],
    mixes: &[[u8; 8]],
    requests: &[Request],
) -> Result<[Asset; 2]> {
    ensure!(
        (1..64).contains(&path.len()) && !path.contains('\0'),
        "invalid sound bank path"
    );
    ensure!(!requests.is_empty(), "empty sound request table");
    validate_links(requests)?;
    let mut sb = b"SBKR\x04\0\0\0".to_vec();
    sb.u32(programs.len().try_into()?);
    sb.u32(zones.len().try_into()?);
    sb.u32(mixes.len().try_into()?);
    let mut ranges = BTreeMap::new();
    for p in programs {
        let id = p.flags as u16;
        // BF2474 sign-extends the requested program before 876A10 looks
        // it up against the unsigned program number in the bank.
        ensure!(id <= i16::MAX as u16, "unreachable SBKR program {id}");
        let first = usize::try_from(p.first)?;
        let count = ((p.flags >> 17) & 1023) as usize;
        let slice = zones
            .get(first..)
            .and_then(|z| z.get(..count))
            .with_context(|| format!("invalid SBKR range for program {id}"))?;
        ensure!(
            ranges.insert(id, slice).is_none(),
            "duplicate SBKR program {id}"
        );
        sb.u32(p.flags);
        sb.u32(p.first);
        sb.u32(p.weight_mix);
    }
    for zone in zones {
        ensure!(
            // 87654C passes a 64-byte name buffer to 826C38.
            (1..64).contains(&zone.wave.len())
                && !zone.wave.contains('\0')
                && zone.params[..4] == WAVE.to_le_bytes()
                && zone.params[76] <= zone.params[77],
            "invalid private sound zone {}",
            zone.wave
        );
        sb.extend(zone.wave.bytes());
        sb.push(0);
        sb.extend(zone.params);
    }
    sb.extend_from_slice(mixes.as_flattened());

    let mut sr = vec![0; 52];
    sr[..8].copy_from_slice(b"SRQR\x05\0\0\0");
    sr.patch(8, requests.len().try_into()?);
    sr.patch(28, 0x0291df77);
    for req in requests {
        if let Command::Play { program, note, .. } = req.command {
            let zones = ranges
                .get(&program)
                .with_context(|| format!("missing SBKR program {program}"))?;
            ensure!(
                zones
                    .iter()
                    .any(|z| note == 255 || (z.params[76]..=z.params[77]).contains(&note)),
                "no SBKR zone for request {}, program {program}, note {note}",
                req.id
            );
        }
        sr.extend(req.encode());
    }
    let table = u32::try_from(sr.len())?;
    sr.patch(32, table);
    sr.u32(table + 4);
    sr.extend(path.bytes());
    sr.push(0);
    sr.align(4);
    for at in (36..52).step_by(4) {
        sr.patch(at, sr.len().try_into()?);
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

    fn request(id: u16, command: Command, max: u8) -> Request {
        Request::new(
            id,
            command,
            Limit {
                scope: Scope::Owner,
                keys: [6, 130, -1],
                priority: 55,
                replace_equal: true,
                max,
            },
        )
    }

    #[test]
    fn shared_instrument_and_distinct_limits_with_control_commands() -> Result<()> {
        let play = Command::Play {
            program: 18,
            note: 2,
            velocity: 127,
        };
        let mut requests = [
            request(4096, Command::Stop, 1),
            request(4118, play, 8),
            request(4120, play, 0),
        ];
        requests[1].next = Some(4096);
        requests[2].limit.keys[2] = 30;
        let program = Program {
            flags: 0x0802_0012,
            first: 0,
            weight_mix: 0,
        };
        let [bank, sr] = private_bank(
            "test",
            &[program],
            &[Zone::mono("wave".into(), 2, 99, 0)],
            &[],
            &requests,
        )?;
        assert_eq!((bank.kind, sr.kind), (BANK, REQUEST));
        assert_eq!(bank.data.len(), 32 + 5 + 80);
        let rows = sr.data[52..52 + 3 * 132].as_chunks::<132>().0;
        assert_eq!((rows[0][8], rows[1][8], rows[2][8]), (2, 1, 1));
        assert_eq!(&rows[1][12..22], &[2, 0, 6, 0, 130, 0, 255, 255, 55, 1]);
        assert_eq!(&rows[1][28..32], &[0, 16, 18, 0]);
        assert_eq!((rows[1][24], rows[2][24], rows[2][18]), (8, 0, 30));
        Ok(())
    }

    #[test]
    fn respects_native_index_and_name_limits() -> Result<()> {
        let mut requests = [request(u16::MAX - 1, Command::Stop, 1)];
        let mut zones = [Zone::mono("w".repeat(63), 0, 99, 0)];
        private_bank(&"b".repeat(63), &[], &zones, &[], &requests)?;
        assert!(private_bank(&"b".repeat(64), &[], &zones, &[], &requests).is_err());
        zones[0].wave.push('x');
        assert!(private_bank("test", &[], &zones, &[], &requests).is_err());
        for id in [PRIVATE_BASE - 1, u16::MAX] {
            requests[0].id = id;
            assert!(validate_links(&requests).is_err());
        }
        requests[0].id = PRIVATE_BASE;
        let invalid = Program {
            flags: 0x8000,
            first: 0,
            weight_mix: 0,
        };
        assert!(private_bank("test", &[invalid], &[], &[], &requests).is_err());
        Ok(())
    }

    #[test]
    fn rejects_cycles_and_duplicate_control_ids() {
        let mut chain = [
            request(4096, Command::Stop, 1),
            request(4097, Command::Noop, 0),
        ];
        chain[0].next = Some(4097);
        assert!(validate_links(&chain).is_ok());
        chain[1].next = Some(4096);
        assert!(validate_links(&chain).is_err());
        chain[1].id = 4096;
        chain[0].next = None;
        assert!(validate_links(&chain).is_err());
    }

    #[test]
    fn rejects_broken_programs_and_links() {
        let mut req = request(
            4096,
            Command::Play {
                program: 1,
                note: 2,
                velocity: 127,
            },
            1,
        );
        assert!(private_bank("test", &[], &[], &[], &[req]).is_err());
        req = request(4096, Command::Stop, 1);
        req.next = Some(4097);
        assert!(private_bank("test", &[], &[], &[], &[req]).is_err());
    }
}
