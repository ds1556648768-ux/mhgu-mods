//! GU 1.4 MaterialStd commands for the 24-byte model-particle vertex layout.
use super::{
    ALBEDO, BS_BLEND_ALPHA, CB_MATERIAL_HASH, DS_ZTEST_WRITE, FEAT_TRANSPARENCY_ALPHA,
    MAT_STAGE_STD, RS_MESH, RS_MESH_CN, SAMPLER_ALBEDO_HASH, SPECULAR,
};
use crate::{arc::TEXTURE, binary::Fields};
use anyhow::{Result, ensure};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EffectCull {
    None,
    Front,
    Back,
}

impl EffectCull {
    fn state(self) -> u32 {
        match self {
            Self::None => RS_MESH_CN,
            Self::Front => shader(0x1cf, "RSMeshCF"),
            Self::Back => RS_MESH,
        }
    }
}

/// A model draw binds one atlas. The emitter supplies its own animated tint,
/// blend state, fog and depth fade when GU submits the draw.
pub struct EffectMaterial<'a> {
    pub name: &'a str,
    pub atlas: String,
    pub wrap: bool,
    pub cull: EffectCull,
    /// Texture multiplier (RGB) and material opacity (A).
    pub color: [f32; 4],
    /// Added to vertex RGB before modulation by the texture and emitter.
    pub emission: [f32; 3],
}

const APP_SHADER_PACKAGE: u32 = 0xb2d3_4c60;
const GLOBALS: u32 = 0x7b2c_216d;
const COMMAND_COUNT: usize = 27;
const MATERIAL_OFFSET: usize = (COMMAND_COUNT * 12).next_multiple_of(16);
const GLOBALS_OFFSET: usize = MATERIAL_OFFSET + 128;
const BLOCK_SIZE: usize = GLOBALS_OFFSET + 320;

// AppShaderPackage.mfx uses a 20-bit name hash and a 12-bit descriptor
// index. B458EC resolves these keys and relocates the two buffer offsets.
fn shader(index: u32, name: &str) -> u32 {
    (!crc32fast::hash(name.as_bytes()) << 12) | index
}

fn commands(texture: u32, wrap: bool) -> [[u32; 3]; COMMAND_COUNT] {
    let bind = |kind, key: u32, value| [(key << 20) | kind, value, key];
    let feature = |key, value| bind(0, key, value);
    let unchanged = |key| feature(key, key);
    let primary = shader(0x5c2, "FUVPrimary");
    let sampler = if wrap {
        shader(0x17e, "SSWrapLinear")
    } else {
        shader(0x184, "SSClampLinear")
    };
    let specular = shader(0x235, "SSSpecularMap");
    [
        unchanged(shader(0x65f, "FVertexDisplacement")),
        feature(
            shader(0x5ef, "FUVTransformPrimary"),
            shader(0x5ec, "FUVTransformOffset"),
        ),
        bind(1, CB_MATERIAL_HASH, MATERIAL_OFFSET as u32),
        feature(
            shader(0x5f0, "FUVTransformSecondary"),
            shader(0x5ed, "FUVTransformOffset2"),
        ),
        unchanged(shader(0x5f1, "FUVTransformUnique")),
        feature(
            shader(0x5f2, "FUVTransformExtend"),
            shader(0x5ee, "FUVTransformOffset3"),
        ),
        unchanged(shader(0x588, "FOcclusion")),
        unchanged(shader(0x590, "FBump")),
        feature(shader(0x57d, "FAlbedo"), shader(0x57e, "FAlbedoMap")),
        bind(1, GLOBALS, GLOBALS_OFFSET as u32),
        bind(3, ALBEDO, texture),
        bind(2, SAMPLER_ALBEDO_HASH, sampler),
        feature(shader(0x57b, "FUVAlbedoMap"), primary),
        feature(shader(0x572, "FTransparency"), FEAT_TRANSPARENCY_ALPHA),
        unchanged(shader(0x5e4, "FShininess")),
        unchanged(shader(0x569, "FLighting")),
        unchanged(shader(0x567, "FBRDF")),
        feature(
            shader(0x5a7, "FDiffuse"),
            shader(0x5c0, "FDiffuseVertexColorMD"),
        ),
        feature(shader(0x5de, "FSpecular"), shader(0x5df, "FSpecularMap")),
        unchanged(shader(0x5d7, "FReflect")),
        bind(3, SPECULAR, 0),
        bind(2, specular, specular),
        feature(shader(0x5db, "FUVSpecularMap"), primary),
        unchanged(shader(0x5dd, "FChannelSpecularMap")),
        feature(shader(0x5d3, "FFresnel"), shader(0x5d4, "FFresnelSchlick")),
        // This permutation makes C90B50 bind CBPrimEflEmu even if emission is black.
        feature(
            shader(0x5e8, "FEmission"),
            shader(0x5ea, "FEmissionConstantEflEmu"),
        ),
        unchanged(shader(0x5f3, "FDistortion")),
    ]
}

