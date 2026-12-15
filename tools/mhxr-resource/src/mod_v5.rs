//! Decode skinned MHXR MOD v5 meshes with 64-bit offsets and 24/28-byte vertices.
//! Author / Credit: knivesphere (Bilibili / B站ID: knivesphere)
use anyhow::{Context, Result, ensure};
use glam::{Mat4, Vec2, Vec3};
use mhgu_resource::model::{Bone, Vertex};

use crate::read::{f32_le, i16_le, u16_le, u32_le, u64_le};

fn mat4_le(b: &[u8], at: usize) -> Result<Mat4> {
    let mut cols = [0f32; 16];
    for (i, c) in cols.iter_mut().enumerate() {
        *c = f32_le(b, at + 4 * i)?;
    }
    Ok(Mat4::from_cols_array(&cols))
}

pub struct Model<'a> {
    data: &'a [u8],
    mesh_off: usize,
    mesh_cnt: usize,
    vbuf_off: usize,
    ibuf_off: usize,
    bmin: Vec3,
    box_scale: f32,
    materials: Vec<String>,
    bones: Vec<Bone>,
}

pub struct Mesh {
    pub vertices: Vec<Vertex>,
    /// Local indices with 0xffff strip restarts.
    pub indices: Vec<u16>,
}

impl<'a> Model<'a> {
    pub fn parse(data: &'a [u8]) -> Result<Self> {
        ensure!(
            data.len() >= 0xA0 && &data[..4] == b"MOD\0" && u16_le(data, 4)? == 5,
            "expected MHXR MOD v5"
        );
        let bone_cnt = u16_le(data, 6)? as usize;
        let mesh_cnt = u16_le(data, 8)? as usize;
        let mat_cnt = u16_le(data, 10)? as usize;

        let bone_off = u64_le(data, 0x28)?;
        let mat_off = u64_le(data, 0x38)?;
        let mesh_off = u64_le(data, 0x40)?;
        let vbuf_off = u64_le(data, 0x48)?;
        let ibuf_off = u64_le(data, 0x50)?;

        for offset in [bone_off, mat_off, mesh_off, vbuf_off, ibuf_off] {
            ensure!(offset <= data.len(), "MOD section offset out of bounds");
        }
        let bmin = Vec3::new(
            f32_le(data, 0x70)?,
            f32_le(data, 0x74)?,
            f32_le(data, 0x78)?,
        );
        let bmax = Vec3::new(
            f32_le(data, 0x80)?,
            f32_le(data, 0x84)?,
            f32_le(data, 0x88)?,
        );

        // Parse bones: bone_cnt*24 (info) + bone_cnt*64 (local) + bone_cnt*64 (invBind scaled by box_scale)
        let local_base = bone_off + bone_cnt * 24;
        let invbind_base = local_base + bone_cnt * 64;
        ensure!(
            (1..=256).contains(&bone_cnt),
            "expected a skinned MOD with byte bone indices"
        );
        let box_scale = {
            let m0 = mat4_le(data, invbind_base)?;
            let s = m0.x_axis.length();
            if s > 1e-3 && s.is_finite() {
                s
            } else {
                (bmax - bmin).max_element().max(1.0)
            }
        };

        let mut bones: Vec<Bone> = Vec::with_capacity(bone_cnt);
        for b in 0..bone_cnt {
            let parent_raw = data[bone_off + b * 24 + 1];
            let parent = if parent_raw == 255 {
                None
            } else {
                ensure!((parent_raw as usize) < b, "non-topological bone parent");
                Some(parent_raw)
            };
            let local = mat4_le(data, local_base + b * 64)?;
            let world = match parent {
                None => local,
                Some(p) => bones[p as usize].world * local,
            };
            bones.push(Bone {
                parent,
                local,
                world,
            });
        }

        ensure!(
            mesh_off
                .checked_add(mesh_cnt * 56)
                .is_some_and(|end| end <= data.len()),
            "short MOD mesh directory"
        );
        let mut materials = Vec::with_capacity(mat_cnt);
        for i in 0..mat_cnt {
            let start = mat_off + i * 128;
            let slice = data
                .get(start..start + 128)
                .context("short MOD material table")?;
            let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
            materials.push(String::from_utf8_lossy(&slice[..end]).into_owned());
        }

        Ok(Self {
            data,
            mesh_off,
            mesh_cnt,
            vbuf_off,
            ibuf_off,
            bmin,
            box_scale,
            materials,
            bones,
        })
    }

