//! The loot manifest contains counts and drops. The model converter supplies geometry.
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, de::DeserializeOwned};
use std::{collections::BTreeSet, fs, num::NonZeroU8, path::Path};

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

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Gathering {
    #[serde(skip)]
    materials: BTreeSet<u16>,
    body: Option<Point>,
    tail: Option<Point>,
    shiny: Option<Point>,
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

impl Gathering {
    pub fn has_body(&self) -> bool {
        self.body.is_some()
    }
    pub fn has_tail(&self) -> bool {
        self.tail.is_some()
    }

    pub fn load(
        profile: &Path,
        role: &str,
        ids: std::ops::RangeInclusive<u16>,
    ) -> Result<Option<Self>> {
        let file = if role == "body" {
            "gathering.json".to_owned()
        } else {
            format!("gathering.{role}.json")
        };
        let Some(mut gathering) = read_manifest::<Self>(&profile.with_file_name(file))? else {
            return Ok(None);
        };
        ensure!(
            gathering.shiny_count() <= i8::MAX as u8,
            "shiny count exceeds GU's signed quota"
        );
        ensure!(
            gathering.has_tail() || gathering.has_body(),
            "no carve points for {role}"
        );
        if let Some(materials) =
            read_manifest::<Materials>(&profile.with_file_name("materials.json"))?
        {
            for item in materials.items {
                ensure!(
                    ids.contains(&item.id) && gathering.materials.insert(item.id),
                    "invalid or duplicate material ID {}",
                    item.id
                );
            }
        }
        Ok(Some(gathering))
    }

    pub fn shiny_count(&self) -> u8 {
        self.shiny.as_ref().map_or(0, |p| p.count.get())
    }

    pub(crate) fn body_count(&self) -> Option<u8> {
        self.body.as_ref().map(|p| p.count.get())
    }
    pub(crate) fn tail_count(&self) -> Option<u8> {
        self.tail.as_ref().map(|p| p.count.get())
    }

    pub fn psb(&self, bank: u8) -> Result<Vec<u8>> {
        const END: [u8; 4] = [255, 255, 0, 0];
        let mut data = vec![255; 26];
        data[..4].copy_from_slice(&0x14120103u32.to_le_bytes());
        let mut rows = 0;
        // ABA9C uses PSB byte 8 for the tail and byte 5 for the corpse.
        // AC0EC uses byte 14 for ordinary shiny pickups.
        for (header, point) in [(8, &self.tail), (5, &self.body), (14, &self.shiny)] {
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
                    (1..=2990).contains(&drop.item) || self.materials.contains(&drop.item),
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
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shiny_uses_a_separate_ranked_psb_row() {
        let gathering: Gathering = serde_json::from_value(serde_json::json!({
            "body":{"count":3,"items":[{"item":11,"quantity":1,"weight":100}]},
            "shiny":{"count":2,"items":[{"item":12,"quantity":1,"weight":100}],
                     "high":[{"item":13,"quantity":1,"weight":100}]}
        }))
        .unwrap();
        assert_eq!(gathering.shiny_count(), 2);
        for (bank, item) in [(2, 13), (4, 12)] {
            let psb = gathering.psb(bank).unwrap();
            assert_eq!((psb[5], psb[8], psb[14]), (0, 255, 2));
            assert_eq!(&psb[34..42], &[100, 1, item, 0, 255, 255, 0, 0]);
        }
    }
    #[test]
    fn drops_do_not_select_geometry() {
        for field in ["joint", "radius", "object"] {
            let row = serde_json::json!({"body":{"count":1,"items":[],(field):1}});
            assert!(serde_json::from_value::<Gathering>(row).is_err());
        }
    }
}
