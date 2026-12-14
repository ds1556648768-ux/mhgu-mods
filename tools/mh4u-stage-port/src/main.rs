//! Convert MH4U Speartip Crag (`m08`: camp `m08a00` + boss arena `m08a01` +
//! 3 destructibles `k00/k01/k02` + minimap + genuine ambient BGM) into an
//! independent MHGU 1.4 custom stage (`m60` by default under the MH4U `60..=69` convention).

use anyhow::{Context, Result, ensure};
use clap::Parser;
use mh4u_resource::{
    arc as arc4,
    model::{ModFile, ModMesh},
    mrl::{BS_ADD_ALPHA, BS_BLEND_ALPHA, MrlFile},
    opus,
    sbc::SbcFile,
    sdl as sdl4, tex as tex4,
};
use mhgu_resource::{
    arc::{self, Asset, MATERIAL, MODEL, TEXTURE},
    model::{GroupedStageMesh, StageMeshGroup, StageVertex, static_stage_grouped_with_normals},
    mrl::{StageBlendMode, StageMaterial, StageUvAnim, encode_stage_with_normals},
    stage::{
        AREA_INFO, AreaInfo, AreaRecord, GUI_RESOURCE, ITEM_POP_LIST, ITEM_POP_SET, POINT_POS,
        SCENE_DRAW_LIST, SET_ITEM_DATA, STAGE_INFO_SET, SetItemData, WAY_POINT,
        empty_item_pop_list, empty_item_pop_set, empty_point_pos, empty_way_point,
        retarget_fixed_ascii,
    },
    tex,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

const LANGUAGES: [&str; 7] = ["eng", "fre", "ger", "ita", "spa", "chS", "chT"];

/// Empty 20-byte `PEL\0` particle emitter list header matching retail `effect\pel\st\m16_100`.
const EMPTY_PEL: [u8; 20] = [
    b'P', b'E', b'L', 0, 0x0f, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
];

/// MH4U `m08` area table from `mh4u/main.elf` (`0xDEDCE4`, loaded by `sub_656FB4`):
/// Area 0 (camp): offset `(6800, 5300)`, scale `10000`.
/// Area 1 (arena): offset `(0, -2800)`, scale `10000`.
const M08_AREA_TABLE: [(i32, i32, i16); 2] = [(6800, 5300, 10000), (0, -2800, 10000)];

#[derive(Parser)]
#[command(about = "Convert MH4U Speartip Crag (m08) into an independent MHGU 1.4 custom stage")]
struct Args {
    /// MH4U extracted RomFS directory containing loc/data/m08*.arc, eng/data/m08*_map.arc, sound/
    #[arg(long)]
    dat: PathBuf,
    /// MHGU 1.4 RomFS directory containing nativeNX/
    #[arg(long)]
    romfs: PathBuf,
    /// Output nativeNX directory for generated custom stage ARCs
    #[arg(long)]
    output: PathBuf,
    /// Target custom MHGU map ID (MH4U convention uses 60..=69; Speartip Crag defaults to 60)
    #[arg(long, default_value_t = 60)]
    map_id: u8,
}

fn read_gu_arc(path: &Path) -> Result<Vec<Asset>> {
    let raw = fs::read(path).with_context(|| format!("read {}", path.display()))?;
    arc::entries(&raw)?
        .into_iter()
        .map(|e| {
            Ok(Asset {
                name: e.name.to_owned(),
                kind: e.kind,
                data: e.unpack()?,
            })
        })
        .collect()
}

fn write_gu_arc(path: &Path, assets: &[Asset]) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, arc::encode(assets)?)?;
    Ok(())
}

fn rename_m16_path(s: &str, map_id: u8) -> String {
    let m_tag = format!("m{map_id:02}");
    let map_tag = format!("map{map_id:02}");
    let map_u_tag = format!("map_{map_id:02}");
    let ase_tag = format!("ase{map_id:02}");
    s.replace("map_16", &map_u_tag)
        .replace("map16", &map_tag)
        .replace("m16", &m_tag)
        .replace("ase16", &ase_tag)
}

fn rewrite_m08_stage_path(s: &str, map_id: u8) -> String {
    let m_tag = format!("m{map_id:02}");
    s.replace("m08", &m_tag)
}