fn write_block(out: &mut Vec<u8>, material: &EffectMaterial<'_>, texture: u32) {
    let start = out.len();
    for cmd in commands(texture, material.wrap) {
        for field in cmd {
            out.u32(field);
        }
    }
    out.align(16);
    // C90B50 multiplies CBMaterial.fDiffuseColor into CBPrimEflEmu.
    // Keep it neutral and tint only once via $Globals.fAlbedoColor.
    let [r, g, b, opacity] = material.color;
    out.floats([1., 1., 1., opacity]);
    out.floats([1., 1., 1., 10.]); // fReflectiveColor, fTransparencyVolume
    for _ in 0..3 {
        out.floats([1., 0., 0., 0., 0., 1., 0., 0.]); // identity UV transforms
    }
    debug_assert_eq!(out.len(), start + GLOBALS_OFFSET);
    // Only the active registers of this permutation are populated. The
    // unbound specular map contributes zero even in the fog variants.
    out.floats([0., r, g, b]); // fAlphaClipThreshold, fAlbedoColor
    out.resize(start + GLOBALS_OFFSET + 160, 0);
    out.floats([1.; 4]); // fFresnelSchlick, fFresnelSchlickRGB
    out.floats([0., 0., 0., 16.]); // fSpecularColor, fShininess
    out.floats(material.emission);
    out.resize(start + BLOCK_SIZE, 0);
}

