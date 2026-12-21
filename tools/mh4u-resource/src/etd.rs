//! MH4U 3DS `etd\0` (`0x3d8bbbac`) and `emd\0` (`0x0a0e48d4`) monster combat-table
//! parsers and MHGU (`BDD`, `HDE`, `HTS`, `DTB`, `DTT`, `DTP`) encoders.
use crate::{f32_le, u16_le, u32_le};
use anyhow::{Context, Result, ensure};
use mhgu_resource::{
    hts::{Shape, ShapeGroups},
    sbc::{CollisionTriangle, GROUND_STAGE_STONE, GROUND_SURFACE_ATTR, build_sbc},
};
use std::collections::BTreeMap;

pub const ETD_KIND: u32 = 0x3d8b_bbac;
pub const EMD_KIND: u32 = 0x0a0e_48d4;

#[derive(Clone, Copy, Debug)]
pub struct PartRow {
    pub stagger: u16,
    pub unk2: u16,
    pub unk4: u16,
    pub sever_hp: u16,
    pub break_count: u16,
}

#[derive(Clone, Copy, Debug)]
pub struct HitzoneRow {
    /// `[cut, impact, shot, fire, water, thunder, ice, dragon, ko, exhaust]`
    pub values: [u8; 10],
}

#[derive(Clone, Copy, Debug, Default)]
pub struct AttackRow {
    pub start_frame: u16,
    pub duration: u16,
    pub power: u16,
    pub reaction: u8,
    pub unk7: u8,
    pub guard_flags: u8,
    pub unblockable_flags: u8,
    pub unk10: u8,
    pub guard_knockback: u8,
    pub element_flags: u32,
    pub status_flags: u32,
    pub raw_20_24: [u8; 4],
    pub status_amount: u8,
    pub shape_group: u8,
    pub unk26: u8,
    pub unk27: u8,
    pub unk28: u8,
    pub stun: u8,
    pub raw_30_32: [u8; 2],
}

#[derive(Clone, Copy, Debug, Default)]
pub struct AttackShape {
    pub joint0: u16,
    pub joint1: u16,
    pub kind: u16,
    pub unk6: u16,
    pub flags: u16,
    pub unk10: u16,
    pub radius: f32,
    pub p0: [f32; 3],
    pub p1: [f32; 3],
}

#[derive(Clone, Copy, Debug)]
pub struct BodyShape {
    pub joint0: u16,
    pub joint1: u16,
    pub kind: u16,
    pub zone: u16,
    pub part: u16,
    pub flags: u16,
    pub gate: u16,
    pub pad: u16,
    pub radius: f32,
    pub p0: [f32; 3],
    pub p1: [f32; 3],
}

#[derive(Clone, Debug)]
pub struct EtdFile {
    pub base_hp: u32,
    pub perception: Vec<[u8; 28]>,
    pub distances: Vec<[u8; 16]>,
    pub ailments: [Option<Vec<u8>>; 9],
    pub channels: Option<[u8; 2]>,
    pub tuning: [u8; 20],
    pub parts: [PartRow; 8],
    pub hitzones_normal: [HitzoneRow; 8],
    pub hitzones_alt: [HitzoneRow; 8],
    pub attacks: Vec<AttackRow>,
    pub shape_groups: Vec<Vec<AttackShape>>,
}

#[derive(Clone, Debug)]
pub struct SurfaceStrip {
    pub bone_id: i32,
    pub vertices: Vec<[f32; 3]>,
}

#[derive(Clone, Debug)]
pub struct BreakRow {
    pub part: u8,
    pub count: u8,
    pub condition: u8,
}

#[derive(Clone, Debug)]
pub struct EmdFile {
    pub tracking: Vec<mhgu_resource::dtp::LookJoint>,
    pub breaks: Vec<BreakRow>,
    pub scale: f32,
    pub area_priority: u8,
    pub wall_sphere: [u8; 52],
    pub recognition: [u8; 4],
    pub push_priority: u8,
    pub push_sphere: [u8; 52],
    pub body: Vec<BodyShape>,
    pub camera_body: Vec<BodyShape>,
    pub surface_sets: Vec<Vec<SurfaceStrip>>,
}