fn rewrite_k_slot_path(s: &str, map_id: u8, src_k: &str, dst_k: &str) -> String {
    rewrite_m08_stage_path(s, map_id).replace(src_k, dst_k)
}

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
        map_id: u8,
        k_rewrite: Option<(&str, &str)>,
    ) -> Result<usize> {
        let dst_path = match k_rewrite {
            Some((sk, dk)) => rewrite_k_slot_path(src_path, map_id, sk, dk),
            None => rewrite_m08_stage_path(src_path, map_id),
        };
        if let Some(&idx) = self.index_by_path.get(&dst_path) {
            return Ok(idx);
        }
        let asset = arc4::find_asset(src_arc, src_path, arc4::TEXTURE)
            .with_context(|| format!("missing stage texture {src_path}"))?;
        let decoded = tex4::decode(&asset.data)
            .with_context(|| format!("decode MH4U TEX {src_path}"))?;
        ensure!(decoded.faces == 1, "expected a 2D stage texture at {src_path}");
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
fn convert_stage_model(
    src_arc: &[arc4::Asset],
    src_base: &str,
    force_unlit: bool,
    map_id: u8,
    mrl_templates: &[&[u8]],
    k_rewrite: Option<(&str, &str)>,
) -> Result<Vec<Asset>> {
    let out_model_path = match k_rewrite {
        Some((src, dst)) => rewrite_k_slot_path(src_base, map_id, src, dst),
        None => rewrite_m08_stage_path(src_base, map_id),
    };
    let mut tex_pool = StageTexPool::default();
    let mut stage_materials: Vec<StageMaterial> = Vec::new();
    let mut material_names: Vec<String> = Vec::new();
    let mut grouped_meshes: Vec<GroupedStageMesh> = Vec::new();
    let mut transparent_meshes: Vec<GroupedStageMesh> = Vec::new();

    let mod_asset = arc4::find_asset(src_arc, src_base, arc4::MODEL)?;
    let mrl_asset = arc4::find_asset(src_arc, src_base, arc4::MATERIAL)?;
    let mod_file = ModFile::parse(&mod_asset.data)
        .with_context(|| format!("parse MOD {src_base}"))?;
    let mrl_file = MrlFile::parse(&mrl_asset.data)
        .with_context(|| format!("parse MRL {src_base}"))?;

    let mut normals = BTreeMap::new();
    let mut mat_is_transparent = vec![false; mod_file.material_names.len()];

    for (mi, orig_name) in mod_file.material_names.iter().enumerate() {
        let m = mrl_file.find_by_name(orig_name)
            .with_context(|| format!("missing MRL material {src_base}/{orig_name}"))?;
        let ti = m.albedo_tex
            .with_context(|| format!("missing albedo binding {src_base}/{orig_name}"))?;
        let albedo_idx = tex_pool.register(src_arc, &mrl_file.textures[ti].path, map_id, k_rewrite)?;
        if let Some(index) = m.normal_tex {
            let path = &mrl_file.textures[index].path;
            let texture = tex_pool.register(src_arc, path, map_id, k_rewrite)?;
            normals.insert(mi as u32, texture);
        }
        let tex_path_lower = tex_pool.paths[albedo_idx].to_ascii_lowercase();
        let is_sky_or_cloud = force_unlit
            || tex_path_lower.contains("sky")
            || tex_path_lower.contains("kumo")
            || tex_path_lower.contains("fog")
            || tex_path_lower.contains("kiri")
            || tex_path_lower.contains("hosi")
            || tex_path_lower.contains("para");
        // A texture can be shared between solid and cutout draws. The
        // alpha-test bit belongs to the material, not the texture.
        let blend = match m.blend_state {
            BS_ADD_ALPHA => StageBlendMode::Additive,
            BS_BLEND_ALPHA => StageBlendMode::AlphaBlend,
            _ if m.flags & 0x0100_0000 != 0 => StageBlendMode::Cutout,
            _ => StageBlendMode::Opaque,
        };
        // The opaque storm dome receives light group 4 and distance fog.
        // Additive wisps above it have no lighting or depth writes.
        let lit_cloud = m.normal_tex.is_some() && tex_path_lower.contains("kumo");
        let unlit = (is_sky_or_cloud && !lit_cloud) || blend == StageBlendMode::Additive;
        let two_sided = is_sky_or_cloud || blend != StageBlendMode::Opaque;
        let uv_anim = m.uv_scroll
            .and_then(|scroll| {
                let du = (scroll.end_uv[0] - scroll.start_uv[0]).round() as i32;
                let dv = (scroll.start_uv[1] - scroll.end_uv[1]).round() as i32;
                (scroll.duration > 0 && (du != 0 || dv != 0)).then_some(StageUvAnim::Scroll {
                    duration: scroll.duration,
                    delta_u: du,
                    delta_v: dv,
                })
            })
            .unwrap_or(StageUvAnim::None);

        mat_is_transparent[mi] =
            matches!(blend, StageBlendMode::AlphaBlend | StageBlendMode::Additive);
        material_names.push(orig_name.clone());
        stage_materials.push(StageMaterial {
            name: orig_name.clone(),
            albedo: albedo_idx,
            blend,
            unlit,
            two_sided,
            wrap_uv: true,
            uv_anim,
        });
    }

    // A vertex stream cannot mix plain and normal-mapped draws.
    let mut by_key: BTreeMap<(u16, bool, bool), Vec<&ModMesh>> = BTreeMap::new();
    for mesh in &mod_file.meshes {
        let mi = usize::from(mesh.material_index);
        let trans = mat_is_transparent.get(mi).copied().unwrap_or(false);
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

    let gu_mrl = encode_stage_with_normals(mrl_templates, &tex_pool.paths, &stage_materials, None, &normals)
        .with_context(|| format!("encode GU stage MRL {out_model_path}"))?;
    let gu_mod = static_stage_grouped_with_normals(&grouped_meshes, &material_names, &normals)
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

/// Encode GU `rKowareObjData` (`0x02dd067f`) rows matching `sub_511100` / `mhfz-stage-port`.
fn encode_koware_obj_data(entries: &[(u8, u8, u8, u8, u16)]) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 + entries.len() * 6);
    out.extend_from_slice(&1.1f32.to_le_bytes());
    out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    for &(area, id, sync_idx, flag, hp) in entries {
        out.push(area);
        out.push(id);
        out.push(sync_idx);
        out.push(flag);
        out.extend_from_slice(&hp.to_le_bytes());
    }
    out
}

/// Hide Sanctuary's baked yellow area-highlight oval in a GU `.gui` template.
fn hide_sanctuary_gui_highlight(gui: &mut [u8], expected_size: [f32; 2]) -> Result<()> {
    ensure!(
        gui.len() >= 0x130 && &gui[..4] == b"GUI\0",
        "expected MT Framework GUI header"
    );
    let sbase = u32::from_le_bytes(gui[0x104..0x108].try_into()?) as usize;
    let p_vec = u32::from_le_bytes(gui[0x114..0x118].try_into()?) as usize;
    ensure!(p_vec < sbase && sbase <= gui.len(), "invalid GUI vec/string pool bounds");
    let mut pattern = [0u8; 32];
    for (i, f) in [
        expected_size[0],
        expected_size[1],
        0.0,
        0.0,
        255.0,
        255.0,
        100.0,
        150.0,
    ]
    .into_iter()
    .enumerate()
    {
        pattern[i * 4..i * 4 + 4].copy_from_slice(&f.to_le_bytes());
    }
    let mut off = p_vec;
    while off + 32 <= sbase {
        if gui[off..off + 32] == pattern {
            gui[off..off + 16].fill(0);
            gui[off + 28..off + 32].copy_from_slice(&0.0f32.to_le_bytes());
        }
        off += 16;
    }
    Ok(())
}

/// Native HUD minimap projection parameters from `mhgu/main.elf` `dword_18977A8[2 * 16]`,
/// `off_1774CF0[16]`, and `off_1774DEC[16]` (shared by custom stages via `m16` template):
/// - Overview (`map60dn`): `half_span = 15000`, `center = (128, 128)`, `px/unit = 128/15000`.
///   MH4U `m08d_ID` top-left `64x64` quadrant uses `half_span = 10000`, `center = (32, 32)`,
///   `px/unit = 32/10000`, so scaling that quadrant by `(128/15000)/(32/10000) = 8/3` aligns
///   directly with `M08_AREA_TABLE` offsets `(6800, 5300)` and `(0, -2800)`.
/// - Area 0 detail (`m60a00dn`, `DEC[16][0]`): `center = (148, 144)`, `px/unit = 128 * 2.8 / 10000`.
/// - Area 1 detail (`m60a01dn`, `DEC[16][1]`): `center = (132, 136)`, `px/unit = 128 * 1.9 / 10000`.
const OVERVIEW_QUADRANT_SCALE: f32 = (128.0 / 15000.0) / (32.0 / 10000.0);
const A00_DETAIL_CENTER_PX: (f32, f32) = (128.0 + 20.0, 128.0 + 16.0);
const A00_DETAIL_PX_PER_UNIT: f32 = (128.0 * 2.8) / 10000.0;
const A01_DETAIL_CENTER_PX: (f32, f32) = (128.0 + 4.0, 128.0 + 8.0);
const A01_DETAIL_PX_PER_UNIT: f32 = (128.0 * 1.9) / 10000.0;

/// Compute non-transparent pixel bounding box inside `crop = (x0, x1, y0, y1)`.
fn cropped_alpha_bounds(
    src_w: u32,
    src_rgba: &[u8],
    crop: (u32, u32, u32, u32),
) -> (f32, f32, f32, f32) {
    let (mut x0, mut y0, mut x1, mut y1) = (crop.1, crop.3, crop.0, crop.2);
    for y in crop.2..crop.3 {
        for x in crop.0..crop.1 {
            if src_rgba[((y * src_w + x) * 4 + 3) as usize] > 16 {
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x);
                y1 = y1.max(y);
            }
        }
    }
    (x0 as f32, x1 as f32, y0 as f32, y1 as f32)
}

