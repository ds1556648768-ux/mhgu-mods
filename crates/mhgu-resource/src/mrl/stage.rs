//! GU stage shader permutations, constructed without a retail MRL.
use super::*;

pub struct StageSurface {
    pub material: StageMaterial,
    pub pass: StagePass,
    pub diffuse: [f32; 4],
    pub reflect: [f32; 3],
    pub albedo: [f32; 4],
    pub pre_light: [f32; 3],
    pub specular: [f32; 3],
    pub emission: [f32; 3],
    pub constant: [f32; 3],
    pub constant_fog: bool,
}

fn commands(m: &StageMaterial, normal: Option<usize>) -> Vec<[u32; 3]> {
    let bind = |kind, key: u32, value| [(key << 20) | kind, value, key];
    let feature = |key, value| bind(0, key, value);
    let unchanged = |key| feature(key, key);
    let primary = shader(0x5c2, "FUVPrimary");
    let ambient = feature(shader(0x5a2, "FAmbient"), shader(0x5a3, "FAmbientSH"));
    let mut cmds = Vec::new();
    if !m.unlit {
        cmds.push(unchanged(shader(0x65f, "FVertexDisplacement")));
    }
    cmds.extend([
        feature(
            shader(0x5ef, "FUVTransformPrimary"),
            shader(0x5ec, "FUVTransformOffset"),
        ),
        bind(1, CB_MATERIAL_HASH, 0),
        feature(
            shader(0x5f0, "FUVTransformSecondary"),
            shader(0x5ed, "FUVTransformOffset2"),
        ),
        unchanged(shader(0x5f1, "FUVTransformUnique")),
        feature(
            shader(0x5f2, "FUVTransformExtend"),
            shader(0x5ee, "FUVTransformOffset3"),
        ),
    ]);
    let albedo = shader(0x57d, "FAlbedo");
    if m.unlit {
        cmds.push(bind(1, GLOBALS, 0));
        cmds.push(feature(albedo, shader(0x775, "FAlbedoMapConstant")));
    } else {
        cmds.push(unchanged(shader(0x588, "FOcclusion")));
        let bump = shader(0x590, "FBump");
        if let Some(index) = normal {
            let sampler = shader(0x225, "SSNormalMap");
            cmds.extend([
                feature(bump, shader(0x591, "FBumpNormalMap")),
                bind(3, NORMAL, index as u32 + 1),
                bind(2, sampler, sampler),
                feature(shader(0x58c, "FUVNormalMap"), primary),
            ]);
        } else {
            cmds.push(unchanged(bump));
        }
        cmds.push(feature(albedo, shader(0x57e, "FAlbedoMap")));
        cmds.push(bind(1, GLOBALS, 0));
    }
    cmds.push(bind(3, ALBEDO, m.albedo as u32 + 1));
    cmds.push(bind(
        2,
        SAMPLER_ALBEDO_HASH,
        if m.wrap_uv {
            SAMPLER_ALBEDO_HASH
        } else {
            SAMPLER_ALBEDO_CLAMP_HASH
        },
    ));
    let transparency = shader(0x572, "FTransparency");
    if m.unlit {
        cmds.extend([
            unchanged(FEAT_CONSTANT_COLOR),
            feature(
                shader(0x772, "FConstantOutput"),
                shader(0x773, "FConstantOutputLite"),
            ),
            feature(transparency, FEAT_TRANSPARENCY_ALPHA_CONST),
            ambient,
        ]);
    } else {
        let env = shader(0x22e, "SSEnvMap");
        let specular = shader(0x235, "SSSpecularMap");
        cmds.extend([
            feature(shader(0x57b, "FUVAlbedoMap"), primary),
            feature(transparency, FEAT_TRANSPARENCY_ALPHA),
            unchanged(shader(0x5e4, "FShininess")),
            unchanged(shader(0x569, "FLighting")),
            unchanged(shader(0x567, "FBRDF")),
            feature(
                shader(0x5a7, "FDiffuse"),
                shader(0x5ba, "FDiffuseVertexColorPLS"),
            ),
            ambient,
            feature(shader(0x5de, "FSpecular"), shader(0x5df, "FSpecularMap")),
            feature(
                shader(0x5d7, "FReflect"),
                shader(0x5da, "FReflectGlobalCubeMap"),
            ),
            bind(2, env, env),
            bind(3, SPECULAR, 0),
            bind(2, specular, specular),
            feature(shader(0x5db, "FUVSpecularMap"), primary),
            unchanged(shader(0x5dd, "FChannelSpecularMap")),
            feature(shader(0x5d3, "FFresnel"), shader(0x5d4, "FFresnelSchlick")),
            feature(
                shader(0x5e8, "FEmission"),
                shader(0x5e9, "FEmissionConstant"),
            ),
            unchanged(shader(0x5f3, "FDistortion")),
        ]);
    }
    cmds
}

pub fn encode_lit_stage(
    paths: &[String],
    surfaces: &[StageSurface],
    normals: &BTreeMap<u32, usize>,
) -> Result<Vec<u8>> {
    ensure!(!surfaces.is_empty(), "empty stage material table");
    for (&index, &tex) in normals {
        let surface = surfaces
            .get(index as usize)
            .context("invalid stage normal material")?;
        ensure!(
            !surface.material.unlit && tex < paths.len(),
            "invalid stage normal binding"
        );
    }
    let materials = surfaces.iter().map(|s| &s.material);
    write_stage(paths, materials, APP_SHADER_PACKAGE, |out, row, i, m| {
        let l = &surfaces[i];
        ensure!(
            l.diffuse
                .iter()
                .chain(&l.albedo)
                .chain(&l.pre_light)
                .chain(&l.reflect)
                .chain(&l.specular)
                .chain(&l.emission)
                .chain(&l.constant)
                .all(|v| v.is_finite()),
            "invalid lighting for {}",
            m.name
        );
        let class = if !m.unlit {
            MAT_STAGE_STD
        } else if l.constant_fog {
            MAT_STAGE_CONSTANT_FOG
        } else {
            MAT_STAGE_CONSTANT
        };
        let cmds = commands(m, normals.get(&(i as u32)).copied());
        let cb = (cmds.len() * 12).next_multiple_of(16);
        let globals = cb + 128;
        out.patch(row, class);
        out.patch(row + 8, (globals + 320) as u32);
        out.patch(row + 24, cmds.len() as u32);
        let start = out.len();
        for [op, val, key] in cmds {
            out.u32(op);
            out.u32(match key {
                CB_MATERIAL_HASH => cb as u32,
                GLOBALS => globals as u32,
                _ => val,
            });
            out.u32(key);
        }
        out.align(16);
        out.floats(l.diffuse);
        out.floats(l.reflect);
        out.floats([10.]); // fTransparencyVolume
        for _ in 0..3 {
            out.floats([1., 0., 0., 0., 0., 1., 0., 0.]);
        }
        let base = start + globals;
        debug_assert_eq!(out.len(), base);
        out.floats([0., l.albedo[0], l.albedo[1], l.albedo[2]]);
        out.resize(base + 112, 0);
        out.floats(l.pre_light);
        out.resize(base + 160, 0);
        out.floats([1.; 4]); // Fresnel Schlick
        out.floats(l.specular);
        out.floats([16.]);
        out.floats(l.emission);
        out.resize(base + 208, 0);
        // MaterialConstant uses fConstantColor instead of the lighting pass.
        out.floats(l.constant);
        out.floats([l.albedo[3]]);
        out.floats([1.]); // shadow scale
        out.resize(base + 320, 0);
        Ok(l.pass)
    })
}