fn record<const N: usize>(data: &[u8], offset: usize) -> Result<[u8; N]> {
    data.get(offset..)
        .and_then(|bytes| bytes.first_chunk())
        .copied()
        .with_context(|| format!("truncated {N}-byte record at {offset:#x}"))
}

impl EtdFile {
    pub fn parse(data: &[u8]) -> Result<Self> {
        ensure!(
            data.len() >= 0xa0 && &data[..4] == b"etd\0",
            "expected MH4U etd\\0 header"
        );
        // ETD 0x24 ends with a 0xffff record; 0x28 ends with four -1.0 values.
        let eyes = u32_le(data, 0x24)? as usize;
        let ranges = u32_le(data, 0x28)? as usize;
        ensure!(
            eyes >= 0xa0
                && ranges > eyes
                && ranges <= data.len()
                && (ranges - eyes) % 28 == 0
                && u16_le(data, ranges - 28)? == u16::MAX,
            "invalid ETD perception directory"
        );
        let perception = (eyes..ranges - 28)
            .step_by(28)
            .map(|addr| record(data, addr))
            .collect::<Result<Vec<_>>>()?;
        let count = usize::from(u16_le(data, 8)?);
        ensure!(
            !perception.is_empty()
                && count > 0
                && count <= 255
                && record::<16>(data, ranges + 16 * count)?
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .all(|v| f32::from_le_bytes(*v) == -1.),
            "invalid ETD targeting table"
        );
        let distances = (0..count)
            .map(|i| record(data, ranges + 16 * i))
            .collect::<Result<Vec<_>>>()?;
        let mut ailments: [Option<Vec<u8>>; 9] = Default::default();
        // GU 57740 flags 36..44 use the same byte layout as ETD 44..64.
        for (i, size) in [16, 12, 12, 12, 12, 12, 12, 12, 14].into_iter().enumerate() {
            let at = u32_le(data, 0x44 + 4 * i)? as usize;
            if at != 0 {
                ensure!(at >= 0xa0, "invalid ETD ailment offset");
                ailments[i] = Some(
                    data.get(at..at + size)
                        .context("truncated ETD ailment")?
                        .to_vec(),
                );
            }
        }
        let channel_off = u32_le(data, 0x18)? as usize;
        ensure!(
            channel_off == 0 || channel_off >= 0xa0,
            "invalid ETD channel offset"
        );
        let channels = (channel_off != 0)
            .then(|| record(data, channel_off))
            .transpose()?;
        let n_groups = usize::from(u16_le(data, 0x0a)?);
        let n_attacks = u32_le(data, 0x0c)? as usize;
        let base_hp = u32_le(data, 0x10)?;
        let parts_off = u32_le(data, 0x14)? as usize;
        let hz0_off = u32_le(data, 0x1c)? as usize;
        let hz1_off = u32_le(data, 0x20)? as usize;
        let grp_tbl_off = u32_le(data, 0x6c)? as usize;
        let atk_off = u32_le(data, 0x70)? as usize;

        ensure!(
            parts_off >= 0xa0
                && hz0_off >= 0xa0
                && parts_off + 80 <= data.len()
                && hz0_off + 80 <= data.len(),
            "truncated MH4U ETD part/hitzone tables"
        );
        let mut parts = [PartRow {
            stagger: 0,
            unk2: 0,
            unk4: 0,
            sever_hp: 0,
            break_count: 0,
        }; 8];
        for (i, slot) in parts.iter_mut().enumerate() {
            let o = parts_off + i * 10;
            *slot = PartRow {
                stagger: u16_le(data, o)?,
                unk2: u16_le(data, o + 2)?,
                unk4: u16_le(data, o + 4)?,
                sever_hp: u16_le(data, o + 6)?,
                break_count: u16_le(data, o + 8)?,
            };
        }

        let read_hz = |base: usize| -> Result<[HitzoneRow; 8]> {
            let mut out = [HitzoneRow { values: [0; 10] }; 8];
            for (i, slot) in out.iter_mut().enumerate() {
                let o = base + i * 10;
                slot.values.copy_from_slice(&data[o..o + 10]);
            }
            Ok(out)
        };
        let hitzones_normal = read_hz(hz0_off)?;
        let hitzones_alt = if hz1_off != 0 {
            ensure!(
                hz1_off >= 0xa0 && hz1_off + 80 <= data.len(),
                "truncated alternate hitzones"
            );
            read_hz(hz1_off)?
        } else {
            hitzones_normal
        };

        ensure!(
            atk_off >= 0xa0 && atk_off + n_attacks * 40 <= data.len(),
            "truncated MH4U ETD attack rows"
        );
        let mut attacks = Vec::with_capacity(n_attacks);
        for i in 0..n_attacks {
            let o = atk_off + i * 40;
            attacks.push(AttackRow {
                start_frame: u16_le(data, o)?,
                duration: u16_le(data, o + 2)?,
                power: u16_le(data, o + 4)?,
                reaction: data[o + 6],
                unk7: data[o + 7],
                guard_flags: data[o + 8],
                unblockable_flags: data[o + 9],
                unk10: data[o + 10],
                guard_knockback: data[o + 11],
                element_flags: u32_le(data, o + 12)?,
                status_flags: u32_le(data, o + 16)?,
                raw_20_24: data[o + 20..o + 24].try_into()?,
                status_amount: data[o + 24],
                shape_group: data[o + 25],
                unk26: data[o + 26],
                unk27: data[o + 27],
                unk28: data[o + 28],
                stun: data[o + 29],
                raw_30_32: data[o + 30..o + 32].try_into()?,
            });
        }

        ensure!(
            grp_tbl_off >= 0xa0 && grp_tbl_off + n_groups * 4 == atk_off,
            "truncated MH4U ETD shape group table"
        );
        let mut offs = Vec::with_capacity(n_groups + 1);
        for i in 0..n_groups {
            offs.push(u32_le(data, grp_tbl_off + i * 4)? as usize);
        }
        offs.push(data.len());

        let mut shape_groups = Vec::with_capacity(n_groups);
        for gi in 0..n_groups {
            let start = offs[gi];
            let end = offs[gi + 1];
            ensure!(
                start >= atk_off + n_attacks * 40 && start <= end && end <= data.len(),
                "invalid ETD shape group {gi}"
            );
            let mut shapes = Vec::new();
            let mut o = start;
            while o + 40 <= end {
                let joint0 = u16_le(data, o)?;
                if joint0 == u16::MAX {
                    break;
                }
                shapes.push(AttackShape {
                    joint0,
                    joint1: u16_le(data, o + 2)?,
                    kind: u16_le(data, o + 4)?,
                    unk6: u16_le(data, o + 6)?,
                    flags: u16_le(data, o + 8)?,
                    unk10: u16_le(data, o + 10)?,
                    radius: f32_le(data, o + 12)?,
                    p0: [
                        f32_le(data, o + 16)?,
                        f32_le(data, o + 20)?,
                        f32_le(data, o + 24)?,
                    ],
                    p1: [
                        f32_le(data, o + 28)?,
                        f32_le(data, o + 32)?,
                        f32_le(data, o + 36)?,
                    ],
                });
                o += 40;
            }
            ensure!(o + 40 <= end, "missing ETD shape terminator for group {gi}");
            shape_groups.push(shapes);
        }

        Ok(Self {
            base_hp,
            perception,
            distances,
            ailments,
            channels,
            tuning: record(data, 0x8c)?,
            parts,
            hitzones_normal,
            hitzones_alt,
            attacks,
            shape_groups,
        })
    }

