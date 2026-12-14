//! Shared Frontier emitter and particle mesh conversion.
#[path = "hunter_fx/native.rs"]
pub mod native;
#[path = "hunter_fx/sheet.rs"]
pub mod sheet;
use crate::model;
use anyhow::{Context, Result, ensure};
use mhf_resource::{
    fmod::{ADDRESS_WORD, COLOR_SOURCE_WORD, Component, FILTER_WORD, FOG_WORD, Fmod, RENDERING},
    image, pac,
};
use mhgu_resource::{
    arc::{self, Asset},
    tex,
};
use std::collections::{BTreeMap, btree_map::Entry};
const CHARGE_AURA_MESH: u16 = 66;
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

fn charge_aura_texture(source: &image::Image) -> Result<Vec<u8>> {
    // The sprite has opaque near-black texels. Smoothly fade their coverage
    // between RGB intensities 12 and 96 while preserving the bright core.
    let mut rgba = source.rgba.clone();
    for [red, green, blue, alpha] in rgba.as_chunks_mut::<4>().0 {
        let intensity = f32::from((*red).max(*green).max(*blue));
        let t = ((intensity - 12.) / (96. - 12.)).clamp(0., 1.);
        let coverage = t * t * (3. - 2. * t);
        *alpha = (f32::from(*alpha) * coverage).round() as u8;
    }
    tex::rgba8_unmipped(source.width, source.height, &rgba)
}

pub fn mesh_assets(
    bytes: &[u8],
    images: &[u8],
    mrl: &[u8],
    playback: &mut native::Compiler,
    namespace: &str,
    mask_aura: bool,
    bindings: &mut String,
) -> Result<Vec<Asset>> {
    mesh_bank_assets(
        &Fmod::parse(bytes)?,
        images,
        mrl,
        playback,
        namespace,
        mask_aura,
        bindings,
        0..usize::MAX,
    )
}

