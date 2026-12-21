//! Convert a single stage draw from its MRL state, independent of model,
//! area, material name and texture naming conventions.
use super::{
    BS_ADD_ALPHA, BS_BLEND_ALPHA, BS_MUL, BS_SOLID, DS_DEFAULT, DS_ZTEST, DS_ZTEST_WRITE,
    DS_ZWRITE, MrlMaterial, RS_MESH, RS_MESH_CN,
};
use crate::model::ModMesh;
use anyhow::{Context, Result, bail, ensure};
use mhgu_resource::mrl::{
    StageBlendMode, StageDepth, StageMaterial, StagePass, StageSurface, StageUvAnim,
};

// GU stage shaders expose a material specular colour and a UV texture.
// A vertex mask varies even where tiled UVs coincide. Integrate the linear
// mask over the surface so splitting a triangle cannot change its weight.
fn specular_mask<'a>(meshes: impl Iterator<Item = &'a ModMesh>, mode: u32) -> Result<f32> {
    // LtShaderPackage.lfx CBMaterialStd +0x94, iMaterialStdSpecularMaskExType.
    let channel = match mode {
        5..=7 => (mode - 5) as usize, // VertexColorR, G, B
        _ => return Ok(1.),
    };
    let mut area = 0.;
    let mut total = 0.;
    for mesh in meshes {
        let vertex = |i: u16| {
            mesh.vertices
                .get(usize::from(i))
                .context("invalid mask vertex")
        };
        for tri in mesh.strip_indices.windows(3) {
            if tri.contains(&u16::MAX) {
                continue;
            }
            let (a, b, c) = (vertex(tri[0])?, vertex(tri[1])?, vertex(tri[2])?);
            let ab = b.position.as_dvec3() - a.position.as_dvec3();
            let ac = c.position.as_dvec3() - a.position.as_dvec3();
            let weight = ab.cross(ac).length();
            ensure!(weight.is_finite(), "non-finite mask triangle");
            area += weight;
            total += weight
                * [a, b, c]
                    .iter()
                    .map(|v| f64::from(v.color[channel]))
                    .sum::<f64>();
        }
    }
    Ok(if area > 0. {
        (total / (area * 3. * 255.)) as f32
    } else {
        1.
    })
}

impl MrlMaterial {
    /// GU model UVs use 1-V, so a vertical scroll also changes sign.
    pub fn uv_animation(&self) -> StageUvAnim {
        self
            .uv_scroll
            .and_then(|scroll| {
                let du = (scroll.end_uv[0] - scroll.start_uv[0]).round() as i32;
                let dv = (scroll.start_uv[1] - scroll.end_uv[1]).round() as i32;
                (scroll.duration > 0 && (du != 0 || dv != 0)).then_some(StageUvAnim::Scroll {
                    duration: scroll.duration,
                    delta_u: du,
                    delta_v: dv,
                })
            })
            .unwrap_or_default()
    }

    /// Supply only the draws that reference this material in the source MOD.
    pub fn stage_surface<'a>(
        &self,
        name: &str,
        albedo: usize,
        meshes: impl Iterator<Item = &'a ModMesh>,
    ) -> Result<StageSurface> {
        let blend = match self.blend_state {
            BS_ADD_ALPHA => StageBlendMode::Additive,
            BS_BLEND_ALPHA => StageBlendMode::AlphaBlend,
            BS_MUL => StageBlendMode::Multiply,
            BS_SOLID if self.flags & 0x0100_0000 != 0 => StageBlendMode::Cutout,
            BS_SOLID => StageBlendMode::Opaque,
            x => bail!("unsupported stage blend {x:#x}"),
        };
        let depth = match self.depth_state {
            DS_ZTEST_WRITE => StageDepth::TestWrite,
            DS_ZTEST => StageDepth::Test,
            DS_DEFAULT => StageDepth::Default,
            DS_ZWRITE => StageDepth::Write,
            x => bail!("unsupported stage depth {x:#x}"),
        };
        // LtShaderPackage.lfx has both RSMesh[Bias1..12] and RSMeshCN[Bias1..12].
        let slot = self.raster_state & 0xfff;
        let (two_sided, bias) = match slot {
            0xde..=0xea => (false, slot - (RS_MESH & 0xfff)),
            0xec..=0xf8 => (true, slot - (RS_MESH_CN & 0xfff)),
            _ => bail!("unsupported stage rasterizer {:#x}", self.raster_state),
        };
        let uv_anim = self.uv_animation();
        let material = |unlit| StageMaterial {
            name: name.into(),
            albedo,
            blend,
            unlit,
            two_sided,
            wrap_uv: true,
            uv_anim,
        };
        let pass = StagePass {
            depth,
            bias: bias as u8,
            alpha_ref: (self.flags >> 8) as u8,
        };
        if let Some(s) = self.standard {
            // Normal-mapped layers always use the lit permutation. Blended
            // layers with no diffuse or ambient response use vertex light + fog.
            let constant_fog = self.normal_tex.is_none()
                && blend == StageBlendMode::AlphaBlend
                && s.diffuse[..3] == [0.; 3]
                && s.ambient == [0.; 3]
                && !s.env_map;
            let unlit =
                constant_fog || (self.normal_tex.is_none() && blend == StageBlendMode::Additive);
            let mask = specular_mask(meshes, s.specular_mask_ex)?;
            Ok(StageSurface {
                material: material(unlit),
                pass,
                diffuse: s.diffuse,
                reflect: if s.env_map { s.reflect } else { [0.; 3] },
                specular: s.specular.map(|c| c * mask),
                albedo: s.albedo,
                pre_light: s.pre_light,
                emission: s.emission,
                constant: if s.emission == [0.; 3] {
                    s.pre_light
                } else {
                    s.emission
                },
                constant_fog,
            })
        } else if let Some(color) = self.constant_color {
            Ok(StageSurface {
                material: material(true),
                pass,
                diffuse: [1.; 4],
                reflect: [0.; 3],
                specular: [0.; 3],
                albedo: [1., 1., 1., color[3]],
                pre_light: [0.; 3],
                emission: [0.; 3],
                constant: color[..3].try_into()?,
                constant_fog: self.class_hash == 0x3c89_94e1,
            })
        } else {
            bail!("missing stage material constants")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{DECL_STATIC_PNUC, ModVertex};
    use glam::Vec3;

    #[test]
    fn specular_channels_use_surface_area_and_skip_restarts() -> Result<()> {
        let vertex = |position, red| ModVertex {
            position,
            normal: Vec3::Z,
            tangent: Default::default(),
            uv: Default::default(),
            color: [red, 255 - red, 0, 255],
            bones: [0; 4],
            weights: [0.; 4],
        };
        let mesh = ModMesh {
            pass_mask: 0,
            group_id: 0,
            material_index: 0,
            mesh_id: 0,
            vertex_decl: DECL_STATIC_PNUC,
            secondary_uv: Vec::new(),
            vertices: vec![
                vertex(Vec3::ZERO, 255),
                vertex(Vec3::X, 255),
                vertex(Vec3::Y, 255),
                vertex(Vec3::ZERO, 0),
                vertex(Vec3::X * 3., 0),
                vertex(Vec3::Y, 0),
            ],
            strip_indices: vec![0, 1, 2, 2, u16::MAX, 3, 4, 5],
        };
        for (mode, expected) in [(0, 1.), (5, 0.25), (6, 0.75), (7, 0.)] {
            assert_eq!(specular_mask(std::iter::once(&mesh), mode)?, expected);
        }
        assert_eq!(specular_mask(std::iter::empty(), 5)?, 1.);
        Ok(())
    }
}