    /// Encode all attack rows into GU `HDE\0` (`0x70bb64ba`, version `0x20160121`, 32B/row).
    pub fn encode_gu_hde(&self) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(16 + self.attacks.len() * 32);
        out.extend_from_slice(b"HDE\0");
        out.extend_from_slice(&0x2016_0121u32.to_le_bytes());
        out.extend_from_slice(&(self.attacks.len() as u32).to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        for a in &self.attacks {
            let mut row = [0u8; 32];
            row[0..2].copy_from_slice(&a.start_frame.to_le_bytes());
            row[2..4].copy_from_slice(&a.duration.to_le_bytes());
            row[4..6].copy_from_slice(&a.power.to_le_bytes());
            row[6] = a.reaction;
            row[7] = a.unk7;
            row[8] = a.guard_flags;
            row[9] = a.unblockable_flags;
            row[10] = a.unk10;
            row[11] = a.guard_knockback;
            row[12..16].copy_from_slice(&a.element_flags.to_le_bytes());
            // Byte 18 contains 4U-specific status flags without a GU mapping.
            let clean_status = a.status_flags & !0x00ff_0000;
            row[16..20].copy_from_slice(&clean_status.to_le_bytes());
            row[20..24].copy_from_slice(&a.raw_20_24);
            row[24] = a.status_amount;
            row[25] = a.shape_group;
            row[26] = a.unk26;
            row[27] = a.unk27;
            row[28] = a.unk28;
            row[29] = a.stun;
            row[30..32].copy_from_slice(&a.raw_30_32);
            out.extend_from_slice(&row);
        }
        Ok(out)
    }