/// Compute playable world `(min_x, max_x, min_z, max_z)` from an MH4U floor SBC,
/// excluding abyss death-planes (`y < -1500`) and outer map skirts (`|x|,|z| > 9500`).
fn sbc_playable_xz(sbc: &SbcFile) -> (f32, f32, f32, f32) {
    let (mut min_x, mut max_x) = (f32::INFINITY, f32::NEG_INFINITY);
    let (mut min_z, mut max_z) = (f32::INFINITY, f32::NEG_INFINITY);
    for obj in &sbc.objects {
        if !matches!(obj.group_id, 0 | 1 | 3 | 5) {
            continue;
        }
        for f in &obj.faces {
            if f.v.iter().any(|&vi| {
                let p = obj.vertices[usize::from(vi)];
                p[1] < -1500.0 || p[0].abs() > 9500.0 || p[2].abs() > 9500.0
            }) {
                continue;
            }
            for &vi in &f.v {
                let p = obj.vertices[usize::from(vi)];
                min_x = min_x.min(p[0]);
                max_x = max_x.max(p[0]);
                min_z = min_z.min(p[2]);
                max_z = max_z.max(p[2]);
            }
        }
    }
    (min_x, max_x, min_z, max_z)
}

/// Resample a cropped sub-rectangle of an MH4U minimap sprite sheet onto a `256x256` RGBA8 GU
/// minimap canvas with premultiplied-alpha 3x3 supersampling.
fn resample_minimap_cropped(
    src_w: u32,
    src_rgba: &[u8],
    crop: (u32, u32, u32, u32),
    src_origin: (f32, f32),
    src_step_per_dst_px: (f32, f32),
    dst_origin: (f32, f32),
) -> Vec<u8> {
    let mut dst = vec![0u8; 256 * 256 * 4];
    let (cx0, cx1, cy0, cy1) = crop;
    let sample = |x: f32, y: f32| -> [f32; 4] {
        if x < cx0 as f32 || y < cy0 as f32 || x >= cx1 as f32 || y >= cy1 as f32 {
            return [0.0; 4];
        }
        let x0 = (x.floor() as u32).clamp(cx0, cx1 - 1);
        let y0 = (y.floor() as u32).clamp(cy0, cy1 - 1);
        let x1 = (x0 + 1).min(cx1 - 1);
        let y1 = (y0 + 1).min(cy1 - 1);
        let fx = (x - x0 as f32).clamp(0.0, 1.0);
        let fy = (y - y0 as f32).clamp(0.0, 1.0);
        let get = |px: u32, py: u32| -> [f32; 4] {
            let i = ((py * src_w + px) * 4) as usize;
            let a = f32::from(src_rgba[i + 3]) / 255.0;
            [
                f32::from(src_rgba[i]) * a,
                f32::from(src_rgba[i + 1]) * a,
                f32::from(src_rgba[i + 2]) * a,
                f32::from(src_rgba[i + 3]),
            ]
        };
        let c00 = get(x0, y0);
        let c10 = get(x1, y0);
        let c01 = get(x0, y1);
        let c11 = get(x1, y1);
        let mut out = [0.0; 4];
        for k in 0..4 {
            let top = c00[k] + (c10[k] - c00[k]) * fx;
            let bot = c01[k] + (c11[k] - c01[k]) * fx;
            out[k] = top + (bot - top) * fy;
        }
        out
    };
    let sub = [-0.25f32, 0.0, 0.25];
    for py in 0..256u32 {
        for px in 0..256u32 {
            let mut acc = [0.0f32; 4];
            for &oy in &sub {
                for &ox in &sub {
                    let dx = (px as f32 + 0.5 + ox) - dst_origin.0;
                    let dy = (py as f32 + 0.5 + oy) - dst_origin.1;
                    let sx = src_origin.0 + dx * src_step_per_dst_px.0 - 0.5;
                    let sy = src_origin.1 + dy * src_step_per_dst_px.1 - 0.5;
                    let c = sample(sx, sy);
                    for k in 0..4 {
                        acc[k] += c[k];
                    }
                }
            }
            let a = (acc[3] / 9.0).clamp(0.0, 255.0);
            if a > 0.5 {
                let inv = 255.0 / (a * 9.0);
                let idx = ((py * 256 + px) * 4) as usize;
                dst[idx] = (acc[0] * inv).round().clamp(0.0, 255.0) as u8;
                dst[idx + 1] = (acc[1] * inv).round().clamp(0.0, 255.0) as u8;
                dst[idx + 2] = (acc[2] * inv).round().clamp(0.0, 255.0) as u8;
                dst[idx + 3] = a.round() as u8;
            }
        }
    }
    dst
}

