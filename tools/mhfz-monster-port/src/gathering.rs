//! Combine Frontier carve geometry with plugin-defined DTP counts and PSB drops.
use super::vita::word;
use anyhow::{Context, Result, ensure};
use mhgu_resource::arc::Asset;
use serde::{Deserialize, de::DeserializeOwned};
use std::{collections::BTreeSet, fs, num::NonZeroU8, path::Path};

#[cfg(test)]
mod tests;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Drop {
    item: u16,
    quantity: u8,
    weight: u8,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Point {
    count: NonZeroU8,
    items: Vec<Drop>,
    low: Option<Vec<Drop>>,
    high: Option<Vec<Drop>>,
    g: Option<Vec<Drop>>,
}

impl Point {
    // GU 70D20 loads five banks. ABA9C selects via 499A0(1), from EXT +48.
    fn drops(&self, bank: u8) -> &[Drop] {
        match bank {
            1 => self.low.as_deref(),
            2 => self.high.as_deref(),
            4 => self.g.as_deref(),
            _ => None,
        }
        .unwrap_or(&self.items)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Gathering {
    #[serde(skip)]
    materials: BTreeSet<u16>,
    body: Option<Point>,
    tail: Option<Point>,
}

// Materials are published verbatim by the packager. Only IDs are needed here.
#[derive(Deserialize)]
struct Materials {
    items: Vec<Material>,
}

#[derive(Deserialize)]
struct Material {
    id: u16,
}

fn read_manifest<T: DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    let bytes = match fs::read(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        result => result.with_context(|| format!("read {}", path.display()))?,
    };
    let value =
        serde_json::from_slice(&bytes).with_context(|| format!("parse {}", path.display()))?;
    Ok(Some(value))
}

pub(super) fn load(profile: &Path, has_tail: bool) -> Result<Option<Gathering>> {
    let Some(mut gathering) =
        read_manifest::<Gathering>(&profile.with_file_name("gathering.json"))?
    else {
        ensure!(!has_tail, "[tail] requires gathering.json");
        return Ok(None);
    };
    ensure!(
        gathering.tail.is_some() == has_tail,
        "gathering.json tail must match [tail]"
    );
    ensure!(
        gathering.body.is_some() || has_tail,
        "no carve points in gathering.json"
    );
    if let Some(materials) = read_manifest::<Materials>(&profile.with_file_name("materials.json"))?
    {
        for item in materials.items {
            ensure!(
                (20000..=39999).contains(&item.id) && gathering.materials.insert(item.id),
                "invalid or duplicate Frontier material ID {}",
                item.id
            );
        }
    }
    Ok(Some(gathering))
}

fn psb(gathering: &Gathering, bank: u8) -> Result<Vec<u8>> {
    const END: [u8; 4] = [255, 255, 0, 0];
    let mut data = vec![255; 26];
    data[..4].copy_from_slice(&0x14120103u32.to_le_bytes());
    let mut rows = 0;
    // ABA9C uses PSB byte 8 for the tail and byte 5 for the corpse.
    for (header, point) in [(8, &gathering.tail), (5, &gathering.body)] {
        let Some(point) = point else { continue };
        let drops = point.drops(bank);
        ensure!(
            rows + drops.len() < 80,
            "PSB bank {bank} exceeds 80 rows including terminators"
        );
        data[header] = rows as u8;
        let mut total = 0u32;
        for drop in drops {
            ensure!(
                (1..=2990).contains(&drop.item) || gathering.materials.contains(&drop.item),
                "unregistered carve item {}",
                drop.item
            );
            ensure!(
                drop.weight > 0 && (1..=99).contains(&drop.quantity),
                "invalid weight or quantity for carve item {}",
                drop.item
            );
            total += u32::from(drop.weight);
            data.extend([drop.weight, drop.quantity]);
            data.extend(drop.item.to_le_bytes());
        }
        ensure!(
            total == 100,
            "PSB bank {bank} slot {header} weights sum to {total}, expected 100"
        );
        data.extend(END);
        rows += drops.len() + 1;
    }
    data[4] = rows as u8;
    for _ in rows..80 {
        data.extend(END);
    }
    Ok(data)
}

pub(super) fn assets(
    monster: &super::Monster<'_>,
    gathering: &Gathering,
    dat: &[u8],
    assets: &mut Vec<Asset>,
) -> Result<Option<[i16; 3]>> {
    let em = monster.tag;
    let species = monster.profile.source_species()?;
    // 816929F8 selects 40-byte gathering records. Only the geometry is shared.
    let root = word(dat, 312)? as usize;
    let rows = word(dat, root + 12 * usize::from(species))? as usize;
    ensure!(root != 0 && rows != 0, "missing species gathering rows");
    let mut tail = None;
    let mut body = None;
    let mut terminated = false;
    for row in dat
        .get(rows..)
        .context("invalid gathering directory")?
        .as_chunks::<40>()
        .0
    {
        let half = |at| u16::from_le_bytes([row[at], row[at + 1]]);
        let flags = half(30);
        if flags & 0x8000 != 0 {
            terminated = true;
            break;
        }
        if gathering.body.is_some() && flags == 1 {
            // GU DTP (5575C / ABA9C) has no local xyz offset on corpse carve rows,
            // so Frontier corpse offsets (e.g. species 158's (0, 0, 100) on joint 2)
            // center directly on the bound joint.
            ensure!(body.is_none(), "unsupported multiple corpse carve points");
            let id = u16::from(row[32]);
            let joint = if id == 0 {
                255
            } else {
                u8::try_from(
                    *monster
                        .rig
                        .by_id
                        .get(&id)
                        .context("unknown corpse gathering joint")?,
                )?
            };
            body = Some((half(26), joint));
        }
        if gathering.tail.is_some() && flags & 2 != 0 {
            ensure!(
                flags == 3 && tail.is_none(),
                "unsupported conditional or multiple tail carve rows"
            );
            let offset = [34, 36, 38].map(|at| i16::from_le_bytes([row[at], row[at + 1]]));
            tail = Some((half(26), offset));
        }
    }
    ensure!(terminated, "unterminated species gathering table");
    // 5575C consumes the 77-byte DTP header, 12 bytes per point,
    // then 24 bytes for each severed object.
    let mut parts = vec![0; 77];
    parts[..4].copy_from_slice(b"DTP\0");
    parts[4..8].copy_from_slice(&20160203u32.to_le_bytes());
    parts[10] = u8::from(tail.is_some()) + u8::from(body.is_some());
    parts[13] = u8::from(tail.is_some());
    let mut append = |kind, count, radius, joint| -> Result<()> {
        ensure!(radius != 0, "empty carve volume");
        parts.extend([kind, count, 0, 0]);
        parts.extend(f32::from(radius).to_le_bytes());
        parts.extend([0, joint, 0, 0]);
        Ok(())
    };
    if let Some(point) = &gathering.tail {
        let (radius, _) = tail.context("missing tail carve row")?;
        append(1, point.count.get(), radius, 255)?;
    }
    if let Some(point) = &gathering.body {
        let (radius, joint) = body.context("missing corpse carve row")?;
        append(0, point.count.get(), radius, joint)?;
    }
    if tail.is_some() {
        // 74038 reads the child's orientation, playback speed and floor offset.
        parts.extend([0; 16]);
        parts.extend(1f32.to_le_bytes());
        parts.extend(0f32.to_le_bytes());
    }
    assets.push(Asset {
        kind: 0x1bbc291e,
        name: format!(r"enemy\dt_base\{em}_dtbparts"),
        data: parts,
    });
    for bank in 0..5 {
        assets.push(Asset {
            kind: 0x33a84e14,
            name: format!(r"enemy\hagi\hagi_s{bank}_{em}"),
            data: psb(gathering, bank)?,
        });
    }
    Ok(tail.map(|(_, offset)| offset))
}
