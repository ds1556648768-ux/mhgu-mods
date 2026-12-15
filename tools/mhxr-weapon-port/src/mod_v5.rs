//! Merge Accel Axe material passes and bind the moving exhaust rods.
//! Author / Credit: knivesphere (Bilibili / B站ID: knivesphere)
use anyhow::{Result, ensure};
use glam::Mat4;
use mhgu_resource::model::{self, Bone, MeshGroup, Vertex};
use mhxr_resource::mod_v5::{Mesh, Model};
use std::collections::BTreeMap;

// wg15 already references 6 for the rotor. Keep the original shot markers 4 and 5.
pub const ROD_JOINT: u8 = 7;

pub struct ConvertedModel {
    pub mod_bytes: Vec<u8>,
    pub material_names: Vec<String>,
    pub bone_count: usize,
    pub vertex_count: usize,
}

/// Convert MHXR MOD v5 bytes into Switch MHGU MOD v212 (0xD4).
pub fn convert(data: &[u8]) -> Result<ConvertedModel> {
    let source = Model::parse(data)?;
    ensure!(
        (6..=7).contains(&source.bones().len()),
        "expected w15 joints 0 through 5 and optional rotor"
    );
    let rods = source.bones().len() as u8;

    // Merge all non-additive meshes into a single draw group (group 0, mat 0),
    // matching Tonfa (`wi010`) and Magnet Spike (`wk400`) so GU PartsDisp never hides subparts.
    let material_names = vec!["acaxe_mat_00".to_string()];
    let mut merged_verts: Vec<Vertex> = Vec::new();
    let mut merged_idx: Vec<u16> = Vec::new();

    for skip_add in [true, false] {
        merged_verts.clear();
        merged_idx.clear();

        for index in 0..source.mesh_count() {
            let material = source.material(index)?.to_ascii_lowercase();
            if skip_add && material.contains("_add") {
                continue;
            }
            let Some(mut mesh) = source.mesh(index)? else {
                continue;
            };
            if material.contains("_emi") {
                bind_rods(&mut mesh, rods);
            }
            let base = merged_verts.len();
            ensure!(
                base + mesh.vertices.len() < u16::MAX as usize,
                "merged MOD vertices exceed u16 index range"
            );
            if merged_idx.last().is_some_and(|&idx| idx != u16::MAX) {
                merged_idx.push(u16::MAX);
            }
            merged_verts.extend(mesh.vertices);
            merged_idx.extend(
                mesh.indices
                    .into_iter()
                    .map(|i| if i == u16::MAX { i } else { i + base as u16 }),
            );
        }
        if !merged_verts.is_empty() {
            break;
        }
    }
    let mut bones = source.into_bones();
    ensure!(!merged_verts.is_empty(), "MOD v5 produced no mesh geometry");
    let total_verts = merged_verts.len();
    let mut strips = BTreeMap::new();
    strips.insert(0u32, merged_idx);
    let groups = vec![MeshGroup {
        vertices: merged_verts,
        strips,
    }];
    let mut ids: Vec<_> = (0..rods).collect();
    ids.push(ROD_JOINT);
    bones.push(Bone {
        parent: Some(0),
        local: Mat4::IDENTITY,
        world: bones[0].world,
    });
    let mod_bytes = model::encode_with_ids(&bones, &groups, &material_names, &ids)?;
    Ok(ConvertedModel {
        mod_bytes,
        material_names,
        bone_count: bones.len(),
        vertex_count: total_verts,
    })
}

fn bind_rods(mesh: &mut Mesh, rods: u8) {
    let vcnt = mesh.vertices.len();
    let mut local_adj = vec![Vec::new(); vcnt];
    for strip in mesh.indices.split(|&i| i == u16::MAX) {
        for triangle in strip.windows(3) {
            let [a, b, c] = [triangle[0], triangle[1], triangle[2]].map(usize::from);
            if a != b && b != c && a != c {
                local_adj[a].extend([b, c]);
                local_adj[b].extend([a, c]);
                local_adj[c].extend([a, b]);
            }
        }
    }
    // Re-rig connected `_emi_` components forming the 3 central exhaust metal rods
    // (`|x| <= 4.0, y >= 2.0, z in 84..125`, no blade verts below `y < -28`) onto the dedicated rod joint
    // so `wg15` smoothly retracts them inside the closed axe body with zero polygon stretching!
    let mut visited = vec![false; vcnt];
    for start in 0..vcnt {
        if visited[start] || mesh.vertices[start].bones[0] != 0 {
            continue;
        }
        let mut stack = vec![start];
        let mut comp = Vec::new();
        visited[start] = true;
        while let Some(u) = stack.pop() {
            comp.push(u);
            for &v in &local_adj[u] {
                if !visited[v] && mesh.vertices[v].bones[0] == 0 {
                    visited[v] = true;
                    stack.push(v);
                }
            }
        }
        let hits_rods = comp.iter().any(|&u| {
            let p = mesh.vertices[u].position;
            p.x.abs() <= 4.0 && p.y >= 2.0 && (84.0..=125.0).contains(&p.z)
        });
        let hits_blade = comp.iter().any(|&u| mesh.vertices[u].position.y < -28.0);
        if hits_rods && !hits_blade {
            for u in comp {
                mesh.vertices[u].bones = [rods; 4];
                mesh.vertices[u].weights = [1.0, 0.0, 0.0, 0.0];
            }
        }
    }
}