fn draw_minimap_marker(
    rgba: &mut [u8],
    center_px: (f32, f32),
    px_per_unit: f32,
    world_xz: (f32, f32),
    half_size: isize,
    fill: [u8; 4],
) {
    let cx = (center_px.0 + world_xz.0 * px_per_unit).round() as isize;
    let cy = (center_px.1 + world_xz.1 * px_per_unit).round() as isize;
    let outline = [36u8, 28, 22, 255];
    for dy in -(half_size + 1)..=(half_size + 1) {
        for dx in -(half_size + 1)..=(half_size + 1) {
            let px = cx + dx;
            let py = cy + dy;
            if !(0..256).contains(&px) || !(0..256).contains(&py) {
                continue;
            }
            let color = if dx.abs() <= half_size && dy.abs() <= half_size {
                fill
            } else {
                outline
            };
            let idx = ((py * 256 + px) * 4) as usize;
            rgba[idx..idx + 4].copy_from_slice(&color);
        }
    }
}

fn main() -> Result<()> {
    let args = Args::parse();
    let map_id = args.map_id;
    ensure!(
        (28..=99).contains(&map_id),
        "custom map_id must be in 28..=99 (got {map_id})"
    );
    let native = args.romfs.join("nativeNX");
    ensure!(native.is_dir(), "missing nativeNX under {}", args.romfs.display());

    // Load GU stage MRL templates (`MaterialStd` + `MaterialConstant`) from retail m16d & m02d.
    let m16_a00_arc = read_gu_arc(&native.join("arc/stage/m16d/a00.arc"))?;
    let m02_a00_arc = read_gu_arc(&native.join("arc/stage/m02d/a00.arc"))?;
    let m16_mrl = m16_a00_arc
        .iter()
        .find(|a| a.kind == MATERIAL && a.name.ends_with("m16a00d"))
        .context("missing m16a00d MRL")?
        .data
        .clone();
    let m02_mrl = m02_a00_arc
        .iter()
        .find(|a| a.kind == MATERIAL && a.name.ends_with("m02a00d"))
        .context("missing m02a00d MRL")?
        .data
        .clone();
    let mrl_templates: [&[u8]; 2] = [&m16_mrl, &m02_mrl];

    // Read MH4U Speartip Crag (`m08`) source ARCs.
    let m08_com = arc4::read_arc(&args.dat.join("loc/data/m08.arc"))?;
    let m08_a00 = arc4::read_arc(&args.dat.join("loc/data/m08a00.arc"))?;
    let m08_a01 = arc4::read_arc(&args.dat.join("loc/data/m08a01.arc"))?;

    let m_tag = format!("m{map_id:02}");
    let map_tag = format!("map{map_id:02}");
    let map_u_tag = format!("map_{map_id:02}");

    // 1. Build `arc/stage/m{id}d/a00.arc` (Camp) and `a01.arc` (Speartip Crag Arena + sky + clouds).
    for (area_idx, src) in [(0u8, &m08_a00), (1u8, &m08_a01)] {
        let base = format!(r"stage\m08d\m08a{area_idx:02}d");
        let tag = format!("m08a{area_idx:02}d");
        let mut out_assets = Vec::new();
        let mut seen = BTreeSet::new();
        // Camp has falling rocks, lightning and a billboard. The arena's a00
        // scheduler drives both the cloud model and the blinking a01 lightning.
        let props: &[&str] = if area_idx == 0 {
            &["", "-a00", "-a01", "-a02", "-a03", "-a04", "-a05", "-a06"]
        } else {
            &["", "-a00", "-a01", "-sky"]
        };
        for &suffix in props {
            let unlit = match area_idx {
                0 => matches!(suffix, "-a03" | "-a04" | "-a05" | "-a06"),
                _ => !suffix.is_empty(),
            };
            let model = format!(r"{base}\{tag}{suffix}");
            // m16 supplies MaterialConstantFog for the lower sky. Including
            // m02 here would select its fog-free additive material instead.
            let templates = if suffix == "-sky" { &mrl_templates[..1] } else { &mrl_templates[..] };
            for a in convert_stage_model(src, &model, unlit, map_id, templates, None)? {
                if seen.insert((a.name.clone(), a.kind)) {
                    out_assets.push(a);
                }
            }
        }
        let schedulers: &[&str] = if area_idx == 0 { &["-a00", "-a01", "-a02"] } else { &["-a00", "-sky"] };
        for (slot, suffix) in schedulers.iter().enumerate() {
            let path = format!(r"{base}\sdl\{tag}{suffix}");
            let scheduler = arc4::find_asset(src, &path, arc4::SCHEDULER)?;
            let data = sdl4::convert_v21_to_v22(&scheduler.data, |s| rewrite_m08_stage_path(s, map_id))?;
            out_assets.push(Asset {
                name: rewrite_m08_stage_path(&format!(r"{base}\sdl\{tag}-a{slot:02}"), map_id),
                kind: SCENE_DRAW_LIST,
                data,
            });
        }
        // GU m25 has the exponential fog fields and the same gradient filter
        // as the arena. Keep its Switch shadow bindings and independent lights.
        let light_map = if area_idx == 1 { "m25" } else { "m02" };
        let light_arc = native.join(format!("arc/stage/{light_map}d/a{area_idx:02}.arc"));
        let mut light = read_gu_arc(&light_arc)?.into_iter()
            .find(|a| a.kind == SCENE_DRAW_LIST && a.name.ends_with("-f"))
            .context("missing GU light scheduler")?;
        light.name = light.name.replace(light_map, &m_tag);
        light.data = retarget_fixed_ascii(light.data, &[(light_map, &m_tag)])?;
        if area_idx == 1 {
            let path = format!(r"{base}\sdl\{tag}-f");
            let source = arc4::find_asset(src, &path, arc4::SCHEDULER)?;
            let lighting = sdl4::convert_v21_to_v22(&source.data, |s| rewrite_m08_stage_path(s, map_id))?;
            sdl4::copy_static_properties(&mut light.data, &lighting, &[
                ("ColorFog", "ColorFog", &["mDistanceType", "mDensity", "mExponentDensity", "mStart", "mEnd", "mColor"]),
                ("MhFilter", "MhFilter", &["mSunPos", "mBreandState", "Top Front", "Top Back", "Top Near", "Top Far",
                    "Btm Front", "Btm Back", "Btm Near", "Btm Far"]),
                ("base01-InfiniteLight", "EM01-InfiniteLight", &["mDir", "mColor"]),
                ("base01-HemiSphereLight", "EM03-HemiSphereLight", &["mDir", "mColor", "mRevColor"]),
                ("StageDataSet", "StageDataSet", &["light2-inf1-Color", "light2-hemi-Color", "light2-hemi-RevColor"]),
                ("BloomFilter", "BloomFilter", &["mBloomColor"]),
            ])?;
        }
        out_assets.push(light);
        // Retarget GU area footstep & ambience sound banks so footsteps on stone/soil/water/rock/ivy play cleanly.
        let sound_arc = native.join(format!("arc/stage/m16d/a{area_idx:02}.arc"));
        for mut a in read_gu_arc(&sound_arc)? {
            if a.name.starts_with("sound\\") {
                a.name = rename_m16_path(&a.name, map_id);
                if matches!(a.kind, 0x15d7_82fb | 0x1bcc_4966 | 0x2543_b93e) {
                    a.data = retarget_fixed_ascii(a.data, &[("m16", &m_tag)])?;
                }
                out_assets.push(a);
            }
        }
        write_gu_arc(
            &args.output.join(format!("arc/stage/{m_tag}d/a{area_idx:02}.arc")),
            &out_assets,
        )?;
    }

    // 2. Transcode genuine MH4U Speartip Crag ambient streams (`m08_a00d.mca`, `m08_a01d.mca`)
    //    into Switch MHGU 48 kHz `.opus` containers with preserved loop points.
    let bgm_dst_dir = args.output.join(format!("sound/bgm/map/{m_tag}d/wav"));
    let meta_a00 = opus::convert_mca_file(
        &args.dat.join("sound/bgm/str_map/m08/wav/m08_a00d.mca"),
        &bgm_dst_dir.join(format!("{m_tag}a00d.opus")),
    )?;
    let meta_a01 = opus::convert_mca_file(
        &args.dat.join("sound/bgm/str_map/m08/wav/m08_a01d.mca"),
        &bgm_dst_dir.join(format!("{m_tag}a01d.opus")),
    )?;

    // 3. Build `arc/stage/m{id}d/m{id}d.arc`:
    //    - Base GU m16d item models, reverb/EQ, pec, patched `bgm_m{id}d` STQR v8
    //    - MH4U Speartip Crag 3 destructible rock/pillar objects:
    //      `m08a01d-k00` -> `m{id}a01d-k01` (`mId=1`),
    //      `m08a01d-k01` -> `m{id}a01d-k02` (`mId=2`),
    //      `m08a01d-k02` -> `m{id}a01d-k03` (`mId=3`, preserving groups [0, 50])
    {
        let base_assets = read_gu_arc(&native.join("arc/stage/m16d/m16d.arc"))?;
        let mut out_assets = Vec::with_capacity(base_assets.len() + 32);
        let mut seen_keys: BTreeSet<(String, u32)> = BTreeSet::new();
        for mut a in base_assets {
            if a.name.contains("-k01") || a.name.contains("-rock") {
                continue;
            }
            a.name = rename_m16_path(&a.name, map_id);
            if matches!(a.kind, MATERIAL | SCENE_DRAW_LIST | 0x167d_bbff) {
                a.data = retarget_fixed_ascii(a.data, &[("m16", &m_tag)])?;
            }
            if a.kind == 0x167d_bbff {
                opus::patch_stage_stqr_v8(&mut a.data, &[meta_a00, meta_a01])?;
            }
            seen_keys.insert((a.name.clone(), a.kind));
            out_assets.push(a);
        }

        for (src_k, dst_k) in [("-k00", "-k01"), ("-k01", "-k02"), ("-k02", "-k03")] {
            let src_mod_path = format!("stage\\m08d\\m08a01d\\m08a01d{src_k}\\m08a01d{src_k}");
            let k_assets = convert_stage_model(
                &m08_a01,
                &src_mod_path,
                false,
                map_id,
                &mrl_templates,
                Some((src_k, dst_k)),
            )?;
            for ka in k_assets {
                if seen_keys.insert((ka.name.clone(), ka.kind)) {
                    out_assets.push(ka);
                }
            }

            let src_sdl_path = format!("stage\\m08d\\m08a01d\\sdl\\m08a01d{src_k}");
            let dst_sdl_path = format!("stage\\{m_tag}d\\{m_tag}a01d\\sdl\\{m_tag}a01d{dst_k}");
            let sdl_asset = arc4::find_asset(&m08_a01, &src_sdl_path, arc4::SCHEDULER)?;
            let gu_sdl = sdl4::convert_v21_to_v22(&sdl_asset.data, |s| {
                rewrite_k_slot_path(s, map_id, src_k, dst_k)
            })
            .with_context(|| format!("convert SDL {src_sdl_path} -> {dst_sdl_path}"))?;
            out_assets.push(Asset {
                name: dst_sdl_path,
                kind: SCENE_DRAW_LIST,
                data: gu_sdl,
            });
        }

        write_gu_arc(
            &args.output.join(format!("arc/stage/{m_tag}d/{m_tag}d.arc")),
            &out_assets,
        )?;
    }

    // 4. Build `loc/arc/stage/map_com/m{id}.arc`:
    //    - All 10 rebuilt GU SBCs preserving MH4U object groups (0..=6), climbable vines/walls, acid pool
    //    - Original MH4U SIS v6 (`m08a00d-info`, `m08a01d-info`) byte-for-byte
    //    - Exact MH4U `rAreaInfo` offsets, `rSetItemData`, `IPS`/`IPL`, `RPP`/`WAY`, `kowareObjData`
    let (a00_wb, a01_wb, supply_box_xz) = {
        let parse_sbc = |name: &str| -> Result<SbcFile> {
            let a = arc4::find_asset(&m08_com, name, arc4::COLLISION)?;
            SbcFile::parse(&a.data)
        };
        let a00_g00_sbc = parse_sbc(r"stage\m08d\m08a00d\collision\m08a00d-a-g00")?;
        let a01_g00_sbc = parse_sbc(r"stage\m08d\m08a01d\collision\m08a01d-a-g00")?;
        let a00_wb = sbc_playable_xz(&a00_g00_sbc);
        let a01_wb = sbc_playable_xz(&a01_g00_sbc);

        let a00_g00 = a00_g00_sbc.to_gu_sbc()?;
        let a00_w00 = parse_sbc(r"stage\m08d\m08a00d\collision\m08a00d-a-w00")?.to_gu_sbc()?;
        let a00_cam = parse_sbc(r"stage\m08d\m08a00d\collision\m08a00d-a-cam")?.to_gu_sbc()?;
        let a01_g00 = a01_g00_sbc.to_gu_sbc()?;
        let a01_w00 = parse_sbc(r"stage\m08d\m08a01d\collision\m08a01d-a-w00")?.to_gu_sbc()?;
        let a01_g00_shl = parse_sbc(r"stage\m08d\m08a01d\collision\m08a01d-a-g00-shell")?.to_gu_sbc()?;
        let a01_w00_shl = parse_sbc(r"stage\m08d\m08a01d\collision\m08a01d-a-w00-shell")?.to_gu_sbc()?;
        let a01_cam = parse_sbc(r"stage\m08d\m08a01d\collision\m08a01d-a-cam")?.to_gu_sbc()?;

        let sis_a00_raw = arc4::find_asset(&m08_com, r"stage\m08d\m08a00d\m08a00d-info", arc4::STAGE_INFO_SET)?.data.clone();
        let sis_a01_raw = arc4::find_asset(&m08_com, r"stage\m08d\m08a01d\m08a01d-info", arc4::STAGE_INFO_SET)?.data.clone();
        // Verify SIS v6 compatibility against mhgu-resource codec.
        let sis_a00 = mhgu_resource::stage::StageInfoSet::from_bytes(&sis_a00_raw)?;
        let sis_a01 = mhgu_resource::stage::StageInfoSet::from_bytes(&sis_a01_raw)?;
        let supply_box_xz = sis_a00
            .acts
            .first()
            .map(|act| (act.pos[0], act.pos[2]));

        let area_info = AreaInfo {
            areas: vec![
                AreaRecord {
                    map_offset_x: M08_AREA_TABLE[0].0,
                    map_offset_z: M08_AREA_TABLE[0].1,
                    map_scale: M08_AREA_TABLE[0].2,
                    extra_0a: 0,
                    temp_flag: 0,
                    cart_pos: [
                        sis_a00.default_spawn.pos[0].round() as i16,
                        sis_a00.default_spawn.pos[1].round() as i16,
                        sis_a00.default_spawn.pos[2].round() as i16,
                    ],
                    cart_flags: 0x00fa,
                },
                AreaRecord {
                    map_offset_x: M08_AREA_TABLE[1].0,
                    map_offset_z: M08_AREA_TABLE[1].1,
                    map_scale: M08_AREA_TABLE[1].2,
                    extra_0a: 0,
                    temp_flag: 0,
                    cart_pos: [
                        sis_a01.default_spawn.pos[0].round() as i16,
                        sis_a01.default_spawn.pos[1].round() as i16,
                        sis_a01.default_spawn.pos[2].round() as i16,
                    ],
                    cart_flags: 0x0140,
                },
            ],
        };
        let set_item_data = SetItemData::camp_and_arenas(2, false);

        let base_assets = read_gu_arc(&native.join("loc/arc/stage/map_com/m16.arc"))?;
        let mut out_assets = Vec::with_capacity(base_assets.len() + 2);
        for mut a in base_assets {
            if matches!(a.kind, 0x02dd_067f | 0x6b41_a2f9) {
                continue;
            }
            let new_path = rename_m16_path(&a.name, map_id);
            let is_a00 = new_path.contains(&format!("{m_tag}a00"));
            match a.kind {
                0x51fc_779f => {
                    a.data = if new_path.ends_with("-a-g00") {
                        if is_a00 { a00_g00.clone() } else { a01_g00.clone() }
                    } else if new_path.ends_with("-a-w00") {
                        if is_a00 { a00_w00.clone() } else { a01_w00.clone() }
                    } else if new_path.ends_with("-a-g00-shell") {
                        if is_a00 { a00_g00.clone() } else { a01_g00_shl.clone() }
                    } else if new_path.ends_with("-a-w00-shell") {
                        if is_a00 { a00_w00.clone() } else { a01_w00_shl.clone() }
                    } else if new_path.ends_with("-a-cam") {
                        if is_a00 { a00_cam.clone() } else { a01_cam.clone() }
                    } else {
                        a.data
                    };
                }
                STAGE_INFO_SET => {
                    a.data = if is_a00 {
                        sis_a00_raw.clone()
                    } else {
                        sis_a01_raw.clone()
                    };
                }
                AREA_INFO => a.data = area_info.to_bytes(),
                SET_ITEM_DATA => a.data = set_item_data.to_bytes(),
                POINT_POS => a.data = empty_point_pos(),
                WAY_POINT => a.data = empty_way_point(),
                ITEM_POP_LIST => a.data = empty_item_pop_list(),
                ITEM_POP_SET => a.data = empty_item_pop_set(2),
                0x5a52_5c16 => a.data = EMPTY_PEL.to_vec(),
                _ => {}
            }
            a.name = new_path;
            out_assets.push(a);
        }

        // Three Speartip Crag destructible rock/spire stages (`mId = 1, 2, 3`, triggered by Dalamadur).
        out_assets.push(Asset {
            name: format!("table\\stage\\kowareObjData\\{m_tag}d"),
            kind: 0x02dd_067f,
            data: encode_koware_obj_data(&[
                (1, 1, 0, 0, 50),
                (1, 2, 1, 0, 50),
                (1, 3, 2, 0, 50),
            ]),
        });

        write_gu_arc(
            &args.output.join(format!("loc/arc/stage/map_com/{m_tag}.arc")),
            &out_assets,
        )?;
        (a00_wb, a01_wb, supply_box_xz)
    };

    // 5. Decode MH4U Speartip Crag minimap sprite sheets (`m08d_ID`, `m08a00_ID`, `m08a01_ID`),
    //    crop each clean map region without digits/duplicate states, align mathematically with
    //    GU `CF0[16]` / `DEC[16]`, and emit localized `map_com` + `mapUI` ARCs for all 7 languages.
    let map_ov_arc = arc4::read_arc(&args.dat.join("eng/data/m08_map.arc"))?;
    let map_a0_arc = arc4::read_arc(&args.dat.join("eng/data/m08a00_map.arc"))?;
    let map_a1_arc = arc4::read_arc(&args.dat.join("eng/data/m08a01_map.arc"))?;
    let ov_dec = tex4::decode(&arc4::find_asset(&map_ov_arc, r"lyt\quest\m08\m08d_ID", arc4::TEXTURE)?.data)?;
    let a0_dec = tex4::decode(&arc4::find_asset(&map_a0_arc, r"lyt\quest\m08\m08a00_ID", arc4::TEXTURE)?.data)?;
    let a1_dec = tex4::decode(&arc4::find_asset(&map_a1_arc, r"lyt\quest\m08\m08a01_ID", arc4::TEXTURE)?.data)?;

    // Top-left 64x64 quadrant of `m08d_ID` is the intact Speartip Crag overview map.
    let ov_rgba = resample_minimap_cropped(
        ov_dec.width,
        ov_dec.rgba(),
        (0, 64, 0, 64),
        (32.0, 32.0),
        (1.0 / OVERVIEW_QUADRANT_SCALE, 1.0 / OVERVIEW_QUADRANT_SCALE),
        (128.0, 128.0),
    );
    let a0_crop = (28u32, 112u32, 40u32, 100u32);
    let a0_src = cropped_alpha_bounds(a0_dec.width, a0_dec.rgba(), a0_crop);
    let a0_w_c = (0.5 * (a00_wb.0 + a00_wb.1), 0.5 * (a00_wb.2 + a00_wb.3));
    let mut a0_rgba = resample_minimap_cropped(
        a0_dec.width,
        a0_dec.rgba(),
        a0_crop,
        (0.5 * (a0_src.0 + a0_src.1 + 1.0), 0.5 * (a0_src.2 + a0_src.3 + 1.0)),
        (
            ((a0_src.1 - a0_src.0 + 1.0) / (a00_wb.1 - a00_wb.0).max(1.0)) / A00_DETAIL_PX_PER_UNIT,
            ((a0_src.3 - a0_src.2 + 1.0) / (a00_wb.3 - a00_wb.2).max(1.0)) / A00_DETAIL_PX_PER_UNIT,
        ),
        (
            A00_DETAIL_CENTER_PX.0 + a0_w_c.0 * A00_DETAIL_PX_PER_UNIT,
            A00_DETAIL_CENTER_PX.1 + a0_w_c.1 * A00_DETAIL_PX_PER_UNIT,
        ),
    );
    if let Some(sb) = supply_box_xz {
        draw_minimap_marker(
            &mut a0_rgba,
            A00_DETAIL_CENTER_PX,
            A00_DETAIL_PX_PER_UNIT,
            sb,
            3,
            [74, 168, 244, 255],
        );
    }
    let a1_crop = (20u32, 102u32, 14u32, 106u32);
    let a1_src = cropped_alpha_bounds(a1_dec.width, a1_dec.rgba(), a1_crop);
    let a1_w_c = (0.5 * (a01_wb.0 + a01_wb.1), 0.5 * (a01_wb.2 + a01_wb.3));
    let a1_rgba = resample_minimap_cropped(
        a1_dec.width,
        a1_dec.rgba(),
        a1_crop,
        (0.5 * (a1_src.0 + a1_src.1 + 1.0), 0.5 * (a1_src.2 + a1_src.3 + 1.0)),
        (
            ((a1_src.1 - a1_src.0 + 1.0) / (a01_wb.1 - a01_wb.0).max(1.0)) / A01_DETAIL_PX_PER_UNIT,
            ((a1_src.3 - a1_src.2 + 1.0) / (a01_wb.3 - a01_wb.2).max(1.0)) / A01_DETAIL_PX_PER_UNIT,
        ),
        (
            A01_DETAIL_CENTER_PX.0 + a1_w_c.0 * A01_DETAIL_PX_PER_UNIT,
            A01_DETAIL_CENTER_PX.1 + a1_w_c.1 * A01_DETAIL_PX_PER_UNIT,
        ),
    );

    let ov_tex = tex::rgba8_unmipped(256, 256, &ov_rgba)?;
    let a0_tex = tex::rgba8_unmipped(256, 256, &a0_rgba)?;
    let a1_tex = tex::rgba8_unmipped(256, 256, &a1_rgba)?;

    for lang in LANGUAGES {
        let map_com_src = native.join(format!("{lang}/arc/stage/map_com/m16_{lang}.arc"));
        if map_com_src.exists() {
            let mut assets = read_gu_arc(&map_com_src)?;
            for a in &mut assets {
                if a.kind == TEXTURE && a.name.contains("HD_map_16dn_BM_NOMIP") {
                    a.data = ov_tex.clone();
                } else if a.kind == GUI_RESOURCE && a.name.contains("map16dn") {
                    let mut gui = retarget_fixed_ascii(
                        std::mem::take(&mut a.data),
                        &[
                            ("map_16", &map_u_tag),
                            ("map16", &map_tag),
                            ("\\m16\\", &format!("\\{m_tag}\\")),
                        ],
                    )?;
                    hide_sanctuary_gui_highlight(&mut gui, [116.0, 88.0])?;
                    a.data = gui;
                }
                a.name = rename_m16_path(&a.name, map_id);
            }
            write_gu_arc(
                &args.output.join(format!("{lang}/arc/stage/map_com/{m_tag}_{lang}.arc")),
                &assets,
            )?;
        }

        let clean_area_ui_src = native.join(format!("{lang}/arc/stage/mapUI/m16d/a00_ui_{lang}.arc"));
        if clean_area_ui_src.exists() {
            let template_assets = read_gu_arc(&clean_area_ui_src)?;
            for (area_idx, area_tex) in [(0u8, &a0_tex), (1u8, &a1_tex)] {
                let target_area_tag = format!("{m_tag}a{area_idx:02}dn");
                let mut assets: Vec<Asset> = template_assets
                    .iter()
                    .map(|a| Asset {
                        name: a.name.clone(),
                        kind: a.kind,
                        data: a.data.clone(),
                    })
                    .collect();
                for a in &mut assets {
                    if a.kind == TEXTURE && a.name.contains("HD_m16a00dn_BM_NOMIP") {
                        a.name = a.name.replace("m16a00dn", &target_area_tag);
                        a.data = area_tex.clone();
                    } else if a.kind == GUI_RESOURCE && a.name.contains("m16a00dn") {
                        a.name = a
                            .name
                            .replace("\\m16\\", &format!("\\{m_tag}\\"))
                            .replace("m16a00dn", &target_area_tag);
                        let mut gui = retarget_fixed_ascii(
                            std::mem::take(&mut a.data),
                            &[
                                ("m16a00dn", &target_area_tag),
                                ("\\m16\\", &format!("\\{m_tag}\\")),
                            ],
                        )?;
                        hide_sanctuary_gui_highlight(&mut gui, [46.0, 46.0])?;
                        a.data = gui;
                    }
                }
                write_gu_arc(
                    &args.output.join(format!(
                        "{lang}/arc/stage/mapUI/{m_tag}d/a{area_idx:02}_ui_{lang}.arc"
                    )),
                    &assets,
                )?;
            }
        }
    }

    println!(
        "Ported MH4U Speartip Crag (m08 camp + arena + sky/clouds + 3 destructibles + ambient Opus) -> {m_tag}"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn koware_obj_data_header_and_rows() {
        let bytes = encode_koware_obj_data(&[(1, 1, 0, 0, 50), (1, 2, 1, 0, 50), (1, 3, 2, 0, 50)]);
        assert_eq!(bytes.len(), 8 + 18);
        assert_eq!(f32::from_le_bytes(bytes[0..4].try_into().unwrap()), 1.1);
        assert_eq!(u32::from_le_bytes(bytes[4..8].try_into().unwrap()), 3);
        assert_eq!(&bytes[8..14], &[1, 1, 0, 0, 50, 0]);
        assert_eq!(&bytes[20..26], &[1, 3, 2, 0, 50, 0]);
    }

    #[test]
    fn cropped_minimap_resampling_excludes_out_of_crop_sprites() {
        // 128x128 sheet with a bright square in top-left (16..48, 16..48) and noise at x>=64.
        let mut sheet = vec![0u8; 128 * 128 * 4];
        for y in 16..48 {
            for x in 16..48 {
                let i = (y * 128 + x) * 4;
                sheet[i..i + 4].copy_from_slice(&[200, 180, 120, 255]);
            }
        }
        for y in 0..128 {
            for x in 64..128 {
                let i = (y * 128 + x) * 4;
                sheet[i..i + 4].copy_from_slice(&[255, 0, 0, 255]);
            }
        }
        let out = resample_minimap_cropped(
            128,
            &sheet,
            (0, 64, 0, 64),
            (32.0, 32.0),
            (1.0 / OVERVIEW_QUADRANT_SCALE, 1.0 / OVERVIEW_QUADRANT_SCALE),
            (128.0, 128.0),
        );
        // Center pixel must be warm beige, outer margin beyond 64*8/3 must be transparent.
        let c = (128 * 256 + 128) * 4;
        assert_eq!(out[c + 3], 255);
        assert!(out[c] > 180 && out[c + 1] > 160);
        // Pixel at (240, 128) is outside the 64x64 top-left quadrant and must stay transparent.
        assert_eq!(out[(128 * 256 + 240) * 4 + 3], 0);
    }
}