    /// Encode all attack shape groups into GU `HTS\0` (`0x5653c1b0`, 48B/shape).
    pub fn encode_gu_hts(&self) -> Result<Vec<u8>> {
        let mut groups: Vec<Vec<Shape>> = Vec::with_capacity(self.shape_groups.len());
        for grp in &self.shape_groups {
            let mut out_grp = Vec::with_capacity(grp.len());
            for s in grp {
                let mut g = [0u8; 48];
                let j1 = if s.kind != 2 && s.joint1 == 0 {
                    u16::MAX
                } else {
                    s.joint1
                };
                g[0..2].copy_from_slice(&s.joint0.to_le_bytes());
                g[2..4].copy_from_slice(&j1.to_le_bytes());
                g[4..6].copy_from_slice(&s.kind.to_le_bytes());
                g[6..8].copy_from_slice(&s.unk6.to_le_bytes());
                g[8..10].copy_from_slice(&s.flags.to_le_bytes());
                g[10..12].copy_from_slice(&s.unk10.to_le_bytes());
                g[12..16].copy_from_slice(&s.radius.to_le_bytes());
                g[16..20].copy_from_slice(&s.p0[0].to_le_bytes());
                g[20..24].copy_from_slice(&s.p0[1].to_le_bytes());
                g[24..28].copy_from_slice(&s.p0[2].to_le_bytes());
                // +28..32 = 0.0f padding
                g[32..36].copy_from_slice(&s.p1[0].to_le_bytes());
                g[36..40].copy_from_slice(&s.p1[1].to_le_bytes());
                g[40..44].copy_from_slice(&s.p1[2].to_le_bytes());
                // +44..48 = 0.0f padding
                out_grp.push(g);
            }
            groups.push(out_grp);
        }
        ShapeGroups::new(groups).encode()
    }

    /// Encode GU `DTT\0` (`0x48e8ac29`) tuning table using authentic MH4U HP, staggers, and hitzones.
    pub fn encode_gu_dtt(&self) -> Result<Vec<u8>> {
        ensure!(
            self.base_hp > 0 && self.base_hp <= i32::MAX as u32,
            "invalid DTT base HP"
        );
        let mut dtt = vec![0u8; 56];
        dtt[..4].copy_from_slice(b"DTT\0");
        dtt[4..8].copy_from_slice(&20160620u32.to_le_bytes());
        dtt[18..53].fill(1);
        dtt[18..=20].fill(0);
        dtt[9] = u8::try_from(self.perception.len())?;
        dtt[10] = u8::try_from(self.distances.len())?;
        dtt.extend(self.base_hp.to_le_bytes());
        for part in &self.parts {
            for value in [
                part.stagger,
                part.unk2,
                part.unk4,
                part.sever_hp,
                part.break_count,
            ] {
                dtt.extend(value.to_le_bytes());
            }
        }
        if let Some(channels) = self.channels {
            dtt[8] = 2;
            dtt.extend(channels);
        }
        for bank in [&self.hitzones_normal, &self.hitzones_alt] {
            for hz in bank {
                dtt.extend(hz.values);
            }
        }
        for row in &self.perception {
            // GU inserts an extra word before the two distance limits.
            dtt.extend_from_slice(&row[..4]);
            dtt.extend([0; 4]);
            dtt.extend_from_slice(&row[4..]);
        }
        for row in &self.distances {
            dtt.extend(row);
        }
        // GU BADAC reads a separate initial targeting row before state selection.
        dtt.extend(
            self.distances
                .first()
                .context("missing initial threat distances")?,
        );
        for (i, row) in self.ailments.iter().enumerate() {
            if let Some(bytes) = row {
                dtt[36 + i] = 0;
                dtt.extend(bytes);
            }
        }
        dtt.extend(self.tuning);
        Ok(dtt)
    }
}

