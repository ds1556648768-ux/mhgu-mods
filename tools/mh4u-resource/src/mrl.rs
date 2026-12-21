//! MH4U 3DS `MRL\0` v0x20 parser.
pub mod animation;
mod stage;

use crate::{cstr_at, f32_le, u32_le};
use anyhow::{Context, Result, ensure};

pub const TEX_SLOT_ALBEDO: u32 = 0xcd06_f1a0;
pub const TEX_SLOT_SPHERE: u32 = 0xe88e_61a1;
pub const TEX_SLOT_NORMAL: u32 = 0x2266_01a2;

pub const BS_SOLID: u32 = 0x62b2_d09e;
pub const BS_BLEND_ALPHA: u32 = 0x23ba_f0a0;
pub const BS_ADD_ALPHA: u32 = 0xd3b1_d0a5;
pub const BS_MUL: u32 = 0x81dd_40a4;
pub const DS_DEFAULT: u32 = 0xeab4_20d1;
pub const DS_ZTEST_WRITE: u32 = 0xb813_90d2;
pub const DS_ZTEST: u32 = 0x7d2f_60d3;
pub const DS_ZWRITE: u32 = 0xa967_c0d8;
pub const RS_MESH: u32 = 0x108c_f0de;
pub const RS_MESH_CF: u32 = 0x2ab0_10eb;
pub const RS_MESH_CN: u32 = 0x9233_30ec;
pub const SS_ALBEDO: u32 = 0x7f6c_310b;
const CB_MATERIAL_STD: u32 = 0x16a5_b126;
const CB_MATERIAL_CONSTANT: u32 = 0xfd5f_7129;

/// LtShaderPackage.lfx, CBMaterialStd. The UV matrices live in a
/// different buffer (CBMaterial) and must not be read as colours.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MaterialStd {
    pub emission: [f32; 3],
    pub diffuse: [f32; 4],
    pub specular: [f32; 3],
    pub specular_mask_ex: u32,
    pub reflect: [f32; 3],
    pub ambient: [f32; 3],
    pub env_map: bool,
    pub albedo: [f32; 4],
    pub pre_light: [f32; 3],
    pub vertex_alpha: bool,
    pub albedo_alpha: bool,
}

impl MaterialStd {
    fn parse(block: &[u8]) -> Result<Self> {
        let rgba = |at: usize| -> Result<[f32; 4]> {
            Ok([
                f32_le(block, at)?,
                f32_le(block, at + 4)?,
                f32_le(block, at + 8)?,
                f32_le(block, at + 12)?,
            ])
        };
        let [r, g, b, _] = rgba(0)?;
        Ok(Self {
            emission: [r, g, b],
            diffuse: rgba(16)?,
            specular: rgba(32)?[..3].try_into()?,
            specular_mask_ex: u32_le(block, 148)?,
            reflect: rgba(48)?[..3].try_into()?,
            ambient: rgba(64)?[..3].try_into()?,
            env_map: u32_le(block, 168)? != 0,
            albedo: rgba(80)?,
            pre_light: rgba(96)?[..3].try_into()?,
            vertex_alpha: u32_le(block, 124)? != 0,
            albedo_alpha: u32_le(block, 132)? != 0,
        })
    }
}