/// Write the texture table, draw records and constant buffers in material order.
pub fn encode_effects(materials: &[EffectMaterial<'_>]) -> Result<Vec<u8>> {
    ensure!(
        (1..=4096).contains(&materials.len()),
        "invalid particle material count"
    );
    let count = materials.len() as u32;
    let rows = 28 + 76 * materials.len();
    let mut out = b"MRL\0".to_vec();
    for field in [0x22, count, count, APP_SHADER_PACKAGE, 28, rows as u32] {
        out.u32(field);
    }
    for material in materials {
        let path = &material.atlas;
        ensure!(
            !path.is_empty() && path.len() < 64 && path.is_ascii() && !path.contains('\0'),
            "invalid particle texture path {path:?}"
        );
        out.u32(TEXTURE);
        out.u32(0);
        out.u32(0);
        out.extend_from_slice(path.as_bytes());
        out.resize(out.len() + 64 - path.len(), 0);
    }
    out.resize(rows + 60 * materials.len(), 0);
    out.align(16);
    for (i, material) in materials.iter().enumerate() {
        ensure!(
            !material.name.is_empty() && material.name.len() < 128 && !material.name.contains('\0'),
            "invalid particle material name {:?}",
            material.name
        );
        ensure!(
            material
                .color
                .iter()
                .chain(&material.emission)
                .all(|v| v.is_finite()),
            "nonfinite particle color for {}",
            material.name
        );
        let row = rows + 60 * i;
        out.patch(row, MAT_STAGE_STD);
        out.patch(row + 4, !crc32fast::hash(material.name.as_bytes()));
        out.patch(row + 8, BLOCK_SIZE as u32);
        out.patch(row + 12, BS_BLEND_ALPHA);
        out.patch(row + 16, DS_ZTEST_WRITE);
        out.patch(row + 20, material.cull.state());
        out.patch(row + 24, COMMAND_COUNT as u32);
        out.patch(row + 28, 0x9190_0000); // translucent model-particle pass
        out.patch(row + 52, out.len() as u32);
        write_block(&mut out, material, i as u32 + 1);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mrl::word;

    fn material() -> EffectMaterial<'static> {
        EffectMaterial {
            name: "dust",
            atlas: r"effect\dust".into(),
            wrap: true,
            cull: EffectCull::Back,
            color: [0.9, 0.7, 0.2, 0.5],
            emission: [0.; 3],
        }
    }

    #[test]
    fn draws_keep_independent_atlases_tints_and_opacity() -> Result<()> {
        let draws = [
            material(),
            EffectMaterial {
                name: "flash",
                atlas: r"effect\flash".into(),
                wrap: false,
                cull: EffectCull::Front,
                color: [1.; 4],
                emission: [1.; 3],
            },
        ];
        let b = encode_effects(&draws)?;
        assert_eq!(&b[..8], b"MRL\0\x22\0\0\0");
        assert_eq!((word(&b, 8)?, word(&b, 12)?), (2, 2));
        let table = word(&b, 24)? as usize;
        for (i, m) in draws.iter().enumerate() {
            let path = word(&b, 20)? as usize + 76 * i + 12;
            assert_eq!(&b[path..path + m.atlas.len()], m.atlas.as_bytes());
            let row = table + 60 * i;
            assert_eq!(word(&b, row + 20)?, m.cull.state());
            assert_eq!(word(&b, row + 4)?, !crc32fast::hash(m.name.as_bytes()));
            let block = word(&b, row + 52)? as usize;
            assert_eq!(block % 16, 0);
            let n = (word(&b, row + 24)? & 0xfff) as usize;
            let entry = |tag| {
                (0..n)
                    .map(|k| block + k * 12)
                    .find(|&p| word(&b, p + 8).unwrap() == tag)
                    .map(|p| (word(&b, p).unwrap() & 15, word(&b, p + 4).unwrap()))
                    .unwrap()
            };
            assert_eq!(entry(ALBEDO), (3, i as u32 + 1));
            assert_eq!(entry(SPECULAR), (3, 0));
            assert_eq!(entry(0x8701_75e8), (0, 0x5bbc_25ea));
            assert_eq!(entry(0xfdb6_f5a7), (0, 0xd418_75c0));
            assert_eq!(
                entry(SAMPLER_ALBEDO_HASH),
                (2, [0x7100_317e, 0x11da_e184][i])
            );
            let mat = block + entry(CB_MATERIAL_HASH).1 as usize;
            let globals = block + entry(GLOBALS).1 as usize;
            assert_eq!(mat % 16, 0);
            assert_eq!(mat + 128, globals);
            assert_eq!(globals + 320, block + word(&b, row + 8)? as usize);
            for c in 0..3 {
                assert_eq!(word(&b, mat + 4 * c)?, 1f32.to_bits());
                assert_eq!(word(&b, globals + 4 + 4 * c)?, m.color[c].to_bits());
                assert_eq!(word(&b, globals + 192 + 4 * c)?, m.emission[c].to_bits());
            }
            assert_eq!(word(&b, mat + 12)?, m.color[3].to_bits());
            for uv in [32, 64, 96] {
                assert_eq!(word(&b, mat + uv)?, 1f32.to_bits());
                assert_eq!(word(&b, mat + uv + 20)?, 1f32.to_bits());
            }
        }
        Ok(())
    }

    #[test]
    fn rejects_invalid_draws() {
        assert!(encode_effects(&[]).is_err());
        assert!(
            encode_effects(&[EffectMaterial {
                name: "",
                ..material()
            }])
            .is_err()
        );
        for path in ["".into(), "a\0b".into(), "a".repeat(64)] {
            assert!(
                encode_effects(&[EffectMaterial {
                    atlas: path,
                    ..material()
                }])
                .is_err()
            );
        }
        assert!(
            encode_effects(&[EffectMaterial {
                color: [f32::NAN; 4],
                ..material()
            }])
            .is_err()
        );
    }

    #[test]
    #[ignore = "requires MHGU_ROMFS"]
    fn particle_bindings_match_gu_shader_dictionary() -> Result<()> {
        let root = std::path::PathBuf::from(std::env::var_os("MHGU_ROMFS").unwrap());
        let mfx = std::fs::read(root.join("nativeNX/system/app_shader/AppShaderPackage.mfx"))?;
        assert_eq!(word(&mfx, 8)?, APP_SHADER_PACKAGE);
        let count = word(&mfx, 12)?;
        let strings = word(&mfx, 16)? as usize;
        let check = |key: u32| -> Result<()> {
            let index = key & 0xfff;
            assert!(index < count);
            let record = word(&mfx, 20 + 4 * index as usize)? as usize;
            let start = strings + word(&mfx, record)? as usize;
            let name = mfx[start..].split(|&b| b == 0).next().unwrap();
            assert_eq!(shader(index, std::str::from_utf8(name)?), key);
            if matches!(key, CB_MATERIAL_HASH | GLOBALS) {
                let bytes = (word(&mfx, record + 24)? & 0xffff) * 4;
                assert_eq!(bytes, if key == CB_MATERIAL_HASH { 128 } else { 320 });
            }
            Ok(())
        };
        for key in [
            BS_BLEND_ALPHA,
            DS_ZTEST_WRITE,
            RS_MESH_CN,
            RS_MESH,
            EffectCull::Front.state(),
        ] {
            check(key)?;
        }
        for wrap in [false, true] {
            for [kind, value, key] in commands(1, wrap) {
                check(key)?;
                if matches!(kind & 15, 0 | 2) {
                    check(value)?;
                }
            }
        }
        Ok(())
    }
}
