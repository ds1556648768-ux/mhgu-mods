//! Convert scenery and individual stage props referenced by a scheduler.
use crate::{
    arc as arc4,
    model::{ModFile, ModMesh},
    mrl::MrlFile,
    tex as tex4,
};
use anyhow::{Context, Result, ensure};
use mhgu_resource::{
    arc::{Asset, MATERIAL, MODEL, TEXTURE},
    model::{GroupedStageMesh, StageMeshGroup, StageVertex, static_stage_grouped_with_normals},
    mrl::encode_lit_stage,
    tex,
};
use std::collections::BTreeMap;

#[derive(Default)]
struct StageTexPool {
    index_by_path: BTreeMap<String, usize>,
    paths: Vec<String>,
    assets: Vec<Asset>,
}

impl StageTexPool {
    fn register(
        &mut self,
        src_arc: &[arc4::Asset],
        src_path: &str,
        rewrite: &impl Fn(&str) -> String,
    ) -> Result<usize> {
        let dst_path = rewrite(src_path);
        if let Some(&idx) = self.index_by_path.get(&dst_path) {
            return Ok(idx);
        }
        let asset = arc4::find_asset(src_arc, src_path, arc4::TEXTURE)
            .with_context(|| format!("missing stage texture {src_path}"))?;
        let decoded =
            tex4::decode(&asset.data).with_context(|| format!("decode MH4U TEX {src_path}"))?;
        ensure!(
            decoded.faces == 1,
            "expected a 2D stage texture at {src_path}"
        );
        let gu_tex = if decoded.rgba().chunks_exact(4).any(|px| px[3] < 255) {
            tex::rgba8_mip_limit(decoded.width, decoded.height, decoded.rgba(), 4)?
        } else {
            tex::rgba8(decoded.width, decoded.height, decoded.rgba())?
        };
        let idx = self.paths.len();
        self.index_by_path.insert(dst_path.clone(), idx);
        self.paths.push(dst_path.clone());
        self.assets.push(Asset {
            name: dst_path,
            kind: TEXTURE,
            data: gu_tex,
        });
        Ok(idx)
    }
}

/// Keep each scene model separate so its scheduler owns visibility and motion.
pub fn convert_static_model(
    src_arc: &[arc4::Asset],
    src_base: &str,
    rewrite: impl Fn(&str) -> String,
) -> Result<Vec<Asset>> {
    let out_model_path = rewrite(src_base);
    let mut tex_pool = StageTexPool::default();
    let mut surfaces = Vec::new();
    let mut grouped_meshes: Vec<GroupedStageMesh> = Vec::new();
    let mut transparent_meshes: Vec<GroupedStageMesh> = Vec::new();

    let mod_asset = arc4::find_asset(src_arc, src_base, arc4::MODEL)?;
    let mrl_asset = arc4::find_asset(src_arc, src_base, arc4::MATERIAL)?;
    let mod_file =
        ModFile::parse(&mod_asset.data).with_context(|| format!("parse MOD {src_base}"))?;
    let mrl_file =
        MrlFile::parse(&mrl_asset.data).with_context(|| format!("parse MRL {src_base}"))?;

    let mut normals = BTreeMap::new();

    for (mi, orig_name) in mod_file.material_names.iter().enumerate() {
        let m = mrl_file
            .find_by_name(orig_name)
            .with_context(|| format!("missing MRL material {src_base}/{orig_name}"))?;
        let ti = m
            .albedo_tex
            .with_context(|| format!("missing albedo binding {src_base}/{orig_name}"))?;
        let albedo_idx = tex_pool.register(src_arc, &mrl_file.textures[ti].path, &rewrite)?;
        if let Some(index) = m.normal_tex {
            let path = &mrl_file.textures[index].path;
            let texture = tex_pool.register(src_arc, path, &rewrite)?;
            normals.insert(mi as u32, texture);
        }
        let draws = mod_file
            .meshes
            .iter()
            .filter(|mesh| usize::from(mesh.material_index) == mi);
        surfaces.push(
            m.stage_surface(orig_name, albedo_idx, draws)
                .with_context(|| format!("convert material {src_base}/{orig_name}"))?,
        );
    }

    // A vertex stream cannot mix plain and normal-mapped draws.
    let mut by_key: BTreeMap<(u16, bool, bool), Vec<&ModMesh>> = BTreeMap::new();
    for mesh in &mod_file.meshes {
        let mi = usize::from(mesh.material_index);
        let surface = surfaces.get(mi).context("missing stage mesh material")?;
        let trans = surface.material.blend.transparent();
        let gid = mesh.group_id;
        let mapped = normals.contains_key(&(mi as u32));
        by_key.entry((gid, trans, mapped)).or_default().push(mesh);
    }

    for ((group_id, transparent, _), list) in by_key {
        let mut vertices: Vec<StageVertex> = Vec::new();
        let mut strips: BTreeMap<u32, Vec<u16>> = BTreeMap::new();
        for mesh in list {
            let base_v = vertices.len();
            if base_v + mesh.vertices.len() > u16::MAX as usize {
                // Flush current batch before overflowing 16-bit vertex indices.
                let g = GroupedStageMesh {
                    group_id,
                    mesh: StageMeshGroup {
                        vertices: std::mem::take(&mut vertices),
                        strips: std::mem::take(&mut strips),
                        transparent,
                    },
                };
                if transparent {
                    transparent_meshes.push(g);
                } else {
                    grouped_meshes.push(g);
                }
            }
            let base_v = vertices.len() as u16;
            for v in &mesh.vertices {
                vertices.push(StageVertex {
                    position: v.position,
                    normal: v.normal,
                    uv: v.uv,
                    color: v.color,
                });
            }
            let mat_id = u32::from(mesh.material_index);
            let dst_strip = strips.entry(mat_id).or_default();
            if !dst_strip.is_empty() && *dst_strip.last().unwrap() != u16::MAX {
                dst_strip.push(u16::MAX);
            }
            for &idx in &mesh.strip_indices {
                if idx == u16::MAX {
                    dst_strip.push(u16::MAX);
                } else {
                    dst_strip.push(base_v + idx);
                }
            }
        }
        if !vertices.is_empty() && !strips.is_empty() {
            let g = GroupedStageMesh {
                group_id,
                mesh: StageMeshGroup {
                    vertices,
                    strips,
                    transparent,
                },
            };
            if transparent {
                transparent_meshes.push(g);
            } else {
                grouped_meshes.push(g);
            }
        }
    }

    // Opaque meshes first, transparent passes after.
    grouped_meshes.extend(transparent_meshes);

    let gu_mrl = encode_lit_stage(&tex_pool.paths, &surfaces, &normals)
        .with_context(|| format!("encode GU stage MRL {out_model_path}"))?;
    let gu_mod =
        static_stage_grouped_with_normals(&grouped_meshes, &mod_file.material_names, &normals)
            .with_context(|| format!("encode GU stage MOD {out_model_path}"))?;

    // Dependency order inside GU ARC: TEX -> MRL -> MOD.
    let mut out = tex_pool.assets;
    out.push(Asset {
        name: out_model_path.clone(),
        kind: MATERIAL,
        data: gu_mrl,
    });
    out.push(Asset {
        name: out_model_path.clone(),
        kind: MODEL,
        data: gu_mod,
    });
    Ok(out)
}
