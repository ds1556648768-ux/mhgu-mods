//! Parse MHXR Mobile MOD v5 (64-bit offsets, quantized 24B/28B vertices) and encode Switch MOD 0xD4 + MRL v34.
//! Author / Credit: knivesphere (Bilibili / B站ID: knivesphere)
use anyhow::{Context, Result, bail, ensure};
use glam::{Mat4, Vec2, Vec3};
use mhgu_resource::model::{self, Bone, MeshGroup, Vertex};
use std::collections::BTreeMap;

// wg15 already references 6 for the rotor. Keep the original shot markers 4 and 5.
pub const ROD_JOINT: u8 = 7;

fn u16_le(b: &[u8], at: usize) -> Result<u16> {
    Ok(u16::from_le_bytes(
        b.get(at..at + 2).context("short MOD u16")?.try_into()?,
    ))
}
fn i16_le(b: &[u8], at: usize) -> Result<i16> {
    Ok(i16::from_le_bytes(
        b.get(at..at + 2).context("short MOD i16")?.try_into()?,
    ))
}
fn u32_le(b: &[u8], at: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(
        b.get(at..at + 4).context("short MOD u32")?.try_into()?,
    ))
}
fn u64_le(b: &[u8], at: usize) -> Result<usize> {
    Ok(u64::from_le_bytes(b.get(at..at + 8).context("short MOD u64")?.try_into()?) as usize)
}
fn f32_le(b: &[u8], at: usize) -> Result<f32> {
    Ok(f32::from_le_bytes(
        b.get(at..at + 4).context("short MOD f32")?.try_into()?,
    ))
}
fn mat4_le(b: &[u8], at: usize) -> Result<Mat4> {
    let mut cols = [0f32; 16];
    for (i, c) in cols.iter_mut().enumerate() {
        *c = f32_le(b, at + 4 * i)?;
    }
    Ok(Mat4::from_cols_array(&cols))
}

pub struct ConvertedModel {
    pub mod_bytes: Vec<u8>,
    pub material_names: Vec<String>,
    pub bone_count: usize,
    pub vertex_count: usize,
}

