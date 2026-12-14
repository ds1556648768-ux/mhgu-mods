//! MH4U 3DS `etd\0` (`0x3d8bbbac`) and `emd\0` (`0x0a0e48d4`) monster combat-table
//! parsers and MHGU (`BDD`, `HDE`, `HTS`, `DTB`, `DTT`, `DTP`) encoders.
use crate::{f32_le, u16_le, u32_le};
use anyhow::{Result, ensure};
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

#[derive(Clone, Copy, Debug)]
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

#[derive(Clone, Copy, Debug)]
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
pub struct EmdFile {
    pub body: Vec<BodyShape>,
    pub camera_body: Vec<BodyShape>,
    pub surface_sets: Vec<Vec<SurfaceStrip>>,
}

impl EtdFile {
    pub fn parse(data: &[u8]) -> Result<Self> {
        ensure!(
            data.len() >= 0xa0 && &data[..4] == b"etd\0",
            "expected MH4U etd\\0 header"
        );
        let n_groups = usize::from(u16_le(data, 0x0a)?);
        let n_attacks = u32_le(data, 0x0c)? as usize;
        let base_hp = u32_le(data, 0x10)?;
        let parts_off = u32_le(data, 0x14)? as usize;
        let hz0_off = u32_le(data, 0x1c)? as usize;
        let hz1_off = u32_le(data, 0x20)? as usize;
        let grp_tbl_off = u32_le(data, 0x6c)? as usize;
        let atk_off = u32_le(data, 0x70)? as usize;

        ensure!(
            parts_off + 80 <= data.len() && hz0_off + 80 <= data.len(),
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
        let hitzones_alt = if hz1_off != 0 && hz1_off + 80 <= data.len() {
            read_hz(hz1_off)?
        } else {
            hitzones_normal
        };

        ensure!(
            atk_off + n_attacks * 40 <= data.len(),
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
            grp_tbl_off + n_groups * 4 <= data.len(),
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
            let end = offs[gi + 1].min(data.len());
            ensure!(start <= end, "unsorted MH4U ETD shape offsets");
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
                    p0: [f32_le(data, o + 16)?, f32_le(data, o + 20)?, f32_le(data, o + 24)?],
                    p1: [f32_le(data, o + 28)?, f32_le(data, o + 32)?, f32_le(data, o + 36)?],
                });
                o += 40;
            }
            shape_groups.push(shapes);
        }

        Ok(Self {
            base_hp,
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
            // Clear MH4U frenzy flag bit in byte 18 while preserving status bits 0..15 & byte 19.
            let clean_status = a.status_flags & !0x00ff_0000;
            row[16..20].copy_from_slice(&clean_status.to_le_bytes());
            row[20..24].copy_from_slice(&a.raw_20_24);
            row[24] = a.status_amount;
            row[25] = a.shape_group;
            row[26] = a.unk26;
            row[27] = a.unk27;
            row[28] = if a.power == 0 {
                254
            } else {
                ((a.power / 7) as u8).clamp(4, 20)
            };
            row[29] = a.stun;
            row[30] = a.raw_30_32[0];
            row[31] = match a.power {
                0..=34 => 0,
                35..=54 => 3,
                55..=74 => 4,
                75..=94 => 5,
                _ => 6,
            };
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
    pub fn encode_gu_dtt(
        &self,
        base_hp_override: Option<i32>,
        cut_part: Option<(u8, u16)>,
        blast: Option<(i16, i16, i16, i16)>, // (initial, step, max, damage)
    ) -> Result<Vec<u8>> {
        let hp = base_hp_override.unwrap_or(self.base_hp as i32);
        ensure!(hp > 0, "invalid DTT base HP");
        let mut dtt = vec![0u8; 56];
        dtt[..4].copy_from_slice(b"DTT\0");
        dtt[4..8].copy_from_slice(&2016_0620u32.to_le_bytes());
        dtt[18..53].fill(1);
        dtt[18] = 0; // base section present
        dtt[9] = 1; // 1 perception row
        dtt.extend_from_slice(&hp.to_le_bytes());

        for (idx, p) in self.parts.iter().enumerate() {
            dtt.extend_from_slice(&(p.stagger as i16).to_le_bytes());
            if let Some((cp, sever)) = cut_part
                && cp as usize == idx
            {
                dtt.extend_from_slice(&[1, 0, 1, 255]);
                dtt.extend_from_slice(&(sever as i16).to_le_bytes());
                dtt.extend_from_slice(&[0; 2]);
            } else {
                dtt.extend_from_slice(&[0; 8]);
            }
        }
        if cut_part.is_some() {
            dtt[8] = 3;
            dtt.extend_from_slice(&[1, 255, 255]);
        }

        for bank in [&self.hitzones_normal, &self.hitzones_alt] {
            for hz in bank {
                dtt.extend_from_slice(&hz.values);
            }
        }

        // Arena-wide perception row so giant boss immediately acquires hunters in Speartip Crag.
        let mut eye = [0u8; 32];
        eye[0..4].copy_from_slice(&u32::MAX.to_le_bytes());
        eye[12..16].copy_from_slice(&20000.0f32.to_le_bytes());
        eye[16..20].copy_from_slice(&8000.0f32.to_le_bytes());
        eye[20..24].copy_from_slice(&8000.0f32.to_le_bytes());
        eye[24..26].copy_from_slice(&180u16.to_le_bytes());
        dtt.extend_from_slice(&eye);

        // Targeting distances (flags 19/20 enabled).
        dtt[19] = 0;
        dtt[20] = 0;
        for d in [1500.0f32, 3500.0, 6000.0, 12000.0] {
            dtt.extend_from_slice(&d.to_le_bytes());
        }

        // Optional Blast ailment (flag 44).
        if let Some((init, step, max, dmg)) = blast {
            dtt[44] = 0;
            for v in [init, 0, 0, 0, step, max, dmg] {
                dtt.extend_from_slice(&v.to_le_bytes());
            }
        }
        dtt.extend_from_slice(&[0; 20]);
        Ok(dtt)
    }

    /// Encode GU `DTB\0` (`0x59d9c3da`, version `0x15022601`) base parameters matching GU `0x538BC`.
    pub fn encode_gu_dtb(recognition_frames: i16, push_priority: u8, wall_radius: f32) -> Vec<u8> {
        let mut data = b"DTB\0".to_vec();
        data.extend(0x1502_2601u32.to_le_bytes());
        let mut sections = [0u8; 13];
        sections[0] = 16; // 16 direction/yaw pairs
        sections[9] = 2; // 2 wall rows (set 103 reads row 1)
        sections[10] = 0; // no actor push sphere (giant boss uses camera_body + dynamic SBC)
        sections[11] = 1; // 1 recognition row
        data.extend(sections);
        data.extend(1.0f32.to_le_bytes());
        data.extend([push_priority, 1, 0, 0]);
        data.extend(0x02u32.to_le_bytes()); // enable part stagger thresholds
        data.extend([0u8; 21]);
        let mut wall_row = [0u8; 52];
        wall_row[48..52].copy_from_slice(&wall_radius.to_le_bytes());
        data.extend(wall_row);
        data.extend(wall_row);
        data.extend(recognition_frames.to_le_bytes());
        data.extend([0u8; 2]);
        data.extend([0u8; 32]);
        data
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
            p0: [f32_le(data, o + 20)?, f32_le(data, o + 24)?, f32_le(data, o + 28)?],
            p1: [f32_le(data, o + 32)?, f32_le(data, o + 36)?, f32_le(data, o + 40)?],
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
    if dir_off == 0 || dir_off + 4 > data.len() {
        return Ok(Vec::new());
    }
    // EMD +0x28 points to a NULL-terminated array of u32 surface-set offsets.
    let mut set_offs = Vec::new();
    let mut cur = dir_off;
    while cur + 4 <= data.len() {
        let off = u32_le(data, cur)? as usize;
        if off == 0 {
            break;
        }
        set_offs.push(off);
        cur += 4;
    }
    let mut sets = Vec::with_capacity(set_offs.len());
    for mut off in set_offs {
        if off + 12 > data.len() {
            sets.push(Vec::new());
            continue;
        }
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
                vertices.push([f32_le(data, vo)?, f32_le(data, vo + 4)?, f32_le(data, vo + 8)?]);
            }
            strips.push(SurfaceStrip { bone_id, vertices });
            off += 12;
        }
        sets.push(strips);
    }
    Ok(sets)
}

impl EmdFile {
    pub fn parse(data: &[u8]) -> Result<Self> {
        ensure!(
            data.len() >= 0x40 && &data[..4] == b"emd\0",
            "expected MH4U emd\\0 header"
        );
        let body_off = u32_le(data, 0x20)? as usize;
        let cam_off = u32_le(data, 0x24)? as usize;
        let surf_off = u32_le(data, 0x28)? as usize;
        let body = parse_body_rows(data, body_off, cam_off)?;
        let camera_body = if cam_off != 0 && surf_off > cam_off {
            parse_body_rows(data, cam_off, surf_off)?
        } else {
            Vec::new()
        };
        let surface_sets = parse_surface_sets(data, surf_off)?;
        Ok(Self {
            body,
            camera_body,
            surface_sets,
        })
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
                    (strip.vertices[i], strip.vertices[i + 1], strip.vertices[i + 2])
                } else {
                    (strip.vertices[i], strip.vertices[i + 2], strip.vertices[i + 1])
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
