//! Preserve the source rig, material maps, draw groups and shadow passes.
mod animation;
use anyhow::{Context, Result, ensure};
use mh4u_resource::{
    arc::{self as m4_arc, Asset as ArcAsset},
    model::{ModFile, ModVertex},
    mrl::animation::{Color, Track},
    mrl::{BS_ADD_ALPHA, BS_BLEND_ALPHA, BS_SOLID, MrlFile, MrlMaterial, RS_MESH, RS_MESH_CN},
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
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn mrl_albedo<'a>(mrl: &'a MrlFile, mat: &MrlMaterial) -> Option<&'a str> {
    mat.albedo_tex
        .and_then(|i| mrl.textures.get(i))
        .map(|t| t.path.as_str())
}

fn vertex(v: &ModVertex) -> Vertex {
    let tangent = v.tangent.truncate();
    Vertex {
        position: v.position,
        normal: v.normal,
        uv: v.uv,
        tangent,
        bitangent: v.normal.cross(tangent) * v.tangent.w,
        bones: v.bones,
        weights: v.weights,
    }
}

fn normal_path<'a>(mrl: &'a MrlFile, mat: &MrlMaterial) -> Option<&'a str> {
    let path = mrl.textures.get(mat.normal_tex?)?.path.as_str();
    (mat.blend_state == BS_SOLID && path.ends_with("_NM_MIRROR")).then_some(path)
}

fn mirror_maps(raw: &[u8]) -> Result<(Vec<u8>, Vec<u8>)> {
    let image = tex::decode(raw)?;
    ensure!(
        image.faces == 1 && image.format == tex::FMT_ETC1A4 && image.width % 2 == 0,
        "expected a pair of ETC1A4 normal maps"
    );
    // The two halves use opposite tangent-space Y. The right half matches
    // GU's (U, 1-V) vertices. Alpha is specular intensity, not opacity.
    let width = image.width / 2;
    let mut normal = Vec::with_capacity((width * image.height * 4) as usize);
    let mut mask = Vec::with_capacity(normal.capacity());
    for row in image.rgba().chunks_exact(image.width as usize * 4) {
        for &[r, g, b, a] in row[width as usize * 4..].as_chunks::<4>().0 {
            normal.extend([r, g, b, 255]);
            mask.extend([a, a, a, 255]);
        }
    }
    Ok((
        gu_tex::rgba8(width, image.height, &normal)?,
        gu_tex::rgba8(width, image.height, &mask)?,
    ))
}