#[derive(Clone, Debug)]
pub struct MrlTexture {
    pub kind: u32,
    pub path: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MrlUvScroll {
    pub duration: u32,
    pub start_uv: [f32; 2],
    pub end_uv: [f32; 2],
}

#[derive(Clone, Debug)]
pub struct MrlMaterial {
    pub class_hash: u32,
    pub name_crc: u32,
    /// Logical material ID (mNN), distinct from the physical row and draw group.
    pub group: u8,
    animation: Vec<u8>,
    pub blend_state: u32,
    pub depth_state: u32,
    pub raster_state: u32,
    pub flags: u32,
    pub standard: Option<MaterialStd>,
    /// CBMaterialConstant RGBA, separate from the UV transforms in CBMaterial.
    pub constant_color: Option<[f32; 4]>,
    pub albedo_sampler: Option<u32>,
    /// 0-based texture index into `MrlFile::textures` for Albedo (`0xCD06F1A0`).
    pub albedo_tex: Option<usize>,
    /// 0-based texture index into `MrlFile::textures` for Normal (`0x226601A2`).
    pub normal_tex: Option<usize>,
    /// All `(slot_hash, tex_index)` texture bindings in order.
    pub bindings: Vec<(u32, usize)>,
    pub uv_scroll: Option<MrlUvScroll>,
}

impl MrlMaterial {
    pub fn sphere_texture(&self) -> Option<usize> {
        self.bindings
            .iter()
            .find_map(|&(slot, index)| (slot == TEX_SLOT_SPHERE).then_some(index))
    }
}

#[derive(Clone, Debug)]
pub struct MrlFile {
    pub textures: Vec<MrlTexture>,
    pub materials: Vec<MrlMaterial>,
}

fn parse_uv_scroll(anim: &[u8]) -> Option<MrlUvScroll> {
    if anim.len() < 88 {
        return None;
    }
    let duration = u32_le(anim, 8).ok()?;
    let track_hdr = u32_le(anim, 36).ok()?;
    let key_count = (track_hdr >> 8) & 0xff;
    let interp = (track_hdr >> 4) & 0xf;
    let target = u32_le(anim, 40).ok()?;
    // Linear 2-key UV scroll (`target` low byte 0x01, interp == 1, 2 keys)
    if duration == 0 || key_count != 2 || interp != 1 || (target & 0xff) != 0x01 {
        return None;
    }
    let u0 = f32_le(anim, 48).ok()?;
    let v0 = f32_le(anim, 52).ok()?;
    let u1 = f32_le(anim, 72).ok()?;
    let v1 = f32_le(anim, 76).ok()?;
    if (u1 - u0).abs() < 1e-4 && (v1 - v0).abs() < 1e-4 {
        return None;
    }
    Some(MrlUvScroll {
        duration,
        start_uv: [u0, v0],
        end_uv: [u1, v1],
    })
}

impl MrlFile {
    pub fn parse(data: &[u8]) -> Result<Self> {
        ensure!(
            data.len() >= 28 && &data[..4] == b"MRL\0",
            "expected MH4U MRL\\0 header"
        );
        let version = u32_le(data, 4)?;
        ensure!(
            version == 0x20,
            "expected MH4U MRL version 0x20, got 0x{version:x}"
        );
        let mat_count = u32_le(data, 8)? as usize;
        let tex_count = u32_le(data, 12)? as usize;
        let tex_off = u32_le(data, 20)? as usize;
        let mat_off = u32_le(data, 24)? as usize;
        ensure!(
            tex_off + tex_count * 76 <= data.len(),
            "truncated MRL texture table"
        );
        ensure!(
            mat_off + mat_count * 60 <= data.len(),
            "truncated MRL material table"
        );

        let mut textures = Vec::with_capacity(tex_count);
        for i in 0..tex_count {
            let row = tex_off + i * 76;
            let kind = u32_le(data, row)?;
            let path = if kind == 0 {
                String::new()
            } else {
                cstr_at(&data[row + 12..row + 76], 0)?
            };
            textures.push(MrlTexture { kind, path });
        }

        let mut materials = Vec::with_capacity(mat_count);
        for i in 0..mat_count {
            let row = mat_off + i * 60;
            let class_hash = u32_le(data, row)?;
            let name_crc = u32_le(data, row + 4)?;
            let param_size = u32_le(data, row + 8)? as usize;
            let blend_state = u32_le(data, row + 12)?;
            let depth_state = u32_le(data, row + 16)?;
            let raster_state = u32_le(data, row + 20)?;
            let param_count = (u32_le(data, row + 24)? & 0xfff) as usize;
            let flags = u32_le(data, row + 28)?;
            let anim_size = u32_le(data, row + 48)? as usize;
            let param_off = u32_le(data, row + 52)? as usize;
            let anim_off = u32_le(data, row + 56)? as usize;

            ensure!(
                param_off + param_size <= data.len(),
                "truncated MRL material {i} parameter block"
            );
            let mut bindings = Vec::new();
            let mut standard = None;
            let mut constant_color = None;
            let mut albedo_sampler = None;
            let mut albedo_tex = None;
            let mut normal_tex = None;
            for p in 0..param_count {
                let poff = param_off + p * 12;
                if poff + 12 > param_off + param_size {
                    break;
                }
                let kind = u32_le(data, poff)? & 0xf;
                let value = u32_le(data, poff + 4)?;
                let slot_hash = u32_le(data, poff + 8)?;
                if kind == 1 && matches!(slot_hash, CB_MATERIAL_STD | CB_MATERIAL_CONSTANT) {
                    let block = &data[param_off..param_off + param_size];
                    let offset = value as usize;
                    ensure!(
                        offset >= param_count * 12,
                        "overlapping MH4U material constants"
                    );
                    let values = block
                        .get(offset..)
                        .context("invalid MH4U material offset")?;
                    if slot_hash == CB_MATERIAL_STD {
                        standard = Some(MaterialStd::parse(values)?);
                    } else {
                        constant_color = Some([
                            f32_le(values, 0)?,
                            f32_le(values, 4)?,
                            f32_le(values, 8)?,
                            f32_le(values, 12)?,
                        ]);
                    }
                } else if kind == 2 && slot_hash == SS_ALBEDO {
                    albedo_sampler = Some(value);
                } else if kind == 3 {
                    let tex_one_based = value as usize;
                    if tex_one_based > 0 && tex_one_based <= tex_count {
                        let idx = tex_one_based - 1;
                        bindings.push((slot_hash, idx));
                        if slot_hash == TEX_SLOT_ALBEDO && albedo_tex.is_none() {
                            albedo_tex = Some(idx);
                        } else if slot_hash == TEX_SLOT_NORMAL && normal_tex.is_none() {
                            normal_tex = Some(idx);
                        }
                    }
                }
            }
            let animation = if anim_size == 0 {
                &[][..]
            } else {
                data.get(anim_off..anim_off + anim_size)
                    .with_context(|| format!("truncated MRL animation {i}"))?
            };
            let uv_scroll = parse_uv_scroll(animation);

            materials.push(MrlMaterial {
                class_hash,
                name_crc,
                group: (u32_le(data, row + 24)? >> 23) as u8,
                animation: animation.to_vec(),
                blend_state,
                depth_state,
                raster_state,
                flags,
                standard,
                constant_color,
                albedo_sampler,
                albedo_tex,
                normal_tex,
                bindings,
                uv_scroll,
            });
        }

        Ok(Self {
            textures,
            materials,
        })
    }

