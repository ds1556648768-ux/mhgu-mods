//! Shared Frontier emitter and particle mesh conversion.
pub mod equipment;
pub mod native;
pub mod sheet;
use crate::model;
use crate::{
    fmod::{
        ADDRESS_WORD, COLOR_SOURCE_WORD, Component, FILTER_WORD, FOG_WORD, Fmod, LIGHTING_WORD,
        Object, RENDERING, RENDERING_WORDS, TINT_WORD,
    },
    image, pac,
};
use anyhow::{Context, Result, ensure};
use mhgu_resource::{
    arc::{self, Asset},
    model::{MeshGroup, particle_mesh, particle_rgba},
    mrl::{EffectCull, EffectMaterial, encode_effects},
    tex,
};
use std::collections::{BTreeMap, btree_map::Entry};

pub fn half(data: &[u8], at: usize) -> Result<u16> {
    Ok(u16::from_le_bytes(
        data.get(at..at + 2)
            .context("short effect record")?
            .try_into()?,
    ))
}

// The first generator in w00_000 uses mask 1. Use its EFL proof for our
// single-generator lists, including GU's attachment and lifetime defaults.
pub fn particle_proof(weapon: &[arc::Entry<'_>]) -> Result<[u8; 160]> {
    let pel = weapon
        .iter()
        .find(|e| e.kind == 0x5a525c16 && e.name == r"effect\pel\pl\w00_000")
        .context("missing great sword proof list")?
        .unpack()?;
    ensure!(
        pel.starts_with(b"PEL\0\x0f\0\0\0"),
        "unexpected native PEL version"
    );
    let mut tail = &pel[8..];
    for _ in 0..3 {
        let count = u32::from_le_bytes(tail.get(..4).context("short PEL group")?.try_into()?);
        tail = &tail[4..];
        for _ in 0..count {
            let (len, rest) = tail.split_first().context("short PEL name")?;
            let (name, rest) = rest
                .split_at_checked(usize::from(*len))
                .context("short PEL name")?;
            let (len, rest) = rest.split_first().context("short PEL script")?;
            let (_, rest) = rest
                .split_at_checked(usize::from(*len))
                .context("short PEL script")?;
            let (body, next) = rest.split_at_checked(160).context("short PEL record")?;
            tail = next;
            if name == br"effect\pl\w00\w00_000"
                && body[61] == 0
                && body[72..76] == 1u32.to_le_bytes()
            {
                return Ok(body.try_into()?);
            }
        }
    }
    anyhow::bail!("missing great sword EFL proof for generator 0")
}

/// Use a derived atlas for one mesh and retain the source for all other meshes.
pub struct MeshMask {
    pub mesh: u16,
    pub encode: fn(&image::Image) -> Result<Vec<u8>>,
}

pub fn mesh_assets(
    bytes: &[u8],
    images: &[u8],
    playback: &mut native::Compiler,
    namespace: &str,
    mask: Option<MeshMask>,
    bindings: &mut String,
) -> Result<Vec<Asset>> {
    mesh_bank_assets(
        &Fmod::parse(bytes)?,
        images,
        playback,
        namespace,
        mask,
        bindings,
        0..usize::MAX,
    )
}

/// Draw state of one FMOD object. Add materials in the same order as MOD
/// slots, then bind the completed state to the object's EFL layers.
pub struct MeshStyle {
    material_color: bool,
    pub vertex_colors: Option<Vec<[u8; 4]>>,
    wrap: bool,
    draw: MeshDraw,
}

struct MeshDraw {
    fog: bool,
    lights: u8,
    runtime_tint: bool,
    // One pair of RGB coefficients per material draw. Vertex-colour
    // meshes use the vertex itself for both terms (81011C08).
    lighting: Vec<[[f32; 3]; 2]>,
}

impl MeshStyle {
    pub fn read(obj: &Object<'_>) -> Result<Self> {
        // An absent block leaves the sampler alone (81001712, 8172D068,
        // 8172CB68). Zero overrides select vertex color, fog and linear wrap.
        let state = obj
            .components
            .iter()
            .find(|c| c.block().header.kind == RENDERING);
        let words = match state {
            None => &[0; RENDERING_WORDS],
            Some(Component::Rendering(render)) => &render.words,
            Some(other) => anyhow::bail!(
                "invalid FX render state count {}",
                other.block().header.count
            ),
        };
        ensure!(words[FILTER_WORD] == 0, "unsupported FX texture filter");
        let material_color = match words[COLOR_SOURCE_WORD] {
            0 => false,
            1 => true,
            mode => anyhow::bail!("unsupported FX color source {mode}"),
        };
        let vertex_colors = match obj.colors() {
            Some(colors) if !material_color => Some(
                colors
                    .values
                    .iter()
                    .map(|rgba| particle_rgba(rgba.map(|x| x / 255.)))
                    .collect(),
            ),
            _ => None,
        };
        Ok(Self {
            material_color,
            vertex_colors,
            wrap: match words[ADDRESS_WORD] {
                0 => true,
                1 => false,
                mode => anyhow::bail!("unsupported FX texture addressing {mode}"),
            },
            draw: MeshDraw {
                fog: match words[FOG_WORD] {
                    0 => true,
                    1 | 2 => false,
                    mode => anyhow::bail!("unsupported FX fog mode {mode}"),
                },
                // 8172CC02 maps the word through 8258BCA0. 81011588
                // submits one or three directions for states 0x100/0x200.
                lights: match words[LIGHTING_WORD] {
                    0 => 0,
                    1 => 1,
                    2..=4 => 3,
                    mode => anyhow::bail!("unsupported FX lighting mode {mode}"),
                },
                runtime_tint: match words[TINT_WORD] {
                    0 => true,
                    1 => false,
                    mode => anyhow::bail!("unsupported FX tint mode {mode}"),
                },
                lighting: Vec::new(),
            },
        })
    }

    pub fn material<'a>(
        &mut self,
        name: &'a str,
        atlas: String,
        mut diffuse: [f32; 4],
        ambient: [f32; 4],
    ) -> EffectMaterial<'a> {
        if self.material_color && self.draw.lights != 0 {
            // 81012112 uses independent ambient and diffuse RGB. Factor
            // their common scale into fAlbedoColor, including channels with
            // zero diffuse and nonzero ambient. Leave material alpha alone.
            let mut weights = [[0.; 3]; 2];
            for i in 0..3 {
                let base = diffuse[i].max(ambient[i]);
                if base > 0. {
                    weights[0][i] = ambient[i] / base;
                    weights[1][i] = diffuse[i] / base;
                }
                diffuse[i] = base;
            }
            self.draw.lighting.push(weights);
        }
        EffectMaterial {
            name,
            atlas,
            wrap: self.wrap,
            cull: EffectCull::None,
            color: if self.material_color {
                diffuse
            } else {
                [1.; 4]
            },
            emission: [0.; 3],
        }
    }

    pub fn bind(&self, playback: &mut native::Compiler, mesh: usize) -> Result<()> {
        playback.bind_mesh(mesh, &self.draw)
    }
}