fn bind_normal(
    mat: &MrlMaterial,
    maps: &mut gu_mrl::SkinMaps<'_>,
    index: u32,
    normal: usize,
    specular: usize,
) -> Result<bool> {
    let standard = mat
        .standard
        .context("missing CBMaterialStd on normal-mapped skin")?;
    maps.normal.insert(
        index,
        gu_mrl::NormalMappedSkin {
            normal,
            specular,
            diffuse: standard.diffuse,
            double_sided: mat.raster_state == RS_MESH_CN,
        },
    );
    Ok(standard.albedo_alpha && mat.flags & 0x0100_0000 != 0)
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
    for (mesh, row) in source.meshes.iter().zip(rows.as_chunks_mut::<48>().0) {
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

// Preserve the light strips' CBMaterialConstant and the unlit, alpha-blended
// sheets drawn between them. A lit opaque skin never samples their soft mask.
fn unlit_layer(mat: &MrlMaterial) -> Option<gu_mrl::UnlitSkin> {
    let color = match mat.blend_state {
        BS_ADD_ALPHA => mat.constant_color?,
        BS_BLEND_ALPHA => {
            let s = mat.standard?;
            if !s.albedo_alpha || s.emission != [1.; 3] || s.diffuse[..3] != [0.; 3] {
                return None;
            }
            s.albedo
        }
        _ => return None,
    };
    let double_sided = mat.raster_state == RS_MESH_CN;
    let bias = if double_sided {
        0
    } else {
        // 4U MFX RSMesh through RSMeshBias12 occupy slots de..ea.
        (mat.raster_state & 0xfff).checked_sub(RS_MESH & 0xfff)?
    };
    (bias <= 12).then_some(gu_mrl::UnlitSkin {
        // The complete MRL pass writes the original UV keys once.
        uv_anim: gu_mrl::StageUvAnim::None,
        color,
        double_sided,
        depth_bias: bias as u8,
    })
}

pub(super) fn convert_skinned_body(
    mod_file: &ModFile,
    mrl_file: &MrlFile,
    tail_mrl: Option<&MrlFile>,
    src_arc: &[ArcAsset],
    inputs: &super::Inputs<'_>,
    tag_name: &str,
) -> Result<(Vec<GuAsset>, Vec<u8>, Vec<u8>)> {
    let mut tex_assets = Vec::new();
    let mut tex_paths = Vec::new();
    let mut tex_idx_by_src: BTreeMap<String, usize> = BTreeMap::new();

    let mut maps = gu_mrl::SkinMaps::new(inputs.sphere_mrl);
    let mut masks = BTreeMap::new();
    let mut normals = BTreeMap::new();
    for mrl in std::iter::once(mrl_file).chain(tail_mrl) {
        for path in mrl.materials.iter().filter_map(|mat| normal_path(mrl, mat)) {
            if normals.contains_key(path) {
                continue;
            }
            let asset = m4_arc::find_asset(src_arc, path, m4_arc::TEXTURE)?;
            let (normal, mask) = mirror_maps(&asset.data)?;
            let leaf = path
                .rsplit('\\')
                .next()
                .context("missing normal map name")?;
            let first = tex_paths.len();
            for (suffix, data) in [("", normal), ("+A", mask)] {
                let name = format!(r"enemy\{tag_name}\tex\{leaf}{suffix}");
                tex_paths.push(name.clone());
                tex_assets.push(GuAsset {
                    name,
                    kind: gu_arc::TEXTURE,
                    data,
                });
            }
            normals.insert(path, (first, first + 1));
        }
    }
    // Resolve texture users before encoding. Texture keys can be the only
    // reference to a map. Importing the whole MRL directory would also
    // duplicate split normal maps and include unrelated shader resources.
    let mut animations = Vec::with_capacity(mod_file.material_names.len());
    let mut albedos: BTreeMap<&str, Vec<_>> = BTreeMap::new();
    let mut spheres = BTreeSet::new();
    let dual: BTreeSet<_> = mod_file
        .meshes
        .iter()
        .filter(|mesh| !mesh.secondary_uv.is_empty())
        .map(|mesh| usize::from(mesh.material_index))
        .collect();
    let dual_template = if dual.is_empty() {
        None
    } else {
        Some(super::monster_mrl(&inputs.args.romfs, "em003_00")?)
    };
    maps.secondary_template = dual_template.as_deref();
    for (index, name) in mod_file.material_names.iter().enumerate() {
        let mat = mrl_file
            .find_by_name(name)
            .with_context(|| format!("missing body material {name}"))?;
        if let Some(path) = mrl_albedo(mrl_file, mat) {
            albedos.entry(path).or_default().push(mat);
        }
        // The 4U second sampler is an albedo layer on dual-UV draws,
        // a sphere map on other monster skins.
        if dual.contains(&index) {
            let ti = mat.sphere_texture().context("missing dual-UV texture")?;
            albedos
                .entry(&mrl_file.textures[ti].path)
                .or_default()
                .push(mat);
        }
        let clips = mat
            .animations()
            .with_context(|| format!("material {name}"))?;
        for track in clips.iter().flat_map(|clip| &clip.tracks) {
            if let Track::Texture { sphere, keys } = track {
                for &(_, id) in keys {
                    if id == 0 {
                        continue;
                    }
                    let texture = mrl_file
                        .textures
                        .get(id as usize - 1)
                        .context("bad animated texture index")?;
                    ensure!(
                        texture.kind == m4_arc::TEXTURE,
                        "invalid animated texture for {name}"
                    );
                    if *sphere && !dual.contains(&index) {
                        spheres.insert(texture.path.as_str());
                    } else {
                        albedos.entry(&texture.path).or_default().push(mat);
                    }
                }
            }
        }
        animations.push((mat, clips));
    }
    for (src_path, materials) in albedos {
        let asset = m4_arc::find_asset(src_arc, src_path, m4_arc::TEXTURE)
            .with_context(|| format!("missing body texture {src_path}"))?;
        let decoded = tex::decode(&asset.data)?;
        // Hair can share its base map with the head. Decide whether the
        // fourth channel is opacity or a mask across all users of the map.
        let uses_opacity = materials
            .iter()
            .any(|m| m.flags & 0x0100_0000 != 0 || m.blend_state != BS_SOLID);
        if !uses_opacity
            && decoded.format == tex::FMT_ETC1A4
            && materials.iter().any(|m| normal_path(mrl_file, m).is_none())
        {
            // GU's BM+A sampler reads red. Keep the same data in alpha for
            // shader variants that use a packed BM, without weighting base RGB.
            let mask: Vec<u8> = decoded
                .rgba()
                .as_chunks::<4>()
                .0
                .iter()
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
    if mrl_file
        .materials
        .iter()
        .all(|mat| mat.albedo_tex.is_none())
    {
        // Some skinned event props are transform carriers with no texture.
        let name = format!(r"enemy\{tag_name}\tex\flat");
        tex_idx_by_src.insert(String::new(), tex_paths.len());
        tex_paths.push(name.clone());
        tex_assets.push(GuAsset {
            name,
            kind: gu_arc::TEXTURE,
            data: gu_tex::rgba8(4, 4, &[255; 64])?,
        });
    }
    // Transparent layers and untextured specular slots use a black mask.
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
    let mut vertex_alpha = Vec::new();
    let mut glow = Vec::new();
    let mut sphere_users = Vec::new();
    for (mi, name) in mod_file.material_names.iter().enumerate() {
        let (mat, clips) = &animations[mi];
        let src = mrl_albedo(mrl_file, mat).unwrap_or_default();
        let albedo = *tex_idx_by_src
            .get(src)
            .with_context(|| format!("missing body albedo {name}"))?;
        if let Some(&mask) = masks.get(src) {
            maps.specular.insert(mi as u32, mask);
        }
        // Unlit eyes such as em049 use MaterialStd with white emission
        // and zero diffuse. GU uses the constant fog permutation instead.
        if mat.class_hash == 0x3c89_94e1
            || (mat.blend_state == BS_SOLID
                && mat
                    .standard
                    .is_some_and(|s| s.emission == [1.; 3] && s.diffuse[..3] == [0.; 3]))
        {
            maps.constant_fog.insert(mi as u32);
        }
        let mut cutout = mat.flags & 0x0100_0000 != 0;
        if let Some(path) = normal_path(mrl_file, mat) {
            let (normal, specular) = normals[path];
            cutout = bind_normal(mat, &mut maps, mi as u32, normal, specular)?;
        }
        let tracks = || clips.iter().flat_map(|clip| &clip.tracks);
        let keyed_sphere =
            tracks().any(|track| matches!(track, Track::Texture { sphere: true, .. }));
        if dual.contains(&mi) {
            let ti = mat.sphere_texture().context("missing dual-UV texture")?;
            let source = &mrl_file.textures[ti].path;
            maps.secondary_albedo
                .insert(mi as u32, tex_idx_by_src[source]);
        } else if keyed_sphere || (mat.blend_state == BS_SOLID && mat.sphere_texture().is_some()) {
            // Even a transparent layer can animate a sphere binding. Some
            // start unbound and select their first texture at playback.
            let initial = mat
                .sphere_texture()
                .map(|ti| mrl_file.textures[ti].path.as_str());
            if let Some(path) = initial {
                spheres.insert(path);
            }
            sphere_users.push((mi as u32, initial));
            maps.specular.insert(mi as u32, albedo);
        }
        let additive = inputs
            .extensions
            .additive_glow
            .contains(&src.rsplit('\\').next().unwrap());
        glow.push(additive);
        let blend = match mat.blend_state {
            BS_SOLID => None,
            0xc406_40b7 => Some(SkinBlend::MonsterOverlay),
            BS_BLEND_ALPHA if additive => Some(SkinBlend::AddAlpha),
            BS_ADD_ALPHA => Some(SkinBlend::AddAlpha),
            BS_BLEND_ALPHA => Some(SkinBlend::Alpha),
            other => anyhow::bail!("unsupported body blend {other:#x} in {name}"),
        };
        if let Some(blend) = blend {
            if let Some(mut layer) = unlit_layer(mat) {
                if tracks().any(|track| matches!(track, Track::Color(Color::Constant, ..))) {
                    // The constant track already includes the source multiplier.
                    layer.color = [1.; 4];
                }
                maps.unlit.insert(mi as u32, layer);
            }
            blends.insert(mi as u32, blend);
            sort_keys.insert(mi as u32, 0x20u8);
        }
        vertex_alpha.push(mat.standard.is_some_and(|s| s.vertex_alpha));
        gu_mats.push(GuMaterial {
            name: name.clone(),
            albedo,
            cutout,
        });
    }
    // Use the same vertex-coloured MaterialConstant permutation as the
    // Frontier converter. Only its shader commands are needed.
    let unlit = if maps.unlit.is_empty() {
        None
    } else {
        let raw = std::fs::read(inputs.args.romfs.join("nativeNX/arc/stage/m02d/a00.arc"))?;
        let material = gu_arc::entries(&raw)?
            .into_iter()
            .find(|e| e.kind == gu_arc::MATERIAL && e.name == r"stage\m02d\m02a00d\m02a00d")
            .context("missing GU MaterialConstant template")?;
        Some(material.unpack()?)
    };
    for path in spheres {
        if tex_idx_by_src.contains_key(path) {
            continue;
        }
        let asset = m4_arc::find_asset(src_arc, path, m4_arc::TEXTURE)?;
        let image = tex::decode(&asset.data)?;
        let leaf = path.rsplit('\\').next().context("empty sphere map path")?;
        let name = format!(r"enemy\{tag_name}\tex\{leaf}");
        tex_idx_by_src.insert(path.to_owned(), tex_paths.len());
        tex_paths.push(name.clone());
        tex_assets.push(GuAsset {
            name,
            kind: gu_arc::TEXTURE,
            data: gu_tex::rgba8(image.width, image.height, image.rgba())?,
        });
    }
    for (index, path) in sphere_users {
        maps.sphere.insert(index, path.map(|p| tex_idx_by_src[p]));
    }
    let mut gu_mrl_bytes = gu_mrl::encode_skin_with_maps(
        inputs.skin_mrl,
        &tex_paths,
        &gu_mats,
        spec_idx,
        &blends,
        unlit.as_deref(),
        Some(&maps),
    )?;

    animation::bind(
        &mut gu_mrl_bytes,
        &gu_mats,
        mrl_file,
        &tex_idx_by_src,
        &maps,
        animations,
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
    let mut layers = SkinLayers {
        sort_keys,
        ..SkinLayers::default()
    };
    for (i, mesh) in mod_file.meshes.iter().enumerate() {
        let id = u32::from(mesh.material_index);
        if !mesh.secondary_uv.is_empty() {
            layers.secondary_uv.insert(i, mesh.secondary_uv.clone());
        }
        if maps.unlit.contains_key(&id) {
            let alpha = vertex_alpha[id as usize];
            layers.colors.insert(
                i,
                mesh.vertices
                    .iter()
                    .map(|v| {
                        let opacity = if alpha { v.color[3] } else { 255 };
                        // Fade the light itself to zero at the outer edge.
                        let light = if glow[id as usize] { opacity >> 1 } else { 127 };
                        [light, light, light, opacity]
                    })
                    .collect(),
            );
        }
        let vertices = mesh.vertices.iter().map(vertex).collect();
        let mut strips = BTreeMap::new();
        strips.insert(u32::from(mesh.material_index), mesh.strip_indices.clone());
        objects.push(GroupedSkinMesh {
            group_id: mesh.group_id,
            mesh: MeshGroup { vertices, strips },
        });
    }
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
        vertices.extend(mesh.vertices.iter().map(vertex));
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
    mrl: &MrlFile,
    body_tex_paths: &[String],
    spec_idx: usize,
    skin_mrl_tpl: &[u8],
    sphere_tpl: &[u8],
) -> Result<(Vec<u8>, Vec<u8>)> {
    let mod_bytes = static_model(tail_mod)?;
    let mut maps = gu_mrl::SkinMaps::new(sphere_tpl);
    let mut mats = Vec::with_capacity(tail_mod.material_names.len());
    let texture_index = |path: &str, suffix: &str| -> Result<usize> {
        let leaf = path.rsplit('\\').next().context("empty tail texture")?;
        let name = format!("{leaf}{suffix}");
        body_tex_paths
            .iter()
            .position(|tp| tp.rsplit('\\').next() == Some(name.as_str()))
            .with_context(|| format!("missing tail texture {name}"))
    };
    for (i, name) in tail_mod.material_names.iter().enumerate() {
        let mat = mrl.find_by_name(name).context("missing tail material")?;
        let albedo = texture_index(mrl_albedo(mrl, mat).context("missing tail albedo")?, "")?;
        let mut cutout = false;
        if let Some(path) = normal_path(mrl, mat) {
            cutout = bind_normal(
                mat,
                &mut maps,
                i as u32,
                texture_index(path, "")?,
                texture_index(path, "+A")?,
            )?;
        }
        if let Some(ti) = mat.sphere_texture() {
            maps.sphere
                .insert(i as u32, Some(texture_index(&mrl.textures[ti].path, "")?));
            maps.specular.insert(i as u32, albedo);
        }
        mats.push(GuMaterial {
            name: name.clone(),
            albedo,
            cutout,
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
