//! Rebuild XR's 64-bit SRQR v2 and SBKR v4 as one GU private bank.
//! Resource paths are taken from the original directory, never filesystem order.
use super::{decode_caff_ima4, decode_fwse, encode_switch_adpcm, reserve_dsp_headroom};
use crate::read::{i16_le, u16_le, u32_le, u64_le};
use anyhow::{Context, Result, bail, ensure};
use mhgu_resource::{
    arc::Asset,
    sound::{self, Command, Limit, PRIVATE_BASE, Program, Request, Scope, Zone},
};
use std::{collections::BTreeMap, fs, path::Path};

fn name_at(data: &[u8], offset: usize) -> Result<(&str, usize)> {
    let string = data
        .get(offset..)
        .context("XR path offset outside sound resource")?;
    let len = string
        .iter()
        .position(|&c| c == 0)
        .context("unterminated XR sound path")?;
    let name = std::str::from_utf8(&string[..len])?;
    ensure!(
        name.split(['/', '\\'])
            .all(|part| !matches!(part, "" | "." | "..") && !part.contains(':')),
        "invalid XR sound path {name}"
    );
    Ok((name, offset + len + 1))
}

fn private_id(id: u16) -> Result<u16> {
    id.checked_add(PRIVATE_BASE)
        .context("XR request exceeds GU ID range")
}

// 250D424: 24-byte header, 112-byte rows, 64-bit bank path offsets. The
// 64-bit pointers at +96 are owned by the source loader, not by the file.
fn requests(data: &[u8], bank: &str, route: impl Fn(u32) -> Result<u32>) -> Result<Vec<Request>> {
    ensure!(data.starts_with(b"SRQR\x02\0\0\0"), "expected XR SRQR v2");
    let count = usize::try_from(u32_le(data, 8)?)?;
    let table = u64_le(data, 16)?;
    ensure!(
        count > 0
            && u32_le(data, 12)? == 0
            && (24..=data.len()).contains(&table)
            && count.checked_mul(112) == Some(table - 24),
        "invalid XR request directory"
    );
    let path = u64_le(data, table)?;
    ensure!(
        path == table + 8 && name_at(data, path)?.0.replace('\\', "/") == bank,
        "XR requests do not reference {bank}"
    );
    data[24..table]
        .as_chunks::<112>()
        .0
        .iter()
        .map(|r| {
            let id = u16_le(r, 0)?;
            let command = match u32_le(r, 8)? {
                0 => Command::Noop,
                1 => Command::Play {
                    program: u16_le(r, 30)?,
                    note: r[2],
                    velocity: r[3],
                },
                2 => Command::Stop,
                3 => Command::Kill,
                op => bail!("unknown XR sound command {op} for request {id}"),
            };
            let index = u32_le(r, 88)?;
            ensure!(
                index == 0 || (index == u32::MAX && !matches!(command, Command::Play { .. })),
                "invalid XR bank index {index} for request {id}"
            );
            let scope = match r[12] {
                0 => Scope::ResourceOwner,
                1 => Scope::Global,
                2 => Scope::Owner,
                3 => Scope::Resource,
                mode => bail!("unknown XR voice scope {mode} for request {id}"),
            };
            // Unknown command flags must not silently disappear during conversion.
            ensure!(
                u32_le(r, 4)? == 0
                    && r[13] == 0
                    && r[21] <= 1
                    && u16_le(r, 22)? == 0
                    && r[25..28] == [0; 3]
                    && u16_le(r, 32)? == u16::MAX
                    && matches!(u16_le(r, 34)?, 0 | u16::MAX)
                    && u16_le(r, 36)? == 0
                    && u16_le(r, 38)? == u16::MAX
                    && r[92..] == [0; 20],
                "unsupported XR sound control for request {id}"
            );
            let limit = Limit {
                scope,
                keys: [i16_le(r, 14)?, i16_le(r, 16)?, i16_le(r, 18)?],
                priority: r[20],
                replace_equal: r[21] == 1,
                max: r[24],
            };
            let mut req = Request::new(private_id(id)?, command, limit);
            // Both extractRequestSe implementations use the signed successor as an ID.
            req.next = match u16_le(r, 28)? {
                u16::MAX => None,
                next @ 0..=0x7fff => Some(private_id(next)?),
                _ => bail!("invalid XR successor for request {id}"),
            };
            // Includes signed cents (+48 -> +44), retrigger delay (+56 -> +52).
            req.params.copy_from_slice(&r[40..88]);
            for at in [60, 64] {
                let value = route(u32_le(r, at)?)?;
                req.params[at - 40..at - 36].copy_from_slice(&value.to_le_bytes());
            }
            Ok(req)
        })
        .collect()
}

