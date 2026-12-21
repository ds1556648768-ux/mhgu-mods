//! MH4U 3DS `MOD\0` v0xE6 parser (static stage/prop/effect models and skinned monster models).
use crate::{cstr_at, f32_le, u16_le, u32_le};
use anyhow::{Context, Result, bail, ensure};
use glam::{Mat4, Vec2, Vec3, Vec4};

pub const DECL_STATIC_PNU: u32 = 0x8291_7009; // 24B: pos(3f), norm(4i8), uv(2f)
pub const DECL_STATIC_PNUC: u32 = 0x59dc_400b; // 28B: + rgba(4u8)
pub const DECL_STATIC_PNUCX: u32 = 0x3f78_800c; // 32B: + extra(4u8)
pub const DECL_SKINNED_4WT: u32 = 0x01b3_6016; // 36B: norm_pos(3f), norm(4i8), uv(2f), j0,j1,w0,w1,pad4,j2,j3,w2,w3

pub const DECL_STATIC_TANGENT: u32 = 0x6180_300a;
pub const DECL_SKINNED_2WT: u32 = 0xd678_4014;
pub const DECL_SKINNED_TANGENT: u32 = 0xf606_f017;
pub const DECL_SKINNED_UV2: u32 = 0x866b_6018;
pub const DECL_SKINNED_COLOR: u32 = 0xce5a_801c;

#[derive(Clone, Copy, Debug)]
pub struct BoneRecord {
    pub id: u8,
    pub parent: Option<u8>,
    pub mirror: u8,
    pub local: Mat4,
    pub stored_inv_bind: Mat4,
    pub world: Mat4,
}

#[derive(Clone, Debug)]
pub struct ModVertex {
    pub position: Vec3,
    pub normal: Vec3,
    /// Signed tangent XYZ and bitangent handedness. Zero for layouts without it.
    pub tangent: Vec4,
    /// GU sampling coordinates. Only model UVs change origin, never UI atlas texels.
    pub uv: Vec2,
    pub color: [u8; 4],
    /// Physical bone indices (already expanded through the mesh bone palette if skinned).
    pub bones: [u8; 4],
    pub weights: [f32; 4],
}

#[derive(Clone, Debug)]
pub struct ModMesh {
    /// Render pass mask from the first halfword of the 48-byte draw row.
    pub pass_mask: u16,
    pub group_id: u16,
    pub material_index: u16,
    pub mesh_id: u16,
    pub vertex_decl: u32,
    pub vertices: Vec<ModVertex>,
    /// The second coordinate set is present only on 44-byte draws.
    pub secondary_uv: Vec<Vec2>,
    /// Local triangle-strip indices (`0xffff` restarts strip).
    pub strip_indices: Vec<u16>,
}

#[derive(Clone, Debug)]
pub struct ModFile {
    pub sphere: [f32; 4],
    pub bbox_min: Vec3,
    pub bbox_max: Vec3,
    pub bones: Vec<BoneRecord>,
    pub bone_remap: [u8; 256],
    pub group_ids: Vec<u32>,
    pub material_names: Vec<String>,
    pub meshes: Vec<ModMesh>,
}

fn mat4_le(b: &[u8], off: usize) -> Result<Mat4> {
    let mut cols = [0.0f32; 16];
    for (i, slot) in cols.iter_mut().enumerate() {
        *slot = f32_le(b, off + i * 4)?;
    }
    Ok(Mat4::from_cols_array(&cols))
}

