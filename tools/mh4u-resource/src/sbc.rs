//! MH4U 3DS `SBC\xff` (version `2010091000`) collision reader and GU `SBC\xff` converter.
use crate::{f32_le, u16_le, u32_le};
use anyhow::{Result, ensure};
use mhgu_resource::sbc::{SbcObjectGroup, StageCollisionTriangle, build_sbc_groups};

pub const MH4U_SBC_VERSION: u32 = 2010_0910_00;

#[derive(Clone, Copy, Debug)]
pub struct SbcFace {
    pub normal: [f32; 3],
    pub v: [u16; 3],
    pub stage_index: u16,
    pub special: u32,
    pub surface_attr: u32,
}

#[derive(Clone, Debug)]
pub struct SbcObject {
    pub group_id: u32,
    pub faces: Vec<SbcFace>,
    pub vertices: Vec<[f32; 3]>,
}

#[derive(Clone, Debug)]
pub struct SbcFile {
    pub objects: Vec<SbcObject>,
    pub stage_attrs: Vec<[u32; 8]>,
}

impl SbcFile {
    pub fn parse(data: &[u8]) -> Result<Self> {
        ensure!(
            data.len() >= 72 && &data[..4] == b"SBC\xff",
            "expected MH4U SBC\\xff header"
        );
        let version = u32_le(data, 4)?;
        ensure!(
            version == MH4U_SBC_VERSION,
            "expected MH4U SBC version {MH4U_SBC_VERSION}, got {version}"
        );
        let obj_count = usize::from(u16_le(data, 16)?);
        let stage_count = usize::from(u16_le(data, 18)?);
        let pair_count = u32_le(data, 20)? as usize;
        let face_count = u32_le(data, 24)? as usize;
        let vert_count = u32_le(data, 28)? as usize;

        let obj_off = 72usize;
        let pair_off = obj_off + obj_count * 72;
        let face_off = pair_off + pair_count * 10;
        let vert_off = face_off + face_count * 32;
        let stage_off = vert_off + vert_count * 16;
        ensure!(
            stage_off + stage_count * 32 <= data.len(),
            "truncated MH4U SBC tables"
        );

        let mut all_verts = Vec::with_capacity(vert_count);
        for i in 0..vert_count {
            let vo = vert_off + i * 16;
            all_verts.push([f32_le(data, vo)?, f32_le(data, vo + 4)?, f32_le(data, vo + 8)?]);
        }

        let mut stage_attrs = Vec::with_capacity(stage_count);
        for i in 0..stage_count {
            let so = stage_off + i * 32;
            let mut row = [0u32; 8];
            for (k, slot) in row.iter_mut().enumerate() {
                *slot = u32_le(data, so + k * 4)?;
            }
            stage_attrs.push(row);
        }

        let mut objects = Vec::with_capacity(obj_count);
        for i in 0..obj_count {
            let oo = obj_off + i * 72;
            let _pair_start = u32_le(data, oo + 0x2c)? as usize;
            let _pair_cnt = u32_le(data, oo + 0x30)? as usize;
            let f_start = u32_le(data, oo + 0x34)? as usize;
            let f_cnt = u32_le(data, oo + 0x38)? as usize;
            let v_start = u32_le(data, oo + 0x3c)? as usize;
            let v_cnt = u32_le(data, oo + 0x40)? as usize;
            let group_id = u32_le(data, oo + 0x44)?;

            ensure!(
                f_start + f_cnt <= face_count && v_start + v_cnt <= vert_count,
                "SBC object {i} face/vertex range out of bounds"
            );
            let vertices = all_verts[v_start..v_start + v_cnt].to_vec();
            let mut faces = Vec::with_capacity(f_cnt);
            for fi in 0..f_cnt {
                let fo = face_off + (f_start + fi) * 32;
                let normal = [f32_le(data, fo)?, f32_le(data, fo + 4)?, f32_le(data, fo + 8)?];
                let v0 = u16_le(data, fo + 12)?;
                let v1 = u16_le(data, fo + 14)?;
                let v2 = u16_le(data, fo + 16)?;
                let stage_index = u16_le(data, fo + 18)?;
                let special = u32_le(data, fo + 20)?;
                let surface_attr = u32_le(data, fo + 24)?;
                ensure!(
                    usize::from(v0) < v_cnt
                        && usize::from(v1) < v_cnt
                        && usize::from(v2) < v_cnt,
                    "SBC object {i} face {fi} local vertex out of bounds"
                );
                ensure!(
                    usize::from(stage_index) < stage_count,
                    "SBC object {i} face {fi} stage_index {stage_index} out of bounds"
                );
                faces.push(SbcFace {
                    normal,
                    v: [v0, v1, v2],
                    stage_index,
                    special,
                    surface_attr,
                });
            }
            objects.push(SbcObject {
                group_id,
                faces,
                vertices,
            });
        }

        Ok(Self {
            objects,
            stage_attrs,
        })
    }

    /// Rebuild this MH4U SBC as a clean GU `SBC\xff` v2015021600 binary, preserving all
    /// object `group_id`s, triangle winding, surface attributes, and cleaned `StageAttr` rows.
    pub fn to_gu_sbc(&self) -> Result<Vec<u8>> {
        // Zero trailing pointer/pad words (words 3..8) in StageAttr rows to match GU SBC codecs.
        let cleaned_attrs: Vec<[u32; 8]> = self
            .stage_attrs
            .iter()
            .map(|r| [r[0], r[1], r[2], 0, 0, 0, 0, 0])
            .collect();

        let mut per_obj_tris: Vec<(u32, Vec<StageCollisionTriangle>)> =
            Vec::with_capacity(self.objects.len());
        for obj in &self.objects {
            let mut tris = Vec::with_capacity(obj.faces.len());
            for f in &obj.faces {
                tris.push(StageCollisionTriangle {
                    v: [
                        obj.vertices[usize::from(f.v[0])],
                        obj.vertices[usize::from(f.v[1])],
                        obj.vertices[usize::from(f.v[2])],
                    ],
                    stage_index: f.stage_index,
                    surface_attr: f.surface_attr,
                });
            }
            if !tris.is_empty() {
                per_obj_tris.push((obj.group_id, tris));
            }
        }
        let groups: Vec<SbcObjectGroup<'_>> = per_obj_tris
            .iter()
            .map(|(gid, tris)| SbcObjectGroup {
                group_id: *gid,
                triangles: tris,
            })
            .collect();
        build_sbc_groups(&groups, &cleaned_attrs)
    }
}