/// Convert MHXR MOD v5 bytes into Switch MHGU MOD v212 (0xD4).
pub fn convert(data: &[u8]) -> Result<ConvertedModel> {
    ensure!(
        data.len() >= 0xA0 && &data[..4] == b"MOD\0" && u16_le(data, 4)? == 5,
        "expected MHXR MOD v5"
    );
    let bone_cnt = u16_le(data, 6)? as usize;
    let mesh_cnt = u16_le(data, 8)? as usize;
    let mat_cnt = u16_le(data, 10)? as usize;
    let _vert_cnt = u32_le(data, 12)? as usize;

    let bone_off = u64_le(data, 0x28)?;
    let _group_off = u64_le(data, 0x30)?;
    let mat_off = u64_le(data, 0x38)?;
    let mesh_off = u64_le(data, 0x40)?;
    let vbuf_off = u64_le(data, 0x48)?;
    let ibuf_off = u64_le(data, 0x50)?;

    let bmin = Vec3::new(
        f32_le(data, 0x70)?,
        f32_le(data, 0x74)?,
        f32_le(data, 0x78)?,
    );
    let bmax = Vec3::new(
        f32_le(data, 0x80)?,
        f32_le(data, 0x84)?,
        f32_le(data, 0x88)?,
    );

    // Parse bones: bone_cnt*24 (info) + bone_cnt*64 (local) + bone_cnt*64 (invBind scaled by box_scale)
    let local_base = bone_off + bone_cnt * 24;
    let invbind_base = local_base + bone_cnt * 64;
    let box_scale = if bone_cnt > 0 {
        let m0 = mat4_le(data, invbind_base)?;
        let s = m0.x_axis.length();
        if s > 1e-3 && s.is_finite() {
            s
        } else {
            (bmax - bmin).max_element().max(1.0)
        }
    } else {
        (bmax - bmin).max_element().max(1.0)
    };

    let mut bones: Vec<Bone> = Vec::with_capacity(bone_cnt);
    for b in 0..bone_cnt {
        let parent_raw = data[bone_off + b * 24 + 1];
        let parent = if parent_raw == 255 {
            None
        } else {
            ensure!((parent_raw as usize) < b, "non-topological bone parent");
            Some(parent_raw)
        };
        let local = mat4_le(data, local_base + b * 64)?;
        let world = match parent {
            None => local,
            Some(p) => bones[p as usize].world * local,
        };
        bones.push(Bone {
            parent,
            local,
            world,
        });
    }
    ensure!(
        (6..=7).contains(&bones.len()),
        "expected w15 joints 0 through 5 and optional rotor"
    );
    let rods = bones.len() as u8;

    // Read original MHXR material names (128-byte null-terminated ASCII each) so we can
    // skip additive flame/glow overlay shells (`_add`, `_add_`, `_adda_`) that would otherwise
    // render as solid opaque plates under GU's opaque `MaterialStd` shader.
    let mut orig_mat_names = Vec::with_capacity(mat_cnt);
    for i in 0..mat_cnt {
        let start = mat_off + i * 128;
        let slice = data
            .get(start..start + 128)
            .context("short MOD material table")?;
        let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
        orig_mat_names.push(String::from_utf8_lossy(&slice[..end]).into_owned());
    }
    let is_add_mat: Vec<bool> = orig_mat_names
        .iter()
        .map(|s| s.to_ascii_lowercase().contains("_add"))
        .collect();

    // Merge all non-additive meshes into a single draw group (group 0, mat 0),
    // matching Tonfa (`wi010`) and Magnet Spike (`wk400`) so GU PartsDisp never hides subparts.
    let material_names = vec!["acaxe_mat_00".to_string()];
    let mut merged_verts: Vec<Vertex> = Vec::new();
    let mut merged_idx: Vec<u16> = Vec::new();

    for skip_add in [true, false] {
        merged_verts.clear();
        merged_idx.clear();
        for m in 0..mesh_cnt {
            let mo = mesh_off + m * 56;
            let vcnt = u16_le(data, mo + 2)? as usize;
            let mat_word = u16_le(data, mo + 4)?;
            let orig_mat_id = (mat_word >> 12) as usize;
            if skip_add && is_add_mat.get(orig_mat_id).copied().unwrap_or(false) {
                continue;
            }
            let stride = data[mo + 10] as usize;
            let vert_base = u32_le(data, mo + 12)? as usize;
            let vert_byte_off = u32_le(data, mo + 16)? as usize;
            let vfmt = u32_le(data, mo + 20)?;
            let idx_start = u32_le(data, mo + 24)? as usize;
            let idx_cnt = u32_le(data, mo + 28)? as usize;
            let _min_v = u16_le(data, mo + 40)? as usize;

            if vcnt == 0 || idx_cnt < 3 {
                continue;
            }
            let base_out = merged_verts.len();
            ensure!(
                base_out + vcnt < u16::MAX as usize,
                "merged MOD vertices exceed u16 index range"
            );

            // In MHXR MOD v5, vert_byte_off is either 0 (addressing by vert_base * stride) or explicit byte offset (for stride 28 meshes)!
            let mesh_vbuf_start = if vert_byte_off != 0 {
                vbuf_off + vert_byte_off
            } else {
                vbuf_off + vert_base * stride
            };

            for i in 0..vcnt {
                let vo = mesh_vbuf_start + i * stride;
                let px = bmin.x + (f32::from(u16_le(data, vo)?) / 32767.0) * box_scale;
                let py = bmin.y + (f32::from(u16_le(data, vo + 2)?) / 32767.0) * box_scale;
                let pz = bmin.z + (f32::from(u16_le(data, vo + 4)?) / 32767.0) * box_scale;
                let pos = Vec3::new(px, py, pz);

                let nx = (data[vo + 8] as i8) as f32 / 127.0;
                let ny = (data[vo + 9] as i8) as f32 / 127.0;
                let nz = (data[vo + 10] as i8) as f32 / 127.0;
                let normal = Vec3::new(nx, ny, nz).normalize_or_zero();

                let (uv, v_bones, v_weights) = match (stride, vfmt) {
                    (24, _) => {
                        let b0 = data[vo + 12].min((bones.len() - 1) as u8);
                        let u = f32::from(i16_le(data, vo + 16)?) / 1024.0;
                        let v = f32::from(i16_le(data, vo + 18)?) / 1024.0;
                        (Vec2::new(u, v), [b0; 4], [1.0, 0.0, 0.0, 0.0])
                    }
                    (28, _) => {
                        let mut bs = [0u8; 4];
                        let mut ws = [0f32; 4];
                        let mut sum = 0f32;
                        for k in 0..4 {
                            bs[k] = data[vo + 16 + k].min((bones.len() - 1) as u8);
                            ws[k] = f32::from(data[vo + 20 + k]) / 255.0;
                            sum += ws[k];
                        }
                        if sum <= 1e-4 {
                            ws = [1.0, 0.0, 0.0, 0.0];
                        } else {
                            for w in &mut ws {
                                *w /= sum;
                            }
                        }
                        let u = f32::from(i16_le(data, vo + 24)?) / 1024.0;
                        let v = f32::from(i16_le(data, vo + 26)?) / 1024.0;
                        (Vec2::new(u, v), bs, ws)
                    }
                    _ => bail!("unsupported MOD v5 vertex stride={stride} vfmt=0x{vfmt:08x}"),
                };

                merged_verts.push(Vertex {
                    position: pos,
                    normal: if normal == Vec3::ZERO {
                        Vec3::Y
                    } else {
                        normal
                    },
                    uv,
                    tangent: Vec3::ZERO,
                    bitangent: Vec3::ZERO,
                    bones: v_bones,
                    weights: v_weights,
                });
            }

            if !merged_idx.is_empty() && *merged_idx.last().unwrap() != 0xFFFF {
                merged_idx.push(0xFFFF);
            }
            let idx_base_vert = if vert_byte_off != 0 { 0 } else { vert_base };
            let mut local_adj: Vec<Vec<usize>> = if orig_mat_names
                .get(orig_mat_id)
                .is_some_and(|n| n.to_ascii_lowercase().contains("_emi"))
            {
                vec![Vec::new(); vcnt]
            } else {
                Vec::new()
            };
            let mut strip_hist: Vec<usize> = Vec::new();
            for k in 0..idx_cnt {
                let io = ibuf_off + (idx_start + k) * 2;
                if io + 2 > data.len() {
                    break;
                }
                let val = u16_le(data, io)?;
                if val == 0xFFFF {
                    merged_idx.push(0xFFFF);
                    strip_hist.clear();
                } else {
                    let local = (val as usize).checked_sub(idx_base_vert).with_context(|| {
                        format!("index {val} < base {idx_base_vert} in mesh {m}")
                    })?;
                    ensure!(local < vcnt, "index {local} >= vcnt {vcnt} in mesh {m}");
                    merged_idx.push((base_out + local) as u16);
                    if !local_adj.is_empty() {
                        strip_hist.push(local);
                        if strip_hist.len() >= 3 {
                            let a = strip_hist[strip_hist.len() - 3];
                            let b = strip_hist[strip_hist.len() - 2];
                            let c = strip_hist[strip_hist.len() - 1];
                            if a != b && b != c && a != c {
                                local_adj[a].push(b);
                                local_adj[a].push(c);
                                local_adj[b].push(a);
                                local_adj[b].push(c);
                                local_adj[c].push(a);
                                local_adj[c].push(b);
                            }
                        }
                    }
                }
            }
            // Re-rig connected `_emi_` components forming the 3 central exhaust metal rods
            // (`|x| <= 4.0, y >= 2.0, z in 84..125`, no blade verts below `y < -28`) onto the dedicated rod joint
            // so `wg15` smoothly retracts them inside the closed axe body with zero polygon stretching!
            if !local_adj.is_empty() {
                let mut visited = vec![false; vcnt];
                for start in 0..vcnt {
                    if visited[start] || merged_verts[base_out + start].bones[0] != 0 {
                        continue;
                    }
                    let mut stack = vec![start];
                    let mut comp = Vec::new();
                    visited[start] = true;
                    while let Some(u) = stack.pop() {
                        comp.push(u);
                        for &v in &local_adj[u] {
                            if !visited[v] && merged_verts[base_out + v].bones[0] == 0 {
                                visited[v] = true;
                                stack.push(v);
                            }
                        }
                    }
                    let hits_rods = comp.iter().any(|&u| {
                        let p = merged_verts[base_out + u].position;
                        p.x.abs() <= 4.0 && p.y >= 2.0 && (84.0..=125.0).contains(&p.z)
                    });
                    let hits_blade = comp
                        .iter()
                        .any(|&u| merged_verts[base_out + u].position.y < -28.0);
                    if hits_rods && !hits_blade {
                        for u in comp {
                            merged_verts[base_out + u].bones = [rods; 4];
                            merged_verts[base_out + u].weights = [1.0, 0.0, 0.0, 0.0];
                        }
                    }
                }
            }
        }
        if !merged_verts.is_empty() {
            break;
        }
    }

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