    /// Find material row matching an ASCII MOD material name (`~crc32(name)`).
    pub fn find_by_name(&self, name: &str) -> Option<&MrlMaterial> {
        let crc = !crc32fast::hash(name.as_bytes());
        self.materials.iter().find(|m| m.name_crc == crc)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standard_colours_and_alpha_sources_are_independent() -> Result<()> {
        let mut block = [0u8; 176];
        for (at, value) in [
            (0, 0.25f32),
            (24, 0.5),
            (68, 0.125),
            (92, 0.75),
            (100, 0.625),
        ] {
            block[at..at + 4].copy_from_slice(&value.to_le_bytes());
        }
        block[124] = 1;
        block[148] = 5;
        block[168] = 1;
        let material = MaterialStd::parse(&block)?;
        assert_eq!(material.emission, [0.25, 0., 0.]);
        assert_eq!(material.diffuse, [0., 0., 0.5, 0.]);
        assert_eq!(material.ambient, [0., 0.125, 0.]);
        assert_eq!(material.specular_mask_ex, 5);
        assert_eq!(material.albedo, [0., 0., 0., 0.75]);
        assert!(material.env_map);
        assert_eq!(material.pre_light, [0., 0.625, 0.]);
        assert!(material.vertex_alpha && !material.albedo_alpha);
        block[124] = 0;
        block[132] = 1;
        let material = MaterialStd::parse(&block)?;
        assert!(!material.vertex_alpha && material.albedo_alpha);
        assert!(MaterialStd::parse(&block[..132]).is_err());
        Ok(())
    }
}