fn effect_wrap(components: &[Component<'_>]) -> Result<bool> {
    // 81001712 returns -1 for an absent block. 8172D068 clears the override
    // flags, so 8172CB68 leaves the active sampler alone. GU needs a fixed
    // sampler in the MRL. Use the particle bank's normal linear wrap mode.
    let Some(component) = components
        .iter()
        .find(|c| c.block().header.kind == RENDERING)
    else {
        return Ok(true);
    };
    let Component::Rendering(render) = component else {
        anyhow::bail!(
            "invalid FX render state count {}",
            component.block().header.count
        );
    };
    ensure!(
        render.words[FILTER_WORD] == 0,
        "unsupported FX texture filter"
    );
    match render.words[ADDRESS_WORD] {
        0 => Ok(true),
        1 => Ok(false),
        mode => anyhow::bail!("unsupported FX texture addressing {mode}"),
    }
}

#[allow(clippy::too_many_arguments)]
pub fn mesh_bank_assets(
    model: &Fmod<'_>,
    images: &[u8],
    mrl: &[u8],
    playback: &mut native::Compiler,
    namespace: &str,
    mask_aura: bool,
    bindings: &mut String,
    ids: core::ops::Range<usize>,
) -> Result<Vec<Asset>> {
    let objects: Vec<_> = model.objects().collect();
    let mats: Vec<_> = model.materials().collect();
    let textures: Vec<_> = model.textures().collect();
    let mut atlases = BTreeMap::new();
    let mut assets = Vec::new();
    let mut white_atlas = false;
    let mut unfogged = std::collections::BTreeSet::new();
    for &id in playback.meshes.range(ids.clone()) {
        let local = id - ids.start;
        let obj = *objects.get(local).with_context(|| {
            format!(
                "missing effect mesh {local} in bank {:#x} ({} objects)",
                ids.start,
                objects.len()
            )
        })?;
        let mut mesh = model::static_mesh(obj).with_context(|| format!("effect mesh {id}"))?;
        // The model converter uses OBJ-style flipped V for skinned assets.
        // Effect atlases retain the original top-down PNG orientation: flipping
        // V selects a different sprite, not a vertically mirrored copy.
        let original_uv = &obj.uvs().context("missing FX UV")?.values;
        for (vertex, uv) in mesh.vertices.iter_mut().zip(original_uv) {
            vertex.uv = glam::Vec2::from_array(*uv);
        }
        let render = model.rendering_block(local)?;
        let material_color = render.is_some_and(|r| r.words[COLOR_SOURCE_WORD] == 1);
        if let Some(render) = render {
            match render.words[FOG_WORD] {
                0 => {}
                1 | 2 => {
                    unfogged.insert(id);
                }
                mode => anyhow::bail!("unsupported fog mode {mode} for effect mesh {id}"),
            }
        }
        let wrap = effect_wrap(&obj.components).with_context(|| format!("effect mesh {id}"))?;
        let path = format!(r"effect\{namespace}\m{id}");
        let mut names = Vec::new();
        let mut material_atlases = Vec::new();
        let mut diffuse = Vec::new();
        let mut images_used = Vec::new();
        for (index, strip) in std::mem::take(&mut mesh.strips) {
            mesh.strips.insert(u32::try_from(names.len())?, strip);
            let mat = mats.get(index as usize).context("missing FX material")?;
            diffuse.push(mat.diffuse_rgba());
            let (material_atlas, image_used, binding_tex) = match mat.texture_indices.as_slice() {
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
                    (atlas, None, "white".to_string())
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
                    let material_atlas = if id == usize::from(CHARGE_AURA_MESH) && mask_aura {
                        let masked_atlas = format!("{path}_alpha");
                        assets.push(Asset {
                            name: masked_atlas.clone(),
                            kind: arc::TEXTURE,
                            data: charge_aura_texture(png)?,
                        });
                        masked_atlas
                    } else {
                        atlas
                    };
                    (material_atlas, Some(img), img.to_string())
                }
                _ => anyhow::bail!("expected at most one effect atlas"),
            };
            let name = model::material_name(index as usize);
            names.push(name);
            images_used.push(image_used);
            material_atlases.push(material_atlas);
            bindings.push_str(&format!("{id}\t{index}\t0\t{binding_tex}\n"));
        }
        // FMOD selects a single colour source. Store normalized material
        // diffuse per strip; vertex RGBA is in the 0..255 range instead.
        let material = |mut data: Vec<u8>| -> Result<Vec<u8>> {
            if material_color {
                mhgu_resource::mrl::set_effect_diffuse(&mut data, &diffuse)?;
            }
            Ok(data)
        };
        assets.push(Asset {
            name: path.clone(),
            kind: arc::MATERIAL,
            data: material(mhgu_resource::mrl::effect_set(
                mrl,
                &names,
                &material_atlases,
                wrap,
            )?)?,
        });
        let colors = obj.colors().filter(|_| !material_color).map(|c| {
            c.values
                .iter()
                .map(|rgba| rgba.map(|x| x / 255.))
                .collect::<Vec<_>>()
        });
        assets.push(Asset {
            name: path,
            kind: arc::MODEL,
            data: mhgu_resource::model::static_colored(&mesh, &names, colors.as_deref())?,
        });
        for sheet in playback.sheets.iter().filter(|s| usize::from(s.mesh) == id) {
            let [Some(img)] = images_used.as_slice() else {
                anyhow::bail!(
                    "animated atlas spans multiple or untextured materials on FX mesh {id}"
                );
            };
            let png = atlases.get(img).context("missing FX sheet image")?;
            let path = sheet.path(namespace);
            assets.push(Asset {
                name: path.clone(),
                kind: arc::TEXTURE,
                data: sheet.texture(&mut mesh, original_uv, png, wrap)?,
            });
            assets.push(Asset {
                name: path.clone(),
                kind: arc::MATERIAL,
                data: material(mhgu_resource::mrl::effect(mrl, &names[0], &path, false)?)?,
            });
            assets.push(Asset {
                name: path,
                kind: arc::MODEL,
                data: mhgu_resource::model::static_colored(&mesh, &names, colors.as_deref())?,
            });
        }
        for sheet in playback
            .tile_sheets
            .iter()
            .filter(|s| usize::from(s.mesh) == id)
        {
            let [Some(img)] = images_used.as_slice() else {
                anyhow::bail!(
                    "animated atlas spans multiple or untextured materials on FX mesh {id}"
                );
            };
            let png = atlases.get(img).context("missing FX sheet image")?;
            let path = sheet.path(namespace);
            assets.push(Asset {
                name: path.clone(),
                kind: arc::TEXTURE,
                data: sheet.texture(&mut mesh, original_uv, png)?,
            });
            assets.push(Asset {
                name: path.clone(),
                kind: arc::MATERIAL,
                data: material(mhgu_resource::mrl::effect(mrl, &names[0], &path, false)?)?,
            });
            assets.push(Asset {
                name: path,
                kind: arc::MODEL,
                data: mhgu_resource::model::static_colored(&mesh, &names, colors.as_deref())?,
            });
        }
    }
    playback.apply_mesh_fog(&unfogged);
    Ok(assets)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mhf_resource::fmod::{FILE, MAIN, OBJECT, RENDERING_VERSION, RENDERING_WORDS};

    #[test]
    fn only_absent_fx_state_uses_the_default_sampler() -> Result<()> {
        fn sampler(count: u32, filter: u32, address: u32) -> Result<bool> {
            let mut words = [0u32; RENDERING_WORDS];
            words[0] = RENDERING_VERSION;
            words[FILTER_WORD] = filter;
            words[ADDRESS_WORD] = address;
            let mut bytes = words
                .into_iter()
                .flat_map(u32::to_le_bytes)
                .collect::<Vec<_>>();
            for (kind, n) in [(RENDERING, count), (OBJECT, 1), (MAIN, 1), (FILE, 1)] {
                let size = bytes.len() as u32 + 12;
                bytes.splice(..0, [kind, n, size].into_iter().flat_map(u32::to_le_bytes));
            }
            let fmod = Fmod::parse(&bytes)?;
            effect_wrap(&fmod.objects().next().unwrap().components)
        }
        assert!(effect_wrap(&[])?);
        assert!(sampler(1, 0, 0)?);
        assert!(!sampler(1, 0, 1)?);
        assert!(sampler(2, 0, 0).is_err());
        assert!(sampler(1, 1, 0).is_err());
        assert!(sampler(1, 0, 2).is_err());
        Ok(())
    }
}