// XR 2711A28 reads 24-byte programs. The two padding words may contain CDCDCDCD.
fn convert(
    data: &[u8],
    target: &str,
    requests: &[Request],
    mut wave: impl FnMut(&str) -> Result<String>,
) -> Result<[Asset; 2]> {
    ensure!(data.starts_with(b"SBKR\x04\0\0\0"), "expected XR SBKR v4");
    let count = usize::try_from(u32_le(data, 8)?)?;
    let zones = usize::try_from(u32_le(data, 12)?)?;
    let mixes = usize::try_from(u32_le(data, 16)?)?;
    let mut pos = count
        .checked_mul(24)
        .and_then(|n| n.checked_add(20))
        .context("invalid XR program count")?;
    let programs = data
        .get(20..pos)
        .context("truncated XR program directory")?
        .as_chunks::<24>()
        .0
        .iter()
        .map(|r| {
            Ok(Program {
                flags: u32_le(r, 0)?,
                first: u32::try_from(u64_le(r, 8)?)?,
                weight_mix: u32_le(r, 16)?,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let mut ranges = Vec::new();
    for _ in 0..zones {
        let (path, start) = name_at(data, pos)?;
        pos = start + 80;
        let mut params: [u8; 80] = data
            .get(start..pos)
            .context("truncated XR zone")?
            .try_into()?;
        ensure!(
            u32_le(&params, 0)? == sound::WAVE,
            "unknown XR sample type for {path}"
        );
        // Clear the mobile source flag, as in native GU weapon ADPCM zones.
        params[6] &= !8;
        ranges.push(Zone {
            wave: wave(path)?,
            params,
        });
    }
    let (records, rest) = data[pos..].as_chunks::<8>();
    ensure!(
        rest.is_empty() && records.len() == mixes,
        "invalid XR mix table"
    );
    sound::private_bank(target, &programs, &ranges, records, requests)
}

pub struct ConvertedBank {
    pub assets: Vec<Asset>,
    /// Source IDs before GU's private request offset, for validating callers.
    pub commands: BTreeMap<u16, Command>,
}

/// All input paths are relative to the extracted resource root. Output order
/// keeps sampled waves before SBKR and SRQR, even with repeated zone references.
pub fn build_bank(
    root: &Path,
    source: &str,
    target: &str,
    route: impl Fn(u32) -> Result<u32>,
) -> Result<ConvertedBank> {
    let read = |file: &Path| fs::read(file).with_context(|| format!("read {}", file.display()));
    let base = root.join(source);
    let req = requests(&read(&base.with_extension("srqr"))?, source, route)?;
    let mut assets = Vec::new();
    let mut names = BTreeMap::new();
    let result = convert(&read(&base.with_extension("sbkr"))?, target, &req, |path| {
        let key = path.replace('\\', "/");
        if let Some(wave) = names.get(&key) {
            return Ok(String::clone(wave));
        }
        let input = root.join(&key);
        let file = input.with_extension("fwse");
        let (rate, mut samples) = if file.try_exists()? {
            decode_fwse(&read(&file)?)?
        } else {
            decode_caff_ima4(&read(&input.with_extension("caff"))?)?
        };
        ensure!(!samples.is_empty(), "empty XR wave {path}");
        reserve_dsp_headroom(&mut samples);
        let name = format!(r"{target}\w{:02}", assets.len());
        assets.push(Asset {
            name: name.clone(),
            kind: sound::WAVE,
            data: encode_switch_adpcm(&samples, rate),
        });
        names.insert(key, name.clone());
        Ok(name)
    })?;
    assets.extend(result);
    let commands = req
        .into_iter()
        .map(|r| (r.id - PRIVATE_BASE, r.command))
        .collect();
    Ok(ConvertedBank { assets, commands })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn directory() -> Vec<u8> {
        let mut d = b"SRQR\x02\0\0\0".to_vec();
        d.extend(2u32.to_le_bytes());
        d.extend([0; 4]);
        d.extend(248u64.to_le_bytes());
        let mut row = [0u8; 112];
        row[..4].copy_from_slice(&[6, 0, 1, 127]);
        row[8] = 1;
        row[12] = 2;
        row[14..22].copy_from_slice(&[7, 0, 123, 0, 255, 255, 90, 1]);
        row[24] = 8;
        row[30] = 18;
        row[32..36].fill(255);
        row[38..40].fill(255);
        row[48..52].copy_from_slice(&(-200i32).to_le_bytes());
        row[56] = 4;
        row[60] = 12;
        row[64] = 15;
        d.extend(row);
        row[..4].copy_from_slice(&[0, 0, 255, 127]);
        row[8] = 2;
        row[24] = 0;
        row[28..30].fill(255);
        row[30] = 0;
        d.extend(row);
        d.extend(256u64.to_le_bytes());
        d.extend(b"source\0");
        d
    }

    fn instrument() -> Vec<u8> {
        let mut b = b"SBKR\x04\0\0\0".to_vec();
        for value in [
            1u32,
            2,
            1,
            0x0804_0012,
            0xcdcd_cdcd,
            0,
            0,
            0x0100_0000,
            0xcdcd_cdcd,
        ] {
            b.extend(value.to_le_bytes());
        }
        for note in 0..2 {
            b.extend(b"sample\0");
            let mut zone = Zone::mono("".into(), note, 115, 0).params;
            zone[6] = 9;
            b.extend(zone);
        }
        b.extend([1, 2, 3, 4, 5, 6, 7, 8]);
        b
    }

    #[test]
    fn rebuilds_instrument_and_retains_request_identity() -> Result<()> {
        let req = requests(&directory(), "source", |r| Ok(r + 1))?;
        let [bank, table] = convert(&instrument(), "target", &req, |p| {
            assert_eq!(p, "sample");
            Ok("wave".into())
        })?;
        assert_eq!(&bank.data[20..32], &[18, 0, 4, 8, 0, 0, 0, 0, 0, 0, 0, 1]);
        assert_eq!(bank.data.len(), 32 + 2 * 85 + 8);
        assert_eq!(bank.data[32 + 5 + 6], 1);
        assert_eq!(bank.data[32 + 85 + 5 + 76], 1);
        assert_eq!(&bank.data[32 + 170..], &[1, 2, 3, 4, 5, 6, 7, 8]);
        let play = &table.data[52..184];
        let stop = &table.data[184..316];
        assert_eq!(u16_le(play, 0)?, PRIVATE_BASE + 6);
        assert_eq!(&play[2..4], &[1, 127]);
        assert_eq!(u16_le(play, 28)?, PRIVATE_BASE);
        assert_eq!(u16_le(play, 30)?, 18);
        assert_eq!(&play[12..25], &directory()[36..49]);
        assert_eq!(u32_le(play, 44)? as i32, -200);
        assert_eq!(u16_le(play, 52)?, 4);
        assert_eq!((u32_le(play, 56)?, u32_le(play, 60)?), (13, 16));
        assert_eq!((stop[8], stop[24], u16_le(stop, 28)?), (2, 0, 65535));
        Ok(())
    }

    #[test]
    fn rejects_unmapped_controls_traversal_and_truncated_tables() -> Result<()> {
        for (at, value) in [
            (8, 100),
            (16, 0),
            (24 + 4, 1),
            (24 + 8, 4),
            (24 + 12, 4),
            (24 + 21, 2),
            (24 + 22, 1),
            (24 + 25, 1),
            (24 + 88, 1),
            (24 + 96, 1),
            (248, 1),
        ] {
            let mut bad = directory();
            bad[at] = value;
            assert!(requests(&bad, "source", Ok).is_err(), "at {at}");
        }
        assert!(name_at(b"sound/../wave\0", 0).is_err());
        assert!(name_at(b"sound\\..\\wave\0", 0).is_err());
        assert!(name_at(b"sound/wave", 0).is_err());
        let req = requests(&directory(), "source", Ok)?;
        let b = instrument();
        for end in [0, 20, 44, 70, b.len() - 1] {
            assert!(convert(&b[..end], "out", &req, |_| Ok("wave".into())).is_err());
        }
        Ok(())
    }
}
