//! Optional world-space attack rows supplied by the content plugin.
use anyhow::{Result, ensure};
use mh4u_resource::etd::{AttackRow, AttackShape, EtdFile};
use std::collections::BTreeMap;

pub struct WorldAttack {
    pub name: &'static str,
    pub radius: f32,
    pub row: AttackRow,
}

pub fn append(etd: &mut EtdFile, extra: &[WorldAttack]) -> Result<BTreeMap<String, u16>> {
    let mut groups = BTreeMap::new();
    let mut rows = BTreeMap::new();
    for spec in extra {
        let name = spec.name;
        ensure!(
            !name.is_empty()
                && name
                    .bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_'),
            "invalid world attack name {name}"
        );
        ensure!(
            spec.radius.is_finite() && spec.radius > 0. && spec.row.duration > 0,
            "invalid world attack {name}"
        );
        let index = u16::try_from(etd.attacks.len())?;
        ensure!(
            rows.insert(name.to_ascii_uppercase(), index).is_none(),
            "duplicate world attack {name}"
        );
        let group = match groups.entry(spec.radius.to_bits()) {
            std::collections::btree_map::Entry::Occupied(e) => *e.get(),
            std::collections::btree_map::Entry::Vacant(e) => {
                let id = u8::try_from(etd.shape_groups.len())?;
                etd.shape_groups.push(vec![AttackShape {
                    joint0: u16::MAX,
                    joint1: u16::MAX,
                    radius: spec.radius,
                    ..Default::default()
                }]);
                *e.insert(id)
            }
        };
        etd.attacks.push(AttackRow {
            shape_group: group,
            ..spec.row
        });
    }
    Ok(rows)
}
