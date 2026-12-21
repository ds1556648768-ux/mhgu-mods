//! Bind each entity's part conditions and carve placement to its drop tables.
use crate::gathering::Gathering;
use anyhow::{Result, ensure};
use mhgu_resource::{
    arc::{self, Asset},
    dtp::{self, CarvePoint, PartBreak},
};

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
    pub fn assets(
        self,
        em: &str,
        drops: &Gathering,
        breaks: &[PartBreak],
        assets: &mut Vec<Asset>,
    ) -> Result<()> {
        self.assets_with_look(em, drops, breaks, &[], assets)
    }

    pub fn assets_with_look(
        self,
        em: &str,
        drops: &Gathering,
        breaks: &[PartBreak],
        look: &[dtp::LookJoint],
        assets: &mut Vec<Asset>,
    ) -> Result<()> {
        ensure!(
            drops.has_body() == self.body.is_some(),
            "{em}: body drops and placement must match"
        );
        ensure!(
            drops.has_tail() == self.tail_radius.is_some(),
            "{em}: tail drops and placement must match"
        );
        let body = self
            .body
            .zip(drops.body_count())
            .map(|(body, count)| CarvePoint {
                joint: body.joint,
                radius: body.radius,
                count,
            });
        let tail = self
            .tail_radius
            .zip(drops.tail_count())
            .map(|(radius, count)| CarvePoint {
                joint: 255,
                radius,
                count,
            });
        assets.push(Asset {
            kind: arc::PARTS,
            name: format!(r"enemy\dt_base\{em}_dtbparts"),
            data: dtp::encode_with_look(breaks, body, tail, look)?,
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
            geom.assets("test", &Gathering::default(), &[], &mut assets)
                .is_err()
        );
        assert!(assets.is_empty());
    }
}
