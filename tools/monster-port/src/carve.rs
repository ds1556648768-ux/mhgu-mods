//! GU DTP placement. Geometry comes from the series adapter or its plugin.
use crate::gathering::Gathering;
use anyhow::{Context, Result, ensure};
use mhgu_resource::arc::Asset;

#[derive(Default, Clone, Copy)]
pub struct CarveGeometry {
    pub body: Option<BodyCarve>,
    pub tail_radius: Option<u16>,
}

#[derive(Clone, Copy)]
pub struct BodyCarve {
    pub joint: u8,
    pub radius: u16,
}

impl CarveGeometry {
    pub fn assets(self, em: &str, drops: &Gathering, assets: &mut Vec<Asset>) -> Result<()> {
        ensure!(
            drops.has_body() == self.body.is_some(),
            "{em}: body drops and placement must match"
        );
        ensure!(
            drops.has_tail() == self.tail_radius.is_some(),
            "{em}: tail drops and placement must match"
        );
        let tail = self.tail_radius;
        let body = self.body;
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
        if let Some(count) = drops.tail_count() {
            let radius = tail.context("missing tail carve row")?;
            append(1, count, radius, 255)?;
        }
        if let Some(count) = drops.body_count() {
            let BodyCarve { radius, joint } = body.context("missing corpse carve row")?;
            append(0, count, radius, joint)?;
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
                data: drops.psb(bank)?,
            });
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn geometry_requires_matching_drops() {
        let mut assets = Vec::new();
        let geom = CarveGeometry {
            body: Some(BodyCarve {
                joint: 3,
                radius: 42,
            }),
            ..Default::default()
        };
        assert!(
            geom.assets("test", &Gathering::default(), &mut assets)
                .is_err()
        );
        assert!(assets.is_empty());
    }
}
