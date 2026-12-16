//! Optional world-space attack rows supplied by the content plugin.
use anyhow::{Result, ensure};
use mh4u_resource::etd::{AttackRow, AttackShape};
use std::collections::BTreeMap;

pub struct WorldAttack {
    pub name: &'static str,
    pub radius: f32,
    pub row: AttackRow,
}

/// A GU kind-1 HTS capsule. The first center is the runtime spawn
/// position, the second is displaced along the given world-space offset.
pub struct WorldCapsule {
    pub attack: WorldAttack,
    pub offset: [f32; 3],
}

pub fn append(
    attacks: &mut Vec<AttackRow>,
    shape_groups: &mut Vec<Vec<AttackShape>>,
    spheres: &[WorldAttack],
    capsules: &[WorldCapsule],
) -> Result<BTreeMap<String, u16>> {
    let mut groups = BTreeMap::new();
    let mut rows = BTreeMap::new();
    let shapes = spheres
        .iter()
        .map(|a| (a, None))
        .chain(capsules.iter().map(|c| (&c.attack, Some(c.offset))));
    for (spec, offset) in shapes {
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
        let index = u16::try_from(attacks.len())?;
        ensure!(
            rows.insert(name.to_ascii_uppercase(), index).is_none(),
            "duplicate world attack {name}"
        );
        if let Some(delta) = offset {
            ensure!(
                delta != [0.; 3] && delta.into_iter().all(f32::is_finite),
                "invalid world capsule {name}"
            );
        }
        let end = offset.unwrap_or([0.; 3]);
        let group = match groups.entry((spec.radius.to_bits(), end.map(f32::to_bits))) {
            std::collections::btree_map::Entry::Occupied(e) => *e.get(),
            std::collections::btree_map::Entry::Vacant(e) => {
                let id = u8::try_from(shape_groups.len())?;
                shape_groups.push(vec![AttackShape {
                    joint0: u16::MAX,
                    joint1: u16::MAX,
                    kind: u16::from(offset.is_some()),
                    radius: spec.radius,
                    p1: end,
                    ..Default::default()
                }]);
                *e.insert(id)
            }
        };
        attacks.push(AttackRow {
            shape_group: group,
            ..spec.row
        });
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn attack(name: &'static str) -> WorldAttack {
        WorldAttack {
            name,
            radius: 25.,
            row: AttackRow {
                duration: 10,
                ..Default::default()
            },
        }
    }

    #[test]
    fn world_shapes_preserve_indices_and_share_only_matching_geometry() {
        let mut rows = vec![AttackRow::default()];
        let mut groups = vec![Vec::new()];
        let up = [0., 100., 0.];
        let down = [0., -100., 0.];
        let names = append(
            &mut rows,
            &mut groups,
            &[attack("ball")],
            &[
                WorldCapsule {
                    attack: attack("lift"),
                    offset: up,
                },
                WorldCapsule {
                    attack: attack("drop"),
                    offset: down,
                },
                WorldCapsule {
                    attack: attack("lift2"),
                    offset: up,
                },
            ],
        )
        .unwrap();
        assert_eq!(names["BALL"], 1);
        assert_eq!(names["LIFT2"], 4);
        assert_eq!(
            rows.iter().map(|r| r.shape_group).collect::<Vec<_>>(),
            [0, 1, 2, 3, 2]
        );
        assert_eq!(groups.len(), 4);
        assert_eq!(groups[1][0].kind, 0);
        for (shape, end) in [(&groups[2][0], up), (&groups[3][0], down)] {
            assert_eq!(
                (shape.kind, shape.joint0, shape.joint1),
                (1, u16::MAX, u16::MAX)
            );
            assert_eq!(shape.p0, [0.; 3]);
            assert_eq!(shape.p1, end);
        }
    }

    #[test]
    fn world_capsules_require_nonzero_finite_offsets_and_unique_names() {
        for offset in [[0.; 3], [0., f32::NAN, 1.], [f32::INFINITY, 0., 0.]] {
            let capsule = WorldCapsule {
                attack: attack("invalid"),
                offset,
            };
            assert!(append(&mut Vec::new(), &mut Vec::new(), &[], &[capsule]).is_err());
        }
        let capsule = WorldCapsule {
            attack: attack("dup"),
            offset: [1., 2., 3.],
        };
        assert!(
            append(
                &mut Vec::new(),
                &mut Vec::new(),
                &[attack("dup")],
                &[capsule]
            )
            .is_err()
        );
    }
}
