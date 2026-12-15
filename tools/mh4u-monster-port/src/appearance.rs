//! Preserve the source rig, material maps, draw groups and shadow passes.
use anyhow::{Context, Result, ensure};
use glam::Vec3;
use mh4u_resource::{
    arc::{self as m4_arc, Asset as ArcAsset},
    model::ModFile,
    mrl::{BS_ADD_ALPHA, BS_BLEND_ALPHA, BS_SOLID, MrlFile, MrlMaterial},
    tex,
};
use mhgu_resource::{
    arc::{self as gu_arc, Asset as GuAsset},
    model::{
        Bone, GroupedSkinMesh, MeshGroup, SkinLayers, StaticPart, Vertex, encode_skinned_grouped,
        static_prop_parts,
    },
    mrl::{self as gu_mrl, Material as GuMaterial, SkinBlend},
    tex as gu_tex,
};
use std::collections::BTreeMap;

pub(super) fn mrl_albedo<'a>(mrl: &'a MrlFile, mat: &MrlMaterial) -> Option<&'a str> {
    mat.albedo_tex
        .and_then(|i| mrl.textures.get(i))
        .map(|t| t.path.as_str())
}

/// Both monster encoders emit one draw per input mesh in source order.
/// The six em001 proxies and its severed tail use 0xe6c8 in 4U and 0xe4c0
/// in GU. Their material and group may also be used by visible geometry.
fn apply_shadow_passes(source: &ModFile, model: &mut [u8]) -> Result<()> {
    let count = usize::from(u16::from_le_bytes(model[8..10].try_into()?));
    let start = u32::from_le_bytes(model[48..52].try_into()?) as usize;
    ensure!(count == source.meshes.len(), "monster draw count changed");
    let rows = model
        .get_mut(start..start + count * 48)
        .context("short GU draw table")?;
    for (mesh, row) in source.meshes.iter().zip(rows.chunks_exact_mut(48)) {
        let binding = u32::from_le_bytes(row[4..8].try_into()?);
        ensure!(
            binding & 0xfff == u32::from(mesh.group_id)
                && (binding >> 12) & 0xfff == u32::from(mesh.material_index),
            "monster draw order changed"
        );
        if mesh.pass_mask == 0xe6c8 {
            row[..2].copy_from_slice(&0xe4c0u16.to_le_bytes());
        }
    }
    Ok(())
}