    pub fn bones(&self) -> &[Bone] {
        &self.bones
    }

    pub fn into_bones(self) -> Vec<Bone> {
        self.bones
    }

    pub fn mesh_count(&self) -> usize {
        self.mesh_cnt
    }

    pub fn material(&self, index: usize) -> Result<&str> {
        ensure!(index < self.mesh_cnt, "mesh index out of range");
        let material = u16_le(self.data, self.mesh_off + index * 56 + 4)? >> 12;
        Ok(self
            .materials
            .get(usize::from(material))
            .map_or("", String::as_str))
    }

    /// Decode only selected meshes. Other material passes can use different vertex formats.
    pub fn mesh(&self, m: usize) -> Result<Option<Mesh>> {
        ensure!(m < self.mesh_cnt, "mesh index out of range");
        let Self { data, bones, .. } = self;
        let (mesh_off, vbuf_off, ibuf_off) = (self.mesh_off, self.vbuf_off, self.ibuf_off);
        let (bmin, box_scale) = (self.bmin, self.box_scale);
        let mo = mesh_off + m * 56;
        let vcnt = u16_le(data, mo + 2)? as usize;
        let stride = data[mo + 10] as usize;
        let vert_base = u32_le(data, mo + 12)? as usize;
        let vert_byte_off = u32_le(data, mo + 16)? as usize;
        let vfmt = u32_le(data, mo + 20)?;
        let idx_start = u32_le(data, mo + 24)? as usize;
        let idx_cnt = u32_le(data, mo + 28)? as usize;

        if vcnt == 0 || idx_cnt < 3 {
            return Ok(None);
        }

        ensure!(
            matches!(stride, 24 | 28),
            "unsupported MOD v5 vertex stride={stride} vfmt=0x{vfmt:08x}"
        );
        let mut vertices = Vec::with_capacity(vcnt);
        // Explicit byte offsets use local indices. Other meshes index the shared vertex buffer.
        let mesh_vbuf_start = if vert_byte_off != 0 {
            vbuf_off + vert_byte_off
        } else {
            vbuf_off + vert_base * stride
        };

        ensure!(
            mesh_vbuf_start
                .checked_add(vcnt * stride)
                .is_some_and(|end| end <= data.len()),
            "short MOD vertices"
        );
        for i in 0..vcnt {
            let vo = mesh_vbuf_start + i * stride;
            let px = bmin.x + (f32::from(u16_le(data, vo)?) / 32767.0) * box_scale;
            let py = bmin.y + (f32::from(u16_le(data, vo + 2)?) / 32767.0) * box_scale;
            let pz = bmin.z + (f32::from(u16_le(data, vo + 4)?) / 32767.0) * box_scale;
            let pos = Vec3::new(px, py, pz);

            let nx = (data[vo + 8] as i8) as f32 / 127.0;
            let ny = (data[vo + 9] as i8) as f32 / 127.0;
            let nz = (data[vo + 10] as i8) as f32 / 127.0;
            let normal = Vec3::new(nx, ny, nz).normalize_or_zero();

            let (uv, v_bones, v_weights) = match stride {
                24 => {
                    let b0 = data[vo + 12].min((bones.len() - 1) as u8);
                    let u = f32::from(i16_le(data, vo + 16)?) / 1024.0;
                    let v = f32::from(i16_le(data, vo + 18)?) / 1024.0;
                    (Vec2::new(u, v), [b0; 4], [1.0, 0.0, 0.0, 0.0])
                }
                28 => {
                    let mut bs = [0u8; 4];
                    let mut ws = [0f32; 4];
                    let mut sum = 0f32;
                    for k in 0..4 {
                        bs[k] = data[vo + 16 + k].min((bones.len() - 1) as u8);
                        ws[k] = f32::from(data[vo + 20 + k]) / 255.0;
                        sum += ws[k];
                    }
                    if sum <= 1e-4 {
                        ws = [1.0, 0.0, 0.0, 0.0];
                    } else {
                        for w in &mut ws {
                            *w /= sum;
                        }
                    }
                    let u = f32::from(i16_le(data, vo + 24)?) / 1024.0;
                    let v = f32::from(i16_le(data, vo + 26)?) / 1024.0;
                    (Vec2::new(u, v), bs, ws)
                }
                _ => unreachable!(),
            };

            vertices.push(Vertex {
                position: pos,
                normal: if normal == Vec3::ZERO {
                    Vec3::Y
                } else {
                    normal
                },
                uv,
                tangent: Vec3::ZERO,
                bitangent: Vec3::ZERO,
                bones: v_bones,
                weights: v_weights,
            });
        }

        let idx_base_vert = if vert_byte_off != 0 { 0 } else { vert_base };
        let mut indices = Vec::new();
        for k in 0..idx_cnt {
            let io = ibuf_off + (idx_start + k) * 2;
            let val = u16_le(data, io)?;
            if val == 0xFFFF {
                indices.push(0xFFFF);
            } else {
                let local = (val as usize)
                    .checked_sub(idx_base_vert)
                    .with_context(|| format!("index {val} < base {idx_base_vert} in mesh {m}"))?;
                ensure!(local < vcnt, "index {local} >= vcnt {vcnt} in mesh {m}");
                indices.push(local as u16);
            }
        }
        Ok(Some(Mesh { vertices, indices }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // A single root, an additive material and a three-vertex strip with a restart.
    // No auxiliary joints or material filtering belong in the decoder.
    fn sample(stride: usize) -> Vec<u8> {
        let mut data = vec![0; 0x200 + 3 * stride + 8];
        data[..12].copy_from_slice(b"MOD\0\x05\0\x01\0\x01\0\x01\0");
        let ib = 0x200 + 3 * stride;
        for (slot, offset) in [
            (0x28, 0xa0),
            (0x38, 0x140),
            (0x40, 0x1c0),
            (0x48, 0x200),
            (0x50, ib),
        ] {
            data[slot..slot + 8].copy_from_slice(&(offset as u64).to_le_bytes());
        }
        data[0xa1] = 255;
        data[0x140..0x148].copy_from_slice(b"glow_add");
        data[0x1c2] = 3;
        data[0x1ca] = stride as u8;
        data[0x1dc] = 4;
        data[ib..].copy_from_slice(&[0, 0, 1, 0, 2, 0, 255, 255]);
        data
    }

    #[test]
    fn retains_original_joints_material_and_strip() -> Result<()> {
        for stride in [24, 28] {
            let bytes = sample(stride);
            let model = Model::parse(&bytes)?;
            assert_eq!(model.bones().len(), 1);
            assert_eq!(model.mesh_count(), 1);
            assert_eq!(model.material(0)?, "glow_add");
            let mesh = model.mesh(0)?.unwrap();
            assert_eq!(mesh.vertices.len(), 3);
            assert_eq!(mesh.indices, [0, 1, 2, 0xffff]);
            assert!(model.mesh(1).is_err());
        }
        Ok(())
    }

    #[test]
    fn rejects_short_selected_mesh() -> Result<()> {
        let mut bytes = sample(24);
        bytes.pop();
        let model = Model::parse(&bytes)?;
        assert_eq!(model.material(0)?, "glow_add");
        assert!(model.mesh(0).is_err());
        Ok(())
    }
}
