//! GU 5575C reads break conditions, look joints, carve points and detached objects in that order.
use anyhow::{Result, ensure};

/// 99F98 groups rows by slot. 3A6F54 only queues break rewards for slots 1..=5.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BreakReward {
    /// A visible stage with no item roll.
    None,
    /// The first matching part earns this slot.
    Any(u8),
    /// Every part in the slot must have reached its threshold.
    All(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PartBreak {
    pub part: u8,
    pub count: u8,
    pub reward: BreakReward,
}

pub struct CarvePoint {
    pub count: u8,
    pub radius: u16,
    pub joint: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LookJoint {
    pub joint: u8,
    pub index: u8,
    pub limit: u16,
}

pub fn encode(
    breaks: &[PartBreak],
    body: Option<CarvePoint>,
    tail: Option<CarvePoint>,
) -> Result<Vec<u8>> {
    encode_with_look(breaks, body, tail, &[])
}

pub fn encode_with_look(
    breaks: &[PartBreak],
    body: Option<CarvePoint>,
    tail: Option<CarvePoint>,
    look: &[LookJoint],
) -> Result<Vec<u8>> {
    let mut data = vec![0; 77];
    data[..4].copy_from_slice(b"DTP\0");
    data[4..8].copy_from_slice(&20160203u32.to_le_bytes());
    data[8] = u8::try_from(breaks.len())?;
    data[10] = u8::from(tail.is_some()) + u8::from(body.is_some());
    data[13] = u8::from(tail.is_some());

    let mut groups = [None; 6];
    for (i, row) in breaks.iter().enumerate() {
        let (part, count) = (row.part, row.count);
        ensure!(
            part < 8 && (1..=14).contains(&count),
            "invalid stagger condition {part}/{count}"
        );
        // GU selects only the first matching row at a given crossing.
        ensure!(
            !breaks[..i]
                .iter()
                .any(|r| r.part == part && r.count == count),
            "duplicate stagger condition {part}/{count}"
        );
        let (slot, flag) = match row.reward {
            BreakReward::None => (0, 0),
            BreakReward::Any(slot @ 1..=5) => (slot, 0),
            BreakReward::All(slot @ 1..=5) => (slot, 0x80),
            _ => anyhow::bail!("invalid break reward {:?}", row.reward),
        };
        if let Some(previous) = groups[usize::from(slot)].replace(flag) {
            ensure!(
                previous == flag,
                "inconsistent conditions for break slot {slot}"
            );
        }
        // Our source tables specify the same threshold for both quest modes.
        data.extend([part, count, count, slot | flag]);
    }
    // 55A78 allocates 16 bytes per record but reads 4 + 1 + 4 + 4.
    data[9] = u8::try_from(look.len())?;
    for (i, row) in look.iter().enumerate() {
        ensure!(
            // A7BAC accepts zero base weight. Mode 3 supplies per-slot limits
            // at runtime, so the joint must retain its original index.
            row.index < 6 && row.joint != 255 && row.limit <= i16::MAX as u16,
            "invalid tracking joint {row:?}"
        );
        ensure!(
            !look[..i]
                .iter()
                .any(|r| r.joint == row.joint || r.index == row.index),
            "duplicate look joint or slot"
        );
        data.extend(u32::from(row.joint).to_le_bytes());
        data.push(1);
        data.extend(u32::from(row.index).to_le_bytes());
        data.extend(u32::from(row.limit).to_le_bytes());
    }
    for (kind, point) in [(1, &tail), (0, &body)] {
        if let Some(p) = point {
            ensure!(p.radius != 0 && p.count != 0, "empty carve point");
            data.extend([kind, p.count, 0, 0]);
            data.extend(f32::from(p.radius).to_le_bytes());
            data.extend([0, p.joint, 0, 0]);
        }
    }
    if tail.is_some() {
        // 74038 reads the child's orientation, playback speed and floor offset.
        data.extend([0; 16]);
        data.extend(1f32.to_le_bytes());
        data.extend(0f32.to_le_bytes());
    }
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::{
        BreakReward::{All, Any, None as NoItem},
        *,
    };

    #[test]
    fn look_records_are_packed_before_carves() -> anyhow::Result<()> {
        let joint = LookJoint {
            joint: 107,
            index: 4,
            limit: 364,
        };
        let body = CarvePoint {
            count: 2,
            radius: 100,
            joint: 7,
        };
        let data = encode_with_look(&[], Some(body), None, &[joint])?;
        assert_eq!(&data[8..11], &[0, 1, 1]);
        assert_eq!(
            &data[77..92],
            &[107, 0, 0, 0, 1, 4, 0, 0, 0, 108, 1, 0, 0, 0, 2]
        );
        let zero = encode_with_look(&[], None, None, &[LookJoint { limit: 0, ..joint }])?;
        assert_eq!(zero[9], 1);
        assert_eq!(&zero[86..90], &[0; 4]);
        assert!(encode_with_look(&[], None, None, &[joint, joint]).is_err());
        assert!(encode_with_look(&[], None, None, &[LookJoint { index: 6, ..joint }]).is_err());
        Ok(())
    }

    fn row(part: u8, count: u8, reward: BreakReward) -> PartBreak {
        PartBreak {
            part,
            count,
            reward,
        }
    }

    #[test]
    fn break_rows_precede_unchanged_carves_and_tail() -> Result<()> {
        let encode_points = |rows: &[PartBreak]| {
            encode(
                rows,
                Some(CarvePoint {
                    count: 3,
                    radius: 340,
                    joint: 2,
                }),
                Some(CarvePoint {
                    count: 1,
                    radius: 200,
                    joint: 255,
                }),
            )
        };
        let base = encode_points(&[])?;
        let data = encode_points(&[
            row(0, 1, NoItem),
            row(0, 2, Any(1)),
            row(3, 1, All(2)),
            row(4, 1, All(2)),
        ])?;
        assert_eq!(&data[8..14], &[4, 0, 2, 0, 0, 1]);
        assert_eq!(
            &data[77..93],
            &[0, 1, 1, 0, 0, 2, 2, 1, 3, 1, 1, 130, 4, 1, 1, 130]
        );
        assert_eq!(&data[93..], &base[77..]);
        Ok(())
    }

    #[test]
    fn invalid_or_ambiguous_conditions_fail() {
        let first = row(0, 1, Any(1));
        for bad in [
            row(8, 2, NoItem),
            row(0, 0, NoItem),
            row(0, 15, NoItem),
            row(1, 1, Any(0)),
            row(1, 1, All(6)),
            row(0, 1, Any(2)),
            row(1, 1, All(1)),
        ] {
            assert!(encode(&[first, bad], None, None).is_err(), "{bad:?}");
        }
    }
}