pub(super) fn convert_skinned_body(
    mod_file: &ModFile,
    mrl_file: &MrlFile,
    src_arc: &[ArcAsset],
    skin_mrl_tpl: &[u8],
    sphere_tpl: &[u8],
    tag_name: &str,
) -> Result<(Vec<GuAsset>, Vec<u8>, Vec<u8>)> {
    let mut tex_assets = Vec::new();
    let mut tex_paths = Vec::new();
    let mut tex_idx_by_src: BTreeMap<String, usize> = BTreeMap::new();

    let mut maps = gu_mrl::SkinMaps::new(sphere_tpl);
    let mut masks = BTreeMap::new();
    // Register body textures referenced by MRL materials.
    for mat in &mrl_file.materials {
        let Some(src_path) = mrl_albedo(mrl_file, mat) else {
            continue;
        };
        if tex_idx_by_src.contains_key(src_path) {
            continue;
        }
        let asset = m4_arc::find_asset(src_arc, src_path, m4_arc::TEXTURE)
            .with_context(|| format!("missing body texture {src_path}"))?;
        let decoded = tex::decode(&asset.data)?;
        // Opaque skin uses the fourth channel as a mask. Alpha-weighted GU mip
        // generation must not drop RGB in the black portions of that mask.
        let uses_opacity = mrl_file.materials.iter().any(|m| {
            mrl_albedo(mrl_file, m) == Some(src_path)
                && (m.flags & 0x0100_0000 != 0 || m.blend_state != BS_SOLID)
        });
        if !uses_opacity && decoded.format == tex::FMT_ETC1A4 {
            // GU's BM+A sampler reads red. Keep the same data in alpha for
            // shader variants that use a packed BM, without weighting base RGB.
            let mask: Vec<u8> = decoded
                .rgba()
                .chunks_exact(4)
                .flat_map(|p| [p[3], p[3], p[3], 255])
                .collect();
            let leaf = src_path.rsplit('\\').next().unwrap_or(src_path);
            let path = format!(r"enemy\{tag_name}\tex\{leaf}+A");
            masks.insert(src_path, tex_paths.len());
            tex_paths.push(path.clone());
            tex_assets.push(GuAsset {
                name: path,
                kind: gu_arc::TEXTURE,
                data: gu_tex::rgba8(decoded.width, decoded.height, &mask)?,
            });
        }
        let gu_bytes = if uses_opacity {
            gu_tex::rgba8(decoded.width, decoded.height, decoded.rgba())?
        } else {
            gu_tex::rgba8_with_mask(decoded.width, decoded.height, decoded.rgba())?
        };
        let leaf = src_path.rsplit('\\').next().unwrap_or(src_path);
        let gu_path = format!(r"enemy\{tag_name}\tex\{leaf}");
        let idx = tex_paths.len();
        tex_paths.push(gu_path.clone());
        tex_idx_by_src.insert(src_path.to_owned(), idx);
        tex_assets.push(GuAsset {
            name: gu_path,
            kind: gu_arc::TEXTURE,
            data: gu_bytes,
        });
    }
    // Only the additive layer lacks a material mask.
    let spec_path = format!(r"enemy\{tag_name}\tex\spec_flat");
    let spec_idx = tex_paths.len();
    tex_paths.push(spec_path.clone());
    tex_assets.push(GuAsset {
        name: spec_path,
        kind: gu_arc::TEXTURE,
        data: gu_tex::rgba8(4, 4, &[0, 0, 0, 255].repeat(16))?,
    });

    // Build MRL matching MOD material_names order.
    let mut gu_mats = Vec::with_capacity(mod_file.material_names.len());
    let mut blends = BTreeMap::new();
    let mut sort_keys = BTreeMap::new();
    for (mi, name) in mod_file.material_names.iter().enumerate() {
        let mat = mrl_file
            .find_by_name(name)
            .with_context(|| format!("missing body material {name}"))?;
        let src = mrl_albedo(mrl_file, mat).context("missing base texture")?;
        let albedo = *tex_idx_by_src
            .get(src)
            .with_context(|| format!("missing body albedo {name}"))?;
        if let Some(&mask) = masks.get(src) {
            maps.specular.insert(mi as u32, mask);
        }
        if mat.class_hash == 0x3c89_94e1 {
            maps.constant_fog.insert(mi as u32);
        }
        if mat.blend_state == BS_SOLID
            && let Some(ti) = mat.sphere_texture()
        {
            let path = &mrl_file.textures[ti].path;
            let index = if let Some(&index) = tex_idx_by_src.get(path) {
                index
            } else {
                let asset = m4_arc::find_asset(src_arc, path, m4_arc::TEXTURE)?;
                let image = tex::decode(&asset.data)?;
                let leaf = path.rsplit('\\').next().context("empty sphere map path")?;
                let name = format!(r"enemy\{tag_name}\tex\{leaf}");
                let index = tex_paths.len();
                tex_paths.push(name.clone());
                tex_idx_by_src.insert(path.clone(), index);
                tex_assets.push(GuAsset {
                    name,
                    kind: gu_arc::TEXTURE,
                    data: gu_tex::rgba8(image.width, image.height, image.rgba())?,
                });
                index
            };
            maps.sphere.insert(mi as u32, index);
            // The GU sphere variant reads its mask from the BM alpha channel.
            maps.specular.insert(mi as u32, albedo);
        }
        let blend = match mat.blend_state {
            BS_SOLID => None,
            0xc406_40b7 => Some(SkinBlend::MonsterOverlay),
            BS_ADD_ALPHA => Some(SkinBlend::AddAlpha),
            BS_BLEND_ALPHA => Some(SkinBlend::Alpha),
            other => anyhow::bail!("unsupported body blend {other:#x} in {name}"),
        };
        if let Some(blend) = blend {
            blends.insert(mi as u32, blend);
            sort_keys.insert(mi as u32, 0x20u8);
        }
        gu_mats.push(GuMaterial {
            name: name.clone(),
            albedo,
            cutout: mat.flags & 0x0100_0000 != 0,
        });
    }
    let gu_mrl_bytes = gu_mrl::encode_skin_with_maps(
        skin_mrl_tpl,
        &tex_paths,
        &gu_mats,
        spec_idx,
        &blends,
        None,
        Some(&maps),
    )?;

    if mod_file.bones.is_empty() {
        return Ok((tex_assets, gu_mrl_bytes, static_model(mod_file)?));
    }

    // Build skinned MOD preserving bones, exact logical IDs, and sparse draw groups.
    let joints: Vec<Bone> = mod_file
        .bones
        .iter()
        .map(|b| Bone {
            parent: b.parent,
            local: b.local,
            world: b.world,
        })
        .collect();
    let logical: Vec<u8> = mod_file.bones.iter().map(|b| b.id).collect();
    let mut objects = Vec::with_capacity(mod_file.meshes.len());
    for mesh in &mod_file.meshes {
        let vertices: Vec<Vertex> = mesh
            .vertices
            .iter()
            .map(|v| Vertex {
                position: v.position,
                normal: v.normal,
                uv: v.uv,
                tangent: Vec3::ZERO,
                bitangent: Vec3::ZERO,
                bones: v.bones,
                weights: v.weights,
            })
            .collect();
        let mut strips = BTreeMap::new();
        strips.insert(u32::from(mesh.material_index), mesh.strip_indices.clone());
        objects.push(GroupedSkinMesh {
            group_id: mesh.group_id,
            mesh: MeshGroup { vertices, strips },
        });
    }
    let layers = SkinLayers {
        sort_keys,
        ..SkinLayers::default()
    };
    let mut gu_mod_bytes = encode_skinned_grouped(
        &joints,
        &objects,
        &mod_file.material_names,
        &logical,
        &layers,
    )?;

    apply_shadow_passes(mod_file, &mut gu_mod_bytes)?;
    Ok((tex_assets, gu_mrl_bytes, gu_mod_bytes))
}

