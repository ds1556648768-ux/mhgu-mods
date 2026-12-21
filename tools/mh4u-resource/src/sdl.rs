//! Convert 3DS rScheduler v21 tracks and stage light rigs to GU v22.
mod lighting;

use crate::{u16_le, u32_le};
use anyhow::{Context, Result, bail, ensure};
use mhgu_resource::sdl::{Node, Scene, Values, key_stride};

pub const MH4U_SDL_VERSION: u16 = 21;

fn string_at(strings: &[u8], offset: usize) -> Result<&str> {
    let bytes = strings.get(offset..).context("SDL string outside table")?;
    let end = bytes
        .iter()
        .position(|&v| v == 0)
        .context("unterminated SDL string")?;
    Ok(std::str::from_utf8(&bytes[..end])?)
}

// These v21 values retain their storage width after type remapping.
fn gu_kind(kind: u8, ty: u8) -> Result<u8> {
    Ok(match (kind, ty) {
        (1..=5, _) | (6, 4 | 5 | 6 | 8 | 10) => kind,
        (7, 15 | 20 | 21 | 22 | 34 | 35 | 64) => 8,
        (8, 12) => 9,
        (9, 3) => 11,
        (10, 2) => 12,
        (11, 128) => 13,
        (12, 14) => 14,
        (13, 24 | 28) => 15,
        (14, 57) => 16,
        _ => bail!("unsupported SDL v21 track {kind}/{ty}"),
    })
}

pub fn decode(data: &[u8], mut rewrite: impl FnMut(&str) -> String) -> Result<Scene> {
    ensure!(
        data.starts_with(b"SDL\0") && u16_le(data, 4)? == MH4U_SDL_VERSION,
        "expected SDL v21"
    );
    let count = usize::from(u16_le(data, 6)?);
    let start = 24 + count * 24;
    let end = u32_le(data, 20)? as usize;
    ensure!(start <= end && end <= data.len(), "invalid SDL table");
    let strings = &data[end..];
    let block = |offset: u32, len: usize| -> Result<&[u8]> {
        let at = offset as usize;
        ensure!(at >= start && at + len <= end, "SDL track outside payload");
        Ok(&data[at..at + len])
    };
    let mut nodes = Vec::with_capacity(count);
    for row in data[24..start].chunks_exact(24) {
        let name = string_at(strings, u32_le(row, 8)? as usize)?.to_owned();
        let ty = row[1];
        let kind = gu_kind(row[0], ty)?;
        let keys = usize::from(u16_le(row, 2)?);
        let mut times = Vec::with_capacity(keys);
        let values = if keys == 0 {
            Values::Bytes(vec![])
        } else {
            let stride = key_stride(kind)?;
            ensure!(stride != 0, "unexpected keys for SDL object {name}");
            for time in block(u32_le(row, 16)?, keys * 4)?.chunks_exact(4) {
                times.push(u32::from_le_bytes(time.try_into()?));
            }
            let bytes = block(u32_le(row, 20)?, keys * stride)?;
            if matches!(kind, 13 | 14) {
                let mut values = Vec::with_capacity(keys);
                for key in bytes.chunks_exact(4) {
                    let offset = u32_le(key, 0)? as usize;
                    if kind == 13 && offset == 0 {
                        // A zero rResource key removes the active reference.
                        values.push(Vec::new());
                        continue;
                    }
                    let value = if kind == 13 {
                        let mut path = strings
                            .get(offset..offset + 4)
                            .context("missing SDL resource type")?
                            .to_vec();
                        path.extend(rewrite(string_at(strings, offset + 4)?).bytes());
                        path
                    } else {
                        string_at(strings, offset)?.as_bytes().to_vec()
                    };
                    values.push(value);
                }
                Values::Strings(values)
            } else {
                Values::Bytes(bytes.to_vec())
            }
        };
        nodes.push(Node {
            name,
            kind,
            ty,
            parent: u32_le(row, 4)?,
            class: u32_le(row, 12)?,
            times,
            values,
        });
    }
    Ok(Scene {
        hash: u32_le(data, 8)?,
        duration: u32_le(data, 12)?,
        flags: u32_le(data, 16)?,
        nodes,
    })
}

pub fn convert_v21_to_v22(data: &[u8], rewrite: impl FnMut(&str) -> String) -> Result<Vec<u8>> {
    let mut scene = decode(data, rewrite)?;
    lighting::convert(&mut scene)?;
    scene.encode()
}