fn parse_body_rows(data: &[u8], start: usize, end: usize) -> Result<Vec<BodyShape>> {
    ensure!(start <= end && end <= data.len(), "invalid EMD body range");
    let mut rows = Vec::new();
    let mut o = start;
    while o + 44 <= end {
        let joint0 = u16_le(data, o)?;
        if joint0 == u16::MAX {
            break;
        }
        rows.push(BodyShape {
            joint0,
            joint1: u16_le(data, o + 2)?,
            kind: u16_le(data, o + 4)?,
            zone: u16_le(data, o + 6)?,
            part: u16_le(data, o + 8)?,
            flags: u16_le(data, o + 10)?,
            gate: u16_le(data, o + 12)?,
            pad: u16_le(data, o + 14)?,
            radius: f32_le(data, o + 16)?,
            p0: [
                f32_le(data, o + 20)?,
                f32_le(data, o + 24)?,
                f32_le(data, o + 28)?,
            ],
            p1: [
                f32_le(data, o + 32)?,
                f32_le(data, o + 36)?,
                f32_le(data, o + 40)?,
            ],
        });
        o += 44;
    }
    Ok(rows)
}

fn encode_bdd_rows(rows: &[BodyShape]) -> Result<Vec<u8>> {
    ensure!(!rows.is_empty(), "empty BDD body table");
    let mut out = Vec::with_capacity(16 + (rows.len() + 1) * 44);
    out.extend_from_slice(b"BDD\0\x19\x02\x11\x20");
    out.extend_from_slice(&(rows.len() as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    for r in rows {
        let j1 = if r.kind != 2 && r.joint1 == 0 {
            u16::MAX
        } else {
            r.joint1
        };
        out.extend_from_slice(&r.joint0.to_le_bytes());
        out.extend_from_slice(&j1.to_le_bytes());
        out.extend_from_slice(&r.kind.to_le_bytes());
        out.extend_from_slice(&r.zone.to_le_bytes());
        out.extend_from_slice(&r.part.to_le_bytes());
        out.extend_from_slice(&r.flags.to_le_bytes());
        out.extend_from_slice(&r.gate.to_le_bytes());
        out.extend_from_slice(&r.pad.to_le_bytes());
        out.extend_from_slice(&r.radius.to_le_bytes());
        for f in r.p0 {
            out.extend_from_slice(&f.to_le_bytes());
        }
        for f in r.p1 {
            out.extend_from_slice(&f.to_le_bytes());
        }
    }
    out.extend_from_slice(&u16::MAX.to_le_bytes());
    out.extend_from_slice(&u16::MAX.to_le_bytes());
    out.extend_from_slice(&[0u8; 40]);
    Ok(out)
}

fn parse_surface_sets(data: &[u8], dir_off: usize) -> Result<Vec<Vec<SurfaceStrip>>> {
    if dir_off == 0 {
        return Ok(Vec::new());
    }
    ensure!(
        dir_off >= 0xc0 && dir_off + 4 <= data.len(),
        "invalid EMD surface directory"
    );
    // EMD +0x28 points to a NULL-terminated array of u32 surface-set offsets.
    let mut set_offs = Vec::new();
    let mut cur = dir_off;
    loop {
        let off = u32_le(data, cur)? as usize;
        if off == 0 {
            break;
        }
        set_offs.push(off);
        cur += 4;
    }
    let mut sets = Vec::with_capacity(set_offs.len());
    for mut off in set_offs {
        ensure!(
            off >= 0xc0 && off + 12 <= data.len(),
            "invalid EMD surface set"
        );
        let mut strips = Vec::new();
        while off + 12 <= data.len() {
            let bone_id = u32_le(data, off)? as i32;
            if bone_id == -1 {
                break;
            }
            let vert_count = usize::from(data[off + 4]);
            let vert_off = u32_le(data, off + 8)? as usize;
            ensure!(
                vert_count >= 3 && vert_off + vert_count * 12 <= data.len(),
                "invalid EMD surface strip at 0x{off:x} (bone={bone_id}, verts={vert_count}, off=0x{vert_off:x})"
            );
            let mut vertices = Vec::with_capacity(vert_count);
            for v in 0..vert_count {
                let vo = vert_off + v * 12;
                vertices.push([
                    f32_le(data, vo)?,
                    f32_le(data, vo + 4)?,
                    f32_le(data, vo + 8)?,
                ]);
            }
            strips.push(SurfaceStrip { bone_id, vertices });
            off += 12;
        }
        ensure!(off + 12 <= data.len(), "missing EMD surface terminator");
        sets.push(strips);
    }
    Ok(sets)
}

// EMD +0x80 precedes the optional +0x84 table and the +0x88 draw groups.
fn break_rows(data: &[u8]) -> Result<Vec<BreakRow>> {
    let start = u32_le(data, 0x80)? as usize;
    if start == 0 {
        return Ok(Vec::new());
    }
    ensure!(start >= 0xc0, "invalid EMD break table offset");
    let end = [u32_le(data, 0x84)?, u32_le(data, 0x88)?]
        .into_iter()
        .filter(|&v| v != 0)
        .min()
        .map_or(data.len(), |v| v as usize);
    let table = data.get(start..end).context("invalid EMD break table")?;
    let mut rows = Vec::new();
    for row in table.as_chunks::<32>().0 {
        if row[0] == 0xff {
            return Ok(rows);
        }
        ensure!(row[0] < 8 && row[1] > 0, "invalid EMD break condition");
        rows.push(BreakRow {
            part: row[0],
            count: row[1],
            condition: row[4],
        });
    }
    anyhow::bail!("unterminated EMD break table")
}

#[test]
fn break_table_ends_before_draw_groups() {
    let mut data = vec![0; 0xc0 + 3 * 32];
    assert!(break_rows(&data).unwrap().is_empty());
    data[0x80..0x84].copy_from_slice(&0xc0u32.to_le_bytes());
    data[0x88..0x8c].copy_from_slice(&0x100u32.to_le_bytes());
    data[0xc0..0xc5].copy_from_slice(&[1, 3, 0, 4, 0x83]);
    data[0xe0] = 255;
    let rows = break_rows(&data).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        (rows[0].part, rows[0].count, rows[0].condition),
        (1, 3, 0x83)
    );
    data[0xe0..0xe2].copy_from_slice(&[2, 3]);
    data[0x100] = 255;
    assert!(break_rows(&data).is_err());
    data[0x84..0x88].copy_from_slice(&0xe0u32.to_le_bytes());
    data[0xe0] = 255;
    assert!(break_rows(&data).is_err());
}

/// 94C590 points to EMD+8C after skipping the eight-byte prefix. Only
/// kind 1 contributes to 9342B8. Other kinds describe separate callbacks.
fn look_joints(data: &[u8]) -> Result<Vec<mhgu_resource::dtp::LookJoint>> {
    let mut offset = u32_le(data, 0x8c)? as usize;
    if offset == 0 {
        return Ok(Vec::new());
    }
    ensure!(
        offset >= 0xc0 && offset.is_multiple_of(4),
        "invalid EMD tracking offset"
    );
    let next = u32_le(data, 0x90)? as usize;
    let data = if next == 0 {
        data
    } else {
        data.get(..next).context("invalid EMD tracking table end")?
    };
    let mut rows = Vec::new();
    loop {
        let row = record::<24>(data, offset)?;
        let joint = u32_le(&row, 0)?;
        if joint == u32::MAX {
            break;
        }
        if row[4] == 1 {
            rows.push(mhgu_resource::dtp::LookJoint {
                joint: u8::try_from(joint)?,
                index: u8::try_from(u32_le(&row, 8)?)?,
                limit: u16::try_from(u32_le(&row, 12)?)?,
            });
            ensure!(rows.len() <= 6, "too many tracking slots");
        }
        offset += 24;
    }
    Ok(rows)
}

#[test]
fn tracking_requires_a_terminator_and_kind_one() -> Result<()> {
    let mut b = vec![0u8; 0xc0 + 3 * 24];
    assert!(look_joints(&b)?.is_empty());
    b[0x8c] = 0x40;
    assert!(look_joints(&b).is_err());
    b[0x8c] = 0xc0;
    b[0xc0 + 24..0xc0 + 28].fill(255);
    assert!(look_joints(&b)?.is_empty());
    b[0xc0 + 24..0xc0 + 28].copy_from_slice(&103u32.to_le_bytes());
    b[0xc0 + 28] = 1;
    b[0xc0 + 36..0xc0 + 40].copy_from_slice(&364u32.to_le_bytes());
    assert!(look_joints(&b).is_err());
    b[0xc0 + 48..0xc0 + 52].fill(255);
    // The following table cannot supply a missing terminator.
    b[0x90] = 0xc0 + 48;
    assert!(look_joints(&b).is_err());
    b[0x90] = 0;
    let rows = look_joints(&b)?;
    assert_eq!(rows.len(), 1);
    assert_eq!((rows[0].joint, rows[0].index, rows[0].limit), (103, 0, 364));
    Ok(())
}

impl EmdFile {
    pub fn parse(data: &[u8]) -> Result<Self> {
        ensure!(
            data.len() >= 0xc0 && &data[..4] == b"emd\0",
            "expected MH4U emd\\0 header"
        );
        let body_off = u32_le(data, 0x20)? as usize;
        let cam_off = u32_le(data, 0x24)? as usize;
        let surf_off = u32_le(data, 0x28)? as usize;
        // MH4U 6894B8 skips the 8-byte file prefix. BBE8EC reads +76 from
        // that base: four XYZ offsets and a radius, identical to GU 17E26C.
        let sphere = |field| -> Result<[u8; 52]> {
            let offset = u32_le(data, field)? as usize;
            ensure!(offset >= 0xc0, "missing EMD sphere at {field:#x}");
            let row = record::<52>(data, offset)?;
            ensure!(
                row.as_chunks::<4>()
                    .0
                    .iter()
                    .all(|v| f32::from_le_bytes(*v).is_finite())
                    && f32_le(&row, 48)? > 0.0,
                "invalid EMD sphere at {field:#x}"
            );
            Ok(row)
        };
        let recognition_off = u32_le(data, 0x58)? as usize;
        ensure!(recognition_off >= 0xc0, "missing EMD recognition timers");
        let scale = f32_le(data, 12)?;
        ensure!(scale.is_finite() && scale > 0., "invalid EMD scale");
        ensure!(
            body_off >= 0xc0 && (cam_off == 0 || cam_off >= 0xc0),
            "invalid EMD body directory"
        );
        // The two tables may alias. +30 is a scalar, not a directory entry.
        let offsets = (0x20..=0x54)
            .step_by(4)
            .filter(|&off| off != 0x30)
            .map(|off| u32_le(data, off).map(|addr| addr as usize))
            .collect::<Result<Vec<_>>>()?;
        let end = |start| {
            offsets
                .iter()
                .copied()
                .filter(|&off| off > start)
                .min()
                .unwrap_or(data.len())
        };
        let body = parse_body_rows(data, body_off, end(body_off))?;
        let camera_body = if cam_off != 0 {
            parse_body_rows(data, cam_off, end(cam_off))?
        } else {
            Vec::new()
        };
        let surface_sets = parse_surface_sets(data, surf_off)?;
        Ok(Self {
            breaks: break_rows(data)?,
            tracking: look_joints(data)?,
            push_priority: data[0x10],
            push_sphere: sphere(0x54)?,
            wall_sphere: sphere(0x50)?,
            scale,
            area_priority: data[0x11],
            recognition: record(data, recognition_off)?,
            body,
            camera_body,
            surface_sets,
        })
    }

    /// GU 538BC reads the actor push sphere between the wall and recognition rows.
    pub fn encode_gu_dtb(&self, shiny_count: u8) -> Vec<u8> {
        let mut data = b"DTB\0".to_vec();
        data.extend(0x1502_2601u32.to_le_bytes());
        let mut sections = [0u8; 13];
        sections[0] = 16; // 16 direction/yaw pairs
        sections[9] = 2; // 2 wall rows (set 103 reads row 1)
        sections[10] = 1; // 712E8 must return a row even before the first action tick.
        sections[11] = 1; // 1 recognition row
        sections[12] = u8::from(shiny_count != 0);
        data.extend(sections);
        data.extend(self.scale.to_le_bytes());
        // MH4U BBE244 and GU 17CBF0 skip pairs when both have the special priority.
        let priority = match self.push_priority {
            9 => 11,
            value => value,
        };
        data.extend([priority, self.area_priority, 0, 0]);
        data.extend(0x02u32.to_le_bytes()); // enable part stagger thresholds
        data.extend([0u8; 21]);
        // 538BC reads this optional byte before the wall spheres. GU 71340
        // exposes the quota only when the matching PSB rows were supplied.
        if shiny_count != 0 {
            data.push(shiny_count);
        }
        data.extend(self.wall_sphere);
        data.extend(self.wall_sphere);
        data.extend(self.push_sphere);
        data.extend(self.recognition);
        data.extend([0u8; 32]);
        data
    }

    pub fn encode_gu_bdd(&self) -> Result<Vec<u8>> {
        encode_bdd_rows(&self.body)
    }

    pub fn encode_gu_camera_bdd(&self) -> Result<Vec<u8>> {
        encode_bdd_rows(&self.camera_body)
    }

    /// Convert all walkable triangle strips in `surface_sets[set_index]` into per-bone
    /// GU `SBC\xff` ground collision meshes (one SBC per unique `bone_id`).
    pub fn encode_bone_surface_sbcs(&self, set_index: usize) -> Result<Vec<(i32, Vec<u8>)>> {
        let Some(strips) = self.surface_sets.get(set_index) else {
            return Ok(Vec::new());
        };
        let mut by_bone: BTreeMap<i32, Vec<CollisionTriangle>> = BTreeMap::new();
        for strip in strips {
            let entry = by_bone.entry(strip.bone_id).or_default();
            for i in 0..strip.vertices.len().saturating_sub(2) {
                let (a, b, c) = if i % 2 == 0 {
                    (
                        strip.vertices[i],
                        strip.vertices[i + 1],
                        strip.vertices[i + 2],
                    )
                } else {
                    (
                        strip.vertices[i],
                        strip.vertices[i + 2],
                        strip.vertices[i + 1],
                    )
                };
                // Emit both windings so bone-attached walkable back/head strips always accept
                // downward raycasts regardless of animated bone roll (matching MH4U 681C84).
                entry.push(CollisionTriangle {
                    v: [a, b, c],
                    surface_attr: GROUND_SURFACE_ATTR,
                });
                entry.push(CollisionTriangle {
                    v: [a, c, b],
                    surface_attr: GROUND_SURFACE_ATTR,
                });
            }
        }
        let mut out = Vec::with_capacity(by_bone.len());
        for (bone_id, tris) in by_bone {
            if !tris.is_empty() {
                out.push((bone_id, build_sbc(&tris, GROUND_STAGE_STONE)?));
            }
        }
        Ok(out)
    }
}