fn static_model(model: &ModFile) -> Result<Vec<u8>> {
    let mut vertices = Vec::new();
    let mut parts_owned: Vec<(u16, u32, Vec<u16>)> = Vec::new();
    for mesh in &model.meshes {
        let base = u16::try_from(vertices.len())?;
        for v in &mesh.vertices {
            vertices.push(Vertex {
                position: v.position,
                normal: v.normal,
                uv: v.uv,
                tangent: Vec3::ZERO,
                bitangent: Vec3::ZERO,
                bones: [0; 4],
                weights: [0.0; 4],
            });
        }
        let strip: Vec<u16> = mesh
            .strip_indices
            .iter()
            .map(|&idx| {
                if idx == u16::MAX {
                    Ok(idx)
                } else {
                    idx.checked_add(base).context("static model index overflow")
                }
            })
            .collect::<Result<_>>()?;
        parts_owned.push((mesh.group_id, u32::from(mesh.material_index), strip));
    }
    let parts: Vec<StaticPart<'_>> = parts_owned
        .iter()
        .map(|(g, m, s)| StaticPart {
            group: *g,
            material: *m,
            strip: s.as_slice(),
        })
        .collect();
    let mut mod_bytes = static_prop_parts(&vertices, &parts, &model.material_names)?;
    apply_shadow_passes(model, &mut mod_bytes)?;

    Ok(mod_bytes)
}

pub(super) fn convert_tail_prop(
    tail_mod: &ModFile,
    tail_mrl_bytes: &[u8],
    body_tex_paths: &[String],
    spec_idx: usize,
    skin_mrl_tpl: &[u8],
    sphere_tpl: &[u8],
) -> Result<(Vec<u8>, Vec<u8>)> {
    let mod_bytes = static_model(tail_mod)?;
    let mrl = MrlFile::parse(tail_mrl_bytes)?;
    let mut maps = gu_mrl::SkinMaps::new(sphere_tpl);
    let mut mats = Vec::with_capacity(tail_mod.material_names.len());
    let texture_index = |i: usize| -> Result<usize> {
        let leaf = mrl
            .textures
            .get(i)
            .context("invalid tail texture reference")?
            .path
            .rsplit('\\')
            .next()
            .context("empty tail texture")?;
        body_tex_paths
            .iter()
            .position(|tp| tp.rsplit('\\').next() == Some(leaf))
            .with_context(|| format!("missing tail texture {leaf}"))
    };
    for (i, name) in tail_mod.material_names.iter().enumerate() {
        let mat = mrl.find_by_name(name).context("missing tail material")?;
        let albedo = texture_index(mat.albedo_tex.context("missing tail albedo")?)?;
        if let Some(ti) = mat.sphere_texture() {
            maps.sphere.insert(i as u32, texture_index(ti)?);
            maps.specular.insert(i as u32, albedo);
        }
        mats.push(GuMaterial {
            name: name.clone(),
            albedo,
            cutout: false,
        });
    }
    let mrl_bytes = gu_mrl::encode_skin_with_maps(
        skin_mrl_tpl,
        body_tex_paths,
        &mats,
        spec_idx,
        &BTreeMap::new(),
        None,
        Some(&maps),
    )?;
    Ok((mrl_bytes, mod_bytes))
}