impl ModFile {
    pub fn parse(data: &[u8]) -> Result<Self> {
        ensure!(
            data.len() >= 0x80 && &data[..4] == b"MOD\0",
            "expected MH4U MOD\\0 header"
        );
        let version = u16_le(data, 4)?;
        ensure!(
            version == 0xe6,
            "expected MH4U MOD version 0xE6, got 0x{version:x}"
        );
        let bone_count = usize::from(u16_le(data, 6)?);
        let mesh_count = usize::from(u16_le(data, 8)?);
        let mat_count = usize::from(u16_le(data, 10)?);
        let _vert_count = u32_le(data, 12)? as usize;
        let _idx_count = u32_le(data, 16)? as usize;
        let vb_size = u32_le(data, 24)? as usize;
        let group_count = u32_le(data, 32)? as usize;
        let palette_count = u32_le(data, 36)? as usize;
        let bones_off = u32_le(data, 40)? as usize;
        let groups_off = u32_le(data, 44)? as usize;
        let mats_off = u32_le(data, 48)? as usize;
        let meshes_off = u32_le(data, 52)? as usize;
        let vb_off = u32_le(data, 56)? as usize;
        let ib_off = u32_le(data, 60)? as usize;

        let sphere = [
            f32_le(data, 0x40)?,
            f32_le(data, 0x44)?,
            f32_le(data, 0x48)?,
            f32_le(data, 0x4c)?,
        ];
        let bbox_min = Vec3::new(
            f32_le(data, 0x50)?,
            f32_le(data, 0x54)?,
            f32_le(data, 0x58)?,
        );
        let bbox_max = Vec3::new(
            f32_le(data, 0x60)?,
            f32_le(data, 0x64)?,
            f32_le(data, 0x68)?,
        );

        // Parse skeleton + logical bone remap + bone palettes.
        let mut bones = Vec::with_capacity(bone_count);
        let mut bone_remap = [255u8; 256];
        let mut palettes: Vec<Vec<u8>> = Vec::with_capacity(palette_count);
        if bone_count > 0 {
            let local_base = bones_off + bone_count * 24;
            let inv_base = local_base + bone_count * 64;
            let remap_base = inv_base + bone_count * 64;
            let pal_base = remap_base + 256;
            ensure!(
                pal_base + palette_count * 28 <= data.len(),
                "truncated MH4U MOD skeleton/palettes"
            );
            bone_remap.copy_from_slice(&data[remap_base..remap_base + 256]);
            for i in 0..bone_count {
                let rec = bones_off + i * 24;
                let id = data[rec];
                let parent_raw = data[rec + 1];
                let mirror = data[rec + 2];
                let parent = (parent_raw != 255).then_some(parent_raw);
                let local = mat4_le(data, local_base + i * 64)?;
                let stored_inv_bind = mat4_le(data, inv_base + i * 64)?;
                let world = match parent {
                    Some(p) => {
                        let parent_world = bones
                            .get(usize::from(p))
                            .map(|b: &BoneRecord| b.world)
                            .unwrap_or(Mat4::IDENTITY);
                        parent_world * local
                    }
                    None => local,
                };
                bones.push(BoneRecord {
                    id,
                    parent,
                    mirror,
                    local,
                    stored_inv_bind,
                    world,
                });
            }
            for p in 0..palette_count {
                let poff = pal_base + p * 28;
                let cnt = (u32_le(data, poff)? as usize).min(24);
                palettes.push(data[poff + 4..poff + 4 + cnt].to_vec());
            }
        }

        // Parse group IDs.
        let mut group_ids = Vec::with_capacity(group_count);
        for g in 0..group_count {
            group_ids.push(u32_le(data, groups_off + g * 32)?);
        }

        // Parse 128-byte material names.
        let mut material_names = Vec::with_capacity(mat_count);
        for m in 0..mat_count {
            let moff = mats_off + m * 128;
            ensure!(moff + 128 <= data.len(), "truncated MOD material name {m}");
            material_names.push(cstr_at(&data[moff..moff + 128], 0)?);
        }

        let extent = bbox_max - bbox_min;
        let dequant_side = extent.max_element();
        let dequant_side = if dequant_side == 0.0 {
            1.0
        } else {
            dequant_side
        };

        // Parse mesh rows (48 bytes each).
        ensure!(
            vb_off + vb_size <= data.len(),
            "truncated MOD vertex buffer"
        );
        let mut meshes = Vec::with_capacity(mesh_count);
        for m in 0..mesh_count {
            let row = meshes_off + m * 48;
            ensure!(row + 48 <= data.len(), "truncated MOD mesh row {m}");
            let vcnt = usize::from(u16_le(data, row + 2)?);
            let gm_word = u32_le(data, row + 4)?;
            let group_id = (gm_word & 0xfff) as u16;
            let material_index = ((gm_word >> 12) & 0xfff) as u16;
            let stride = usize::from(data[row + 10]);
            let vstart = u32_le(data, row + 12)? as usize;
            let stream = u32_le(data, row + 16)? as usize;
            let decl = u32_le(data, row + 20)?;
            let istart = u32_le(data, row + 24)? as usize;
            let icnt = u32_le(data, row + 28)? as usize;
            let pal_idx = usize::from(data[row + 0x25]);
            let mesh_id = u16_le(data, row + 0x26)?;

            // Read local vertices starting at vb_off + stream + vstart * stride.
            let mut vertices = Vec::with_capacity(vcnt);
            let mut secondary_uv = Vec::new();
            for vi in 0..vcnt {
                let voff = vb_off + stream + (vstart + vi) * stride;
                ensure!(
                    voff + stride <= vb_off + vb_size,
                    "vertex {vi} out of VB bounds in mesh {m}"
                );
                let raw_pos = Vec3::new(
                    f32_le(data, voff)?,
                    f32_le(data, voff + 4)?,
                    f32_le(data, voff + 8)?,
                );
                let nx = (data[voff + 12] as i8) as f32 / 127.0;
                let ny = (data[voff + 13] as i8) as f32 / 127.0;
                let nz = (data[voff + 14] as i8) as f32 / 127.0;
                let normal = Vec3::new(nx, ny, nz).normalize_or_zero();
                let tangent = if matches!(
                    decl,
                    DECL_SKINNED_TANGENT | DECL_SKINNED_UV2 | DECL_STATIC_TANGENT
                ) {
                    ensure!(stride >= 32, "short tangent vertex");
                    let bytes: [u8; 4] = data[voff + 28..voff + 32].try_into()?;
                    Vec4::from_array(bytes.map(|b| f32::from(b as i8) / 127.))
                } else {
                    Vec4::ZERO
                };
                // Matched MH4U m03a00 and GU m13a00 vertices retain U and use 1 - V,
                // including tiled coordinates outside [0, 1].
                let uv = Vec2::new(f32_le(data, voff + 16)?, 1.0 - f32_le(data, voff + 20)?);

                match decl {
                    DECL_STATIC_PNU | DECL_STATIC_TANGENT => {
                        let expected = if decl == DECL_STATIC_PNU { 24 } else { 32 };
                        ensure!(stride == expected, "unexpected PNU stride {stride}");
                        vertices.push(ModVertex {
                            position: raw_pos,
                            normal,
                            tangent,
                            uv,
                            color: [0x7f, 0x7f, 0x7f, 0xff],
                            bones: [0; 4],
                            weights: [1.0, 0.0, 0.0, 0.0],
                        });
                    }
                    DECL_STATIC_PNUC | DECL_STATIC_PNUCX => {
                        ensure!(
                            stride == 28 || stride == 32,
                            "unexpected PNUC stride {stride}"
                        );
                        // Both platforms use 0x7f as neutral RGB and 0xff as opaque.
                        let color = data[voff + 24..voff + 28].try_into()?;
                        vertices.push(ModVertex {
                            position: raw_pos,
                            normal,
                            tangent,
                            uv,
                            color,
                            bones: [0; 4],
                            weights: [1.0, 0.0, 0.0, 0.0],
                        });
                    }
                    DECL_SKINNED_2WT | DECL_SKINNED_4WT | DECL_SKINNED_TANGENT
                    | DECL_SKINNED_UV2 | DECL_SKINNED_COLOR => {
                        // The second UV set follows the same two pairs of palette
                        // indices/weights. The varying tangent/color occupies +28.
                        let expected = match decl {
                            DECL_SKINNED_2WT => 28,
                            DECL_SKINNED_UV2 => 44,
                            _ => 36,
                        };
                        ensure!(stride == expected, "unexpected skinned stride {stride}");
                        if decl == DECL_SKINNED_UV2 {
                            secondary_uv.push(Vec2::new(
                                f32_le(data, voff + 36)?,
                                1.0 - f32_le(data, voff + 40)?,
                            ));
                        }
                        let position = bbox_min + raw_pos * dequant_side;
                        let mut j_raw = [data[voff + 24], data[voff + 25], 0, 0];
                        let mut w_raw = [data[voff + 26], data[voff + 27], 0, 0];
                        if stride >= 36 {
                            j_raw[2..].copy_from_slice(&data[voff + 32..voff + 34]);
                            w_raw[2..].copy_from_slice(&data[voff + 34..voff + 36]);
                        }
                        let pal = palettes.get(pal_idx).with_context(|| {
                            format!("missing bone palette {pal_idx} for mesh {m}")
                        })?;
                        let mut phys_bones = [0u8; 4];
                        let mut weights = [0.0f32; 4];
                        for k in 0..4 {
                            if w_raw[k] > 0 {
                                let p_idx = usize::from(j_raw[k]);
                                phys_bones[k] = *pal.get(p_idx).with_context(|| {
                                    format!(
                                        "palette {pal_idx} slot {p_idx} out of range (len {})",
                                        pal.len()
                                    )
                                })?;
                                weights[k] = f32::from(w_raw[k]) / 255.0;
                            }
                        }
                        vertices.push(ModVertex {
                            position,
                            normal,
                            tangent,
                            uv,
                            color: if decl == DECL_SKINNED_COLOR {
                                data[voff + 28..voff + 32].try_into()?
                            } else if decl == DECL_SKINNED_TANGENT {
                                // The tangent occupies +28. Vertex opacity is
                                // the fourth signed-normalized byte of NORMAL.
                                let a = (data[voff + 15] as i8).max(0) as u16;
                                [0x7f, 0x7f, 0x7f, ((a * 255 + 63) / 127) as u8]
                            } else {
                                [0x7f, 0x7f, 0x7f, 0xff]
                            },
                            bones: phys_bones,
                            weights,
                        });
                    }
                    other => bail!("unsupported MH4U MOD vertex decl 0x{other:08x} in mesh {m}"),
                }
            }

            // Read indices (each mesh uses global stream indices shifted by vstart).
            let mut strip_indices = Vec::with_capacity(icnt);
            for k in 0..icnt {
                let ioff = ib_off + (istart + k) * 2;
                if ioff + 2 > data.len() {
                    break;
                }
                let raw_idx = u16_le(data, ioff)?;
                if raw_idx == u16::MAX {
                    strip_indices.push(u16::MAX);
                } else {
                    let local = usize::from(raw_idx).checked_sub(vstart).with_context(|| {
                        format!("index {raw_idx} < vstart {vstart} in mesh {m}")
                    })?;
                    ensure!(
                        local < vcnt,
                        "local index {local} >= vcnt {vcnt} in mesh {m}"
                    );
                    strip_indices.push(local as u16);
                }
            }

            meshes.push(ModMesh {
                pass_mask: u16_le(data, row)?,
                group_id,
                material_index,
                mesh_id,
                vertex_decl: decl,
                vertices,
                secondary_uv,
                strip_indices,
            });
        }

        Ok(Self {
            sphere,
            bbox_min,
            bbox_max,
            bones,
            bone_remap,
            group_ids,
            material_names,
            meshes,
        })
    }
}