pub fn mesh_bank_assets(
    model: &Fmod<'_>,
    images: &[u8],
    playback: &mut native::Compiler,
    namespace: &str,
    mask: Option<MeshMask>,
    bindings: &mut String,
    ids: core::ops::Range<usize>,
) -> Result<Vec<Asset>> {
    let objects: Vec<_> = model.objects().collect();
    let mats: Vec<_> = model.materials().collect();
    let textures: Vec<_> = model.textures().collect();
    let mut atlases = BTreeMap::new();
    let mut assets = Vec::new();
    let mut white_atlas = false;
    let meshes: Vec<_> = playback.meshes.range(ids.clone()).copied().collect();
    for id in meshes {
        let local = id - ids.start;
        let obj = *objects.get(local).with_context(|| {
            format!(
                "missing effect mesh {local} in bank {:#x} ({} objects)",
                ids.start,
                objects.len()
            )
        })?;
        // Effect atlases retain top-down PNG coordinates. Flipping V selects a different sprite.
        let mut mesh = model::extract_mesh(obj, None, model::TextureV::Source)
            .with_context(|| format!("effect mesh {id}"))?;
        let original_uv = &obj.uvs().context("missing FX UV")?.values;
        let mut style = MeshStyle::read(obj).with_context(|| format!("effect mesh {id}"))?;
        let path = format!(r"effect\{namespace}\m{id}");
        let names: Vec<_> = mesh
            .strips
            .keys()
            .map(|&index| model::material_name(index as usize))
            .collect();
        let mut materials = Vec::with_capacity(names.len());
        let mut sheet_image = None;
        for (slot, (index, strip)) in std::mem::take(&mut mesh.strips).into_iter().enumerate() {
            mesh.strips.insert(u32::try_from(slot)?, strip);
            let mat = mats.get(index as usize).context("missing FX material")?;
            let (material_atlas, binding_tex) = match mat.texture_indices.as_slice() {
                [] => {
                    // Untextured FMOD effect strips modulate solid diffuse/vertex color.
                    let atlas = format!(r"effect\{namespace}\t_white");
                    if !white_atlas {
                        assets.push(Asset {
                            name: atlas.clone(),
                            kind: arc::TEXTURE,
                            data: tex::rgba8_unmipped(1, 1, &[255, 255, 255, 255])?,
                        });
                        white_atlas = true;
                    }
                    (atlas, "white".to_string())
                }
                [ordinal] => {
                    let img = textures
                        .get(*ordinal as usize)
                        .context("missing FX texture binding")?
                        .image_id;
                    let atlas = format!(r"effect\{namespace}\t{}", img as usize + ids.start);
                    let png = match atlases.entry(img) {
                        Entry::Occupied(entry) => entry.into_mut(),
                        Entry::Vacant(entry) => {
                            let png = image::decode(&pac::member(images, img as usize)?)?;
                            assets.push(Asset {
                                name: atlas.clone(),
                                kind: arc::TEXTURE,
                                data: tex::rgba8_unmipped(png.width, png.height, &png.rgba)?,
                            });
                            entry.insert(png)
                        }
                    };
                    let material_atlas =
                        if let Some(mask) = mask.as_ref().filter(|m| id == usize::from(m.mesh)) {
                            let masked_atlas = format!("{path}_alpha");
                            assets.push(Asset {
                                name: masked_atlas.clone(),
                                kind: arc::TEXTURE,
                                data: (mask.encode)(png)?,
                            });
                            masked_atlas
                        } else {
                            atlas
                        };
                    if names.len() == 1 {
                        sheet_image = Some(img);
                    }
                    (material_atlas, img.to_string())
                }
                _ => anyhow::bail!("expected at most one effect atlas"),
            };
            let mut diffuse = mat.diffuse_rgba();
            let mut ambient = mat.ambient_rgba();
            if let Some(rgb) = playback.material_rgb(id) {
                ensure!(
                    style.material_color,
                    "material override on vertex-colour mesh {id}"
                );
                diffuse[..3].copy_from_slice(&rgb);
                ambient[..3].copy_from_slice(&rgb);
            }
            materials.push(style.material(&names[slot], material_atlas, diffuse, ambient));
            bindings.push_str(&format!("{id}\t{index}\t0\t{binding_tex}\n"));
        }
        let sheet_source = || {
            sheet_image
                .and_then(|img| atlases.get(&img))
                .with_context(|| {
                    format!("animated atlas needs one textured material on FX mesh {id}")
                })
        };
        let mut emit = |path: String, mesh: &MeshGroup, sheet: Option<Vec<u8>>| -> Result<()> {
            let mrl = if let Some(data) = sheet {
                assets.push(Asset {
                    name: path.clone(),
                    kind: arc::TEXTURE,
                    data,
                });
                // A baked sheet has its own UV bounds, independent of the original atlas.
                encode_effects(&[EffectMaterial {
                    atlas: path.clone(),
                    wrap: false,
                    ..materials[0]
                }])?
            } else {
                encode_effects(&materials)?
            };
            assets.push(Asset {
                name: path.clone(),
                kind: arc::MATERIAL,
                data: mrl,
            });
            assets.push(Asset {
                name: path,
                kind: arc::MODEL,
                data: particle_mesh(mesh, &names, style.vertex_colors.as_deref())?,
            });
            Ok(())
        };
        emit(path, &mesh, None)?;
        for sheet in playback.sheets.iter().filter(|s| usize::from(s.mesh) == id) {
            let png = sheet_source()?;
            let data = sheet.texture(
                &mut mesh,
                original_uv,
                png,
                style.wrap,
                style.draw.runtime_tint,
            )?;
            emit(sheet.path(namespace), &mesh, Some(data))?;
        }
        for sheet in playback
            .tile_sheets
            .iter()
            .filter(|s| usize::from(s.mesh) == id)
        {
            let png = sheet_source()?;
            let data = sheet.texture(&mut mesh, original_uv, png)?;
            emit(sheet.path(namespace), &mesh, Some(data))?;
        }
        style.bind(playback, id)?;
    }
    Ok(assets)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fmod::{COLORS, FILE, MAIN, OBJECT, RENDERING_VERSION};
    use crate::test_support::{block, words};

    fn mesh(count: u32, fields: &[(usize, u32)]) -> Vec<u8> {
        let mut state = [0u32; RENDERING_WORDS];
        state[0] = RENDERING_VERSION;
        for &(field, value) in fields {
            state[field] = value;
        }
        let mut body = block(RENDERING, count, &words(&state));
        body.extend(block(
            COLORS,
            1,
            &words(&[255f32, 192., 0., 128.].map(f32::to_bits)),
        ));
        block(FILE, 1, &block(MAIN, 1, &block(OBJECT, 2, &body)))
    }

    #[test]
    fn color_source_applies_one_tint_and_preserves_alpha() -> Result<()> {
        let diffuse = [0.75, 0.25, 0.5, 0.125];
        for source in [0, 1] {
            let data = mesh(1, &[(COLOR_SOURCE_WORD, source), (FOG_WORD, 2)]);
            let model = Fmod::parse(&data)?;
            let obj = model.objects().next().unwrap();
            let mut style = MeshStyle::read(obj)?;
            let mat = style.material("test", "atlas".into(), diffuse, [0.; 4]);
            assert!(!style.draw.fog);
            assert_eq!(mat.emission, [0.; 3]);
            if source == 1 {
                assert_eq!(mat.color, diffuse);
                assert!(style.vertex_colors.is_none());
            } else {
                assert_eq!(mat.color, [1.; 4]);
                assert_eq!(style.vertex_colors.unwrap(), [[128, 110, 0, 128]]);
            }
        }
        Ok(())
    }

    #[test]
    fn lighting_and_runtime_tint_are_independent_of_the_color_source() -> Result<()> {
        for (word, expected) in [(0, 0), (1, 1), (2, 3), (3, 3), (4, 3)] {
            for source in [0, 1] {
                for tint in [0, 1] {
                    let data = mesh(
                        1,
                        &[
                            (COLOR_SOURCE_WORD, source),
                            (LIGHTING_WORD, word),
                            (TINT_WORD, tint),
                        ],
                    );
                    let model = Fmod::parse(&data)?;
                    let mut style = MeshStyle::read(model.objects().next().unwrap())?;
                    let diffuse = [0., 0.75, 0., 0.25];
                    let mat = style.material("a", "t".into(), diffuse, [0.5, 0.375, 0., 1.]);
                    assert_eq!(style.draw.lights, expected);
                    assert_eq!(style.draw.runtime_tint, tint == 0);
                    if source == 1 && expected != 0 {
                        assert_eq!(mat.color, [0.5, 0.75, 0., 0.25]);
                        assert_eq!(style.draw.lighting, [[[1., 0.5, 0.], [0., 1., 0.]]]);
                    } else {
                        assert_eq!(mat.color, if source == 0 { [1.; 4] } else { diffuse });
                        assert!(style.draw.lighting.is_empty());
                    }
                }
            }
        }
        Ok(())
    }

    #[test]
    fn only_absent_fx_state_uses_the_default_sampler() -> Result<()> {
        fn sampler(count: u32, filter: u32, address: u32) -> Result<bool> {
            let data = mesh(count, &[(FILTER_WORD, filter), (ADDRESS_WORD, address)]);
            let fmod = Fmod::parse(&data)?;
            Ok(MeshStyle::read(fmod.objects().next().unwrap())?.wrap)
        }
        let data = block(FILE, 1, &block(MAIN, 1, &block(OBJECT, 0, &[])));
        let model = Fmod::parse(&data)?;
        let style = MeshStyle::read(model.objects().next().unwrap())?;
        assert!(style.wrap && style.draw.fog && !style.material_color);
        assert_eq!(style.draw.lights, 0);
        assert!(style.draw.runtime_tint);
        assert!(sampler(1, 0, 0)?);
        assert!(!sampler(1, 0, 1)?);
        assert!(sampler(2, 0, 0).is_err());
        assert!(sampler(1, 1, 0).is_err());
        assert!(sampler(1, 0, 2).is_err());
        for field in [
            (COLOR_SOURCE_WORD, 3),
            (FOG_WORD, 3),
            (LIGHTING_WORD, 5),
            (TINT_WORD, 2),
        ] {
            let data = mesh(1, &[field]);
            let model = Fmod::parse(&data)?;
            assert!(MeshStyle::read(model.objects().next().unwrap()).is_err());
        }
        Ok(())
    }
}
