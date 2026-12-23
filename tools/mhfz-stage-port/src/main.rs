//! Convert MHF-Z Ancient Ruins (`st460` camp + `st461` boss arena) into an
//! independent MHGU 1.4 custom stage (`m70` by default) on top of typed
//! `mhfz-resource` and `mhgu-resource` codecs.
use anyhow::{Context, Result, bail, ensure};
use clap::Parser;
use glam::{EulerRot, Mat3, Mat4, Vec2, Vec3};
use mhfz_resource::{
    fmod::{
        ADDRESS_WORD, BLEND_OP_WORD, COLOR_SOURCE_WORD, CULL_WORD, Component, DEST_BLEND_WORD,
        FOG_WORD, FaceGroup, Faces, Fmod, Object, SRC_BLEND_WORD, UV_MATRIX_WORD,
    },
    hits::Hits,
    image as mhf_image,
    stage::{NsoArchive, NsoMeta, NsoPlacement, NsoSubObject, StagePac, read_map_txb_png},
};
use mhgu_resource::{
    arc::{self, Asset, MATERIAL, MODEL, TEXTURE},
    model::{self, StageMeshGroup, StageVertex},
    mrl::{self, StageBlendMode, StageMaterial, StageUvAnim},
    sbc::{
        self, CAMERA_STAGE, CAMERA_SURFACE_ATTR, GROUND_STAGE_DIRT, GROUND_STAGE_GRASS,
        GROUND_STAGE_STONE, GROUND_STAGE_WOOD, GROUND_SURFACE_ATTR, SHELL_GROUND_STAGE,
        SHELL_WALL_STAGE, SbcObjectGroup, StageCollisionTriangle, WALL_STAGE, WALL_SURFACE_ATTR,
    },
    stage::{
        AREA_INFO, ActKind, AreaInfo, AreaRecord, GUI_RESOURCE, ITEM_POP_LIST, ITEM_POP_SET,
        POINT_POS, SCENE_DRAW_LIST, SET_ITEM_DATA, STAGE_INFO_SET, SetItemData, SiActCylinder,
        SiAreaAppear, SiAreaMove, SiSpawn, StageInfoSet, WAY_POINT, empty_item_pop_list,
        empty_item_pop_set, empty_point_pos, empty_way_point, retarget_fixed_ascii,
    },
    tex,
};
use std::{
    borrow::Cow,
    collections::{BTreeMap, VecDeque},
    fs,
    path::{Path, PathBuf},
};

const LANGUAGES: [&str; 7] = ["eng", "fre", "ger", "ita", "spa", "chS", "chT"];

/// Translation centering MHF-Z `st460` Camp (`X: 6184..16233, Z: 8900..13655`) around `(0, 0, 0)`
/// while keeping the West corridor exit cleanly inside the `[0..255]` `m70a00dn` detail canvas.
const A00_SHIFT: [f32; 3] = [-11250.0, 0.0, -11000.0];
/// Translation centering MHF-Z `st461` Arena (`X: 3273..12815, Z: 3811..13000`) around `(0, 0, 0)`.
const A01_SHIFT: [f32; 3] = [-8044.0, 0.0, -8600.0];

/// Original MHF-Z `dat/map.txb` member index for Ancient Ruins (`st460`/`st461`, `unk_8258A420[97]`).
const ANCIENT_RUINS_MAP_TXB_INDEX: usize = 58;
const MINIMAP_HALF_SPAN: i16 = 10000;
const OVERVIEW_HALF_SPAN: f32 = 15000.0;

/// Native HUD minimap projection parameters from `research/mhgu/main.elf` `dword_18977A8[2 * 16]`,
/// `off_1774CF0[16]`, and `off_1774DEC[16]`:
/// - Overview (`map28dn`, `CF0[16]` + `dword_18977A8[2 * 16] = 30000`): `half_span = 15000`, `scale = (1.0, 1.0)`, `off = (0.0, 0.0)`
/// - Area 0 detail (`m70a00dn`, `DEC[16][0]`): `scale44 = 2.8`, `2 * off48 = (+20.0, +16.0)`
/// - Area 1 detail (`m70a01dn`, `DEC[16][1]`): `scale44 = 1.9`, `2 * off48 = (+4.0, +8.0)`
const OVERVIEW_CENTER_PX: (f32, f32) = (128.0, 128.0);
const OVERVIEW_PX_PER_UNIT: f32 = 128.0 / OVERVIEW_HALF_SPAN;
const A00_DETAIL_CENTER_PX: (f32, f32) = (128.0 + 20.0, 128.0 + 16.0);
const A00_DETAIL_PX_PER_UNIT: f32 = (128.0 * 2.8) / 10000.0;
const A01_DETAIL_CENTER_PX: (f32, f32) = (128.0 + 4.0, 128.0 + 8.0);
const A01_DETAIL_PX_PER_UNIT: f32 = (128.0 * 1.9) / 10000.0;

/// Empty 20-byte `PEL\0` particle emitter list header matching retail `effect\pel\st\m16_100`.
const EMPTY_PEL: [u8; 20] = [
    b'P', b'E', b'L', 0, 0x0f, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
];

#[derive(Parser)]
#[command(about = "Convert MHF-Z Ancient Ruins (st460/st461) to an independent MHGU custom stage")]
struct Args {
    /// Frontier dat directory containing stage/st460.pac and stage/st461.pac
    #[arg(long)]
    dat: PathBuf,
    /// MHGU 1.4 RomFS directory containing nativeNX/
    #[arg(long)]
    romfs: PathBuf,
    /// Output nativeNX directory for generated custom stage ARCs
    #[arg(long)]
    output: PathBuf,
    /// Target custom MHGU map ID (28..=99; Frontier ports use 70..=89)
    #[arg(long, default_value_t = 70)]
    map_id: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct MatKey {
    nso_id: u32,
    fmod_mat: u32,
    blend: StageBlendMode,
    unlit: bool,
    two_sided: bool,
    wrap_uv: bool,
    uv_anim: StageUvAnim,
}

#[derive(Clone, Copy)]
struct RenderWords {
    color_source: u32,
    cull: u32,
    uv_matrix: u32,
    fog: u32,
    src_blend: u32,
    dest_blend: u32,
    blend_op: u32,
    address: u32,
}

impl Default for RenderWords {
    fn default() -> Self {
        Self {
            color_source: 0,
            cull: 1,
            uv_matrix: 0,
            fog: 0,
            src_blend: 2,
            dest_blend: 3,
            blend_op: 0,
            address: 0,
        }
    }
}

fn object_render_words(obj: &Object<'_>) -> RenderWords {
    for c in &obj.components {
        if let Component::Rendering(r) = c {
            let w = &r.words;
            return RenderWords {
                color_source: w[COLOR_SOURCE_WORD],
                cull: w[CULL_WORD],
                uv_matrix: w[UV_MATRIX_WORD],
                fog: w[FOG_WORD],
                src_blend: w[SRC_BLEND_WORD],
                dest_blend: w[DEST_BLEND_WORD],
                blend_op: w[BLEND_OP_WORD],
                address: w[ADDRESS_WORD],
            };
        }
    }
    RenderWords::default()
}

fn sub_object_transform(
    sub: &NsoSubObject,
    placement: Option<&NsoPlacement>,
    area_shift: [f32; 3],
) -> (Mat4, Mat3) {
    let scl = Vec3::new(
        if sub.scale[0].abs() < 1e-5 { 1.0 } else { sub.scale[0] },
        if sub.scale[1].abs() < 1e-5 { 1.0 } else { sub.scale[1] },
        if sub.scale[2].abs() < 1e-5 { 1.0 } else { sub.scale[2] },
    );
    let rot = Mat4::from_euler(
        EulerRot::ZYX,
        sub.rot_rad[2],
        sub.rot_rad[1],
        sub.rot_rad[0],
    );
    let local = Mat4::from_translation(Vec3::from_array(sub.pos)) * rot * Mat4::from_scale(scl);

    let inst = if let Some(p) = placement {
        let iscl = Vec3::new(
            if p.scale[0].abs() < 1e-5 { 1.0 } else { p.scale[0] },
            if p.scale[1].abs() < 1e-5 { 1.0 } else { p.scale[1] },
            if p.scale[2].abs() < 1e-5 { 1.0 } else { p.scale[2] },
        );
        Mat4::from_translation(Vec3::from_array(p.pos)) * Mat4::from_scale(iscl)
    } else {
        Mat4::IDENTITY
    };

    let world = Mat4::from_translation(Vec3::from_array(area_shift)) * inst * local;
    let normal_mat = Mat3::from_mat4(world).inverse().transpose();
    (world, normal_mat)
}

fn classify_blend_and_lighting(
    sub: &NsoSubObject,
    rw: RenderWords,
    tex_has_cutout_alpha: bool,
    tex_has_soft_alpha: bool,
    tex_has_soft_foam: bool,
    verts_have_alpha_fade: bool,
    is_near_ground_or_prop: bool,
    is_base_sky_dome: bool,
    is_water_scroll: bool,
) -> (StageBlendMode, bool, bool, bool) {
    if is_base_sky_dome {
        return (StageBlendMode::Opaque, true, true, false);
    }
    let is_additive = sub.is_additive_override()
        || (rw.blend_op == 0
            && (rw.dest_blend == 1 || (rw.src_blend == 1 && rw.dest_blend == 1)));
    let blend = if is_additive {
        StageBlendMode::Additive
    } else if is_water_scroll
        && (verts_have_alpha_fade || tex_has_soft_foam || tex_has_cutout_alpha)
    {
        StageBlendMode::AlphaBlend
    } else if sub.alpha_ref > 0 && sub.alpha_ref < 96 && verts_have_alpha_fade {
        StageBlendMode::AlphaBlend
    } else if sub.alpha_ref > 0 && (tex_has_cutout_alpha || verts_have_alpha_fade) {
        StageBlendMode::Cutout
    } else if verts_have_alpha_fade || tex_has_soft_alpha {
        StageBlendMode::AlphaBlend
    } else if tex_has_cutout_alpha {
        StageBlendMode::Cutout
    } else {
        StageBlendMode::Opaque
    };
    // Keep all non-additive playable-area ground, terrain decals, props, and pillars on GU's lit
    // `MaterialStd` (`0x5fb0ebe4`) so ground/water blend layers match the base terrain lighting.
    // Use unlit `MaterialConstant` (`0x23823d1b`) for additive shafts, sky domes, clouds, and
    // outer horizons (paired with `BSSolid` / `BSBlendAlpha` / `BSAddAlpha`).
    let unlit = if blend == StageBlendMode::Additive {
        true
    } else if is_near_ground_or_prop {
        false
    } else {
        sub.is_unlit() || rw.fog != 0 || blend == StageBlendMode::AlphaBlend
    };

    let two_sided = rw.cull == 0
        || matches!(
            blend,
            StageBlendMode::Cutout | StageBlendMode::AlphaBlend | StageBlendMode::Additive
        );
    let wrap_uv = rw.address == 0;
    (blend, unlit, two_sided, wrap_uv)
}

fn nso_sub_objects<'a>(nso: &'a NsoArchive, obj_count: usize) -> Cow<'a, [NsoSubObject]> {
    if let Some(meta) = &nso.meta {
        Cow::Borrowed(&meta.sub_objects)
    } else {
        Cow::Owned(
            (0..obj_count)
                .map(|mi| NsoSubObject {
                    pos: [0.0; 3],
                    scale: [1.0; 3],
                    rot_rad: [0.0; 3],
                    unk_24: [0; 2],
                    uv_period: [0; 2],
                    uv_seed: 0,
                    bone: 0,
                    rot_order: 0,
                    unk_2f: 0,
                    flags: 0x2000_0000,
                    mesh_index: mi as u8,
                    alpha_ref: 0,
                    color_track: 0,
                    pos_track: 0,
                    scale_track: 0,
                    rot_track: 0,
                    unk_3a: 0,
                    light_group: 0,
                    tail: [0; 8],
                })
                .collect(),
        )
    }
}

fn convex_hull_xz(points: &[[f32; 2]]) -> Vec<[f32; 2]> {
    let mut pts = points.to_vec();
    pts.sort_by(|a, b| a[0].total_cmp(&b[0]).then_with(|| a[1].total_cmp(&b[1])));
    let mut deduped: Vec<[f32; 2]> = Vec::with_capacity(pts.len());
    for p in pts {
        if let Some(&last) = deduped.last() {
            if (p[0] - last[0]).abs() < 1e-3 && (p[1] - last[1]).abs() < 1e-3 {
                continue;
            }
        }
        deduped.push(p);
    }
    if deduped.len() < 3 {
        return deduped;
    }

    let cross = |o: [f32; 2], a: [f32; 2], b: [f32; 2]| -> f32 {
        (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
    };
    let mut lower = Vec::with_capacity(deduped.len());
    for &p in &deduped {
        while lower.len() >= 2 && cross(lower[lower.len() - 2], lower[lower.len() - 1], p) <= 0.0 {
            lower.pop();
        }
        lower.push(p);
    }
    let mut upper = Vec::with_capacity(deduped.len());
    for &p in deduped.iter().rev() {
        while upper.len() >= 2 && cross(upper[upper.len() - 2], upper[upper.len() - 1], p) <= 0.0 {
            upper.pop();
        }
        upper.push(p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

fn polygon_area_and_centroid(poly: &[[f32; 2]]) -> (f32, [f32; 2]) {
    if poly.len() < 3 {
        return (0.0, [0.0, 0.0]);
    }
    let mut signed_area2 = 0.0f32;
    let mut cx_acc = 0.0f32;
    let mut cz_acc = 0.0f32;
    let mut avg_x = 0.0f32;
    let mut avg_z = 0.0f32;
    for i in 0..poly.len() {
        let p0 = poly[i];
        let p1 = poly[(i + 1) % poly.len()];
        let c = p0[0] * p1[1] - p1[0] * p0[1];
        signed_area2 += c;
        cx_acc += (p0[0] + p1[0]) * c;
        cz_acc += (p0[1] + p1[1]) * c;
        avg_x += p0[0];
        avg_z += p0[1];
    }
    let area = (signed_area2 * 0.5).abs();
    let centroid = if signed_area2.abs() < 1e-4 {
        let inv = 1.0 / poly.len() as f32;
        [avg_x * inv, avg_z * inv]
    } else {
        let inv = 1.0 / (3.0 * signed_area2);
        [cx_acc * inv, cz_acc * inv]
    };
    (area, centroid)
}

fn extrude_hull_outward_walls(hull: &[[f32; 2]], y_bot: f32, y_top: f32) -> Vec<[[f32; 3]; 3]> {
    let (area, centroid) = polygon_area_and_centroid(hull);
    if hull.len() < 3 || area < 2500.0 {
        return Vec::new();
    }
    let mut walls = Vec::with_capacity(hull.len() * 2);
    for i in 0..hull.len() {
        let p0 = hull[i];
        let p1 = hull[(i + 1) % hull.len()];
        let dx = p1[0] - p0[0];
        let dz = p1[1] - p0[1];
        if dx * dx + dz * dz < 1.0 {
            continue;
        }
        let nx = -dz;
        let nz = dx;
        let mid = [(p0[0] + p1[0]) * 0.5, (p0[1] + p1[1]) * 0.5];
        let (a, b) = if nx * (mid[0] - centroid[0]) + nz * (mid[1] - centroid[1]) < 0.0 {
            (p1, p0)
        } else {
            (p0, p1)
        };
        walls.push([[a[0], y_bot, a[1]], [b[0], y_bot, b[1]], [b[0], y_top, b[1]]]);
        walls.push([[a[0], y_bot, a[1]], [b[0], y_top, b[1]], [a[0], y_top, a[1]]]);
    }
    walls
}

struct DestructibleObstacle {
    nso_id: u32,
    group_id: u32,
    center_xz: [f32; 2],
    min_y: f32,
    max_y: f32,
    radius: f32,
    walls: Vec<[[f32; 3]; 3]>,
}

struct KowareObjEntry {
    area: u8,
    id: u8,
    sync_idx: u8,
    flag: u8,
    hp: u16,
}

fn encode_koware_obj_data(entries: &[KowareObjEntry]) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 + entries.len() * 6);
    out.extend_from_slice(&1.1f32.to_le_bytes());
    out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    for e in entries {
        out.push(e.area);
        out.push(e.id);
        out.push(e.sync_idx);
        out.push(e.flag);
        out.extend_from_slice(&e.hp.to_le_bytes());
    }
    out
}

fn patch_koware_sdl_template(
    template: &[u8],
    map_id: u8,
    area_idx: u8,
    obs: &DestructibleObstacle,
) -> Result<Vec<u8>> {
    ensure!(
        template.len() >= 3163,
        "unexpected koware SDL template size {}",
        template.len()
    );
    let mut data = template.to_vec();
    let k = obs.group_id;
    let [cx, cz] = obs.center_xz;
    let base_y = obs.min_y + 150.0;
    let at_radius = (obs.radius + 80.0).clamp(240.0, 2200.0);
    let at_top_y = (obs.max_y - obs.min_y - 200.0).clamp(200.0, 600.0);

    let write_f32s = |buf: &mut [u8], off: usize, vals: &[f32]| {
        for (i, &v) in vals.iter().enumerate() {
            buf[off + i * 4..off + i * 4 + 4].copy_from_slice(&v.to_le_bytes());
        }
    };
    let write_u32s = |buf: &mut [u8], off: usize, vals: &[u32]| {
        for (i, &v) in vals.iter().enumerate() {
            buf[off + i * 4..off + i * 4 + 4].copy_from_slice(&v.to_le_bytes());
        }
    };

    // Verified fixed offsets in retail `stage\m16d\m16a01d\sdl\m16a01d-k01` (3163 bytes).
    // `uKowareObj::update` (`sub_512EB0`) places the child model at `mBasePos + mOffset` while
    // `sub_51155C` places the break capsule at `mBasePos + mAtPos0 .. + mAtPos1`. Since the MOD
    // vertices already preserve world Y (`local_shift.y = shift[1]`), keep `mBasePos.y = 0.0`
    // and carry `base_y` on `mAtPos0.y` so the visual pillar sits flush on the ground.
    write_f32s(&mut data, 1696, &[cx, 0.0, cz, 0.0]); // mBasePos
    write_u32s(&mut data, 1760, &[k]); // mId
    write_f32s(&mut data, 1840, &[at_radius]); // mAtRadius
    write_f32s(&mut data, 1856, &[0.0, base_y, 0.0, 0.0]); // mAtPos0
    write_f32s(&mut data, 1888, &[0.0, at_top_y, 0.0, 0.0]); // mAtPos1
    write_f32s(&mut data, 2128, &[cx, 0.0, cz, 0.0]); // mPos[0] (intact)
    write_f32s(&mut data, 2144, &[cx, -2000.0, cz, 0.0]); // mPos[1] (broken)
    write_f32s(&mut data, 2480, &[cx, base_y + 50.0, cz, 0.0]); // mCameraCheckPos
    write_f32s(&mut data, 2544, &[cx, 0.0, cz, 0.0]); // mSdlSeReqPos[0]
    write_f32s(&mut data, 2560, &[cx, 0.0, cz, 0.0]); // mSdlSeReqPos[1]
    write_u32s(&mut data, 2592, &[u32::from(area_idx), u32::from(area_idx)]); // mSdlSeReqArea

    let short_name = format!("m{map_id:02}a{area_idx:02}d-k{k:02}m01");
    let full_path = format!(
        "stage\\m{map_id:02}d\\m{map_id:02}a{area_idx:02}d\\{short_name}"
    );
    data = retarget_fixed_ascii(
        data,
        &[
            ("stage\\m16d\\m16a01d\\m16a01d-k01m01", full_path.as_str()),
            ("m16a01d-k01m01", short_name.as_str()),
        ],
    )?;
    Ok(data)
}

/// Extract per-NSO solid convex-hull perimeter walls and bounds for destructible ruin/pillar NSOs
/// (`chunk 13`), whose interiors are omitted from MHF-Z's static `HITS[0]`.
fn extract_nso_destructible_obstacles(
    pac: &StagePac,
    shift: [f32; 3],
) -> Result<Vec<DestructibleObstacle>> {
    let Some(bundle) = &pac.nso_bundle else {
        return Ok(Vec::new());
    };
    let mut obstacles = Vec::new();
    for (&nso_id, nso) in &bundle.nsos {
        if !nso.has_chunk_type(13) {
            continue;
        }
        let Some(fmod_bytes) = nso.fmod_bytes.as_deref() else {
            continue;
        };
        let fmod = Fmod::parse(fmod_bytes)
            .with_context(|| format!("parse obstacle NSO {nso_id:#06x} FMOD"))?;
        let fmod_objs: Vec<&Object<'_>> = fmod.objects().collect();
        let placement = bundle.placement_for(nso_id);
        let subs = nso_sub_objects(nso, fmod_objs.len());
        let mut walls = Vec::new();
        let mut nso_min_x = f32::INFINITY;
        let mut nso_max_x = f32::NEG_INFINITY;
        let mut nso_min_y = f32::INFINITY;
        let mut nso_max_y = f32::NEG_INFINITY;
        let mut nso_min_z = f32::INFINITY;
        let mut nso_max_z = f32::NEG_INFINITY;
        for sub in subs.iter() {
            if sub.is_hidden()
                || sub.is_billboard()
                || sub.is_spline_animated()
                || (sub.flags & 0x0004_c000) != 0
            {
                continue;
            }
            let Some(&obj) = fmod_objs.get(sub.mesh_index as usize) else {
                continue;
            };
            let Some(pos_block) = obj.positions() else {
                continue;
            };
            let (world_mat, _) = sub_object_transform(sub, placement, shift);
            let mut min_y = f32::INFINITY;
            let mut max_y = f32::NEG_INFINITY;
            let mut all_xz = Vec::with_capacity(pos_block.values.len());
            let mut waist_xz = Vec::with_capacity(pos_block.values.len());
            for &p in &pos_block.values {
                let wp = world_mat.transform_point3(Vec3::from_array(p));
                min_y = min_y.min(wp.y);
                max_y = max_y.max(wp.y);
                all_xz.push([wp.x, wp.z]);
                if wp.y <= 420.0 {
                    waist_xz.push([wp.x, wp.z]);
                }
            }
            if min_y > 220.0 || max_y < 40.0 {
                continue;
            }
            let pts = if waist_xz.len() >= 3 {
                &waist_xz
            } else {
                &all_xz
            };
            for &[x, z] in pts {
                nso_min_x = nso_min_x.min(x);
                nso_max_x = nso_max_x.max(x);
                nso_min_z = nso_min_z.min(z);
                nso_max_z = nso_max_z.max(z);
            }
            nso_min_y = nso_min_y.min(min_y);
            nso_max_y = nso_max_y.max(max_y);
            let hull = convex_hull_xz(pts);
            walls.extend(extrude_hull_outward_walls(&hull, -200.0, 1200.0));
        }
        if walls.is_empty() {
            continue;
        }
        let cx = 0.5 * (nso_min_x + nso_max_x);
        let cz = 0.5 * (nso_min_z + nso_max_z);
        let radius = 0.5 * (nso_max_x - nso_min_x).hypot(nso_max_z - nso_min_z);
        let group_id = (obstacles.len() + 1) as u32;
        obstacles.push(DestructibleObstacle {
            nso_id,
            group_id,
            center_xz: [cx, cz],
            min_y: nso_min_y,
            max_y: nso_max_y,
            radius,
            walls,
        });
    }
    Ok(obstacles)
}

struct AreaCollisions {
    ground_sbc: Vec<u8>,
    wall_sbc: Vec<u8>,
    shell_ground_sbc: Vec<u8>,
    shell_wall_sbc: Vec<u8>,
    cam_sbc: Vec<u8>,
}

fn shift_pos(p: [f32; 3], shift: [f32; 3]) -> [f32; 3] {
    [p[0] + shift[0], p[1] + shift[1], p[2] + shift[2]]
}

fn non_degenerate(v: &[[f32; 3]; 3]) -> bool {
    let e1 = Vec3::from_array(v[1]) - Vec3::from_array(v[0]);
    let e2 = Vec3::from_array(v[2]) - Vec3::from_array(v[0]);
    e1.cross(e2).length_squared() >= 1e-3
}

fn build_area_collisions(
    pac: &StagePac,
    shift: [f32; 3],
    seed_xz: [f32; 2],
) -> Result<(AreaCollisions, PlayableGrid)> {
    let ground_rows = [
        GROUND_STAGE_STONE,
        GROUND_STAGE_DIRT,
        GROUND_STAGE_GRASS,
        GROUND_STAGE_WOOD,
    ];
    let mut raw_ground = Vec::new();
    let mut raw_walkable = Vec::new();

    for t in &pac.ground_hits.triangles {
        if t.is_abyss_catch() || t.normal[1] <= 0.25 {
            continue;
        }
        let v = [
            shift_pos(t.vertices[0], shift),
            shift_pos(t.vertices[1], shift),
            shift_pos(t.vertices[2], shift),
        ];
        if !non_degenerate(&v) {
            continue;
        }
        let stage_index = match t.surface_kind() {
            2 => 1, // dirt
            4 => 2, // grass
            6 => 3, // wood / camp mat
            _ => 0, // stone
        };
        raw_walkable.push(v);
        raw_ground.push((v, stage_index));
    }
    ensure!(!raw_ground.is_empty(), "stage ground HITS produced zero walkable triangles");

    let mut wall_tris = Vec::new();
    let mut barrier_wall_tris = Vec::new();
    let mut cam_wall_tris = Vec::new();
    for t in &pac.wall_hits.triangles {
        if t.is_abyss_catch() {
            continue;
        }
        let v = [
            shift_pos(t.vertices[0], shift),
            shift_pos(t.vertices[1], shift),
            shift_pos(t.vertices[2], shift),
        ];
        if !non_degenerate(&v) {
            continue;
        }
        if t.normal[1].abs() < 0.75 {
            barrier_wall_tris.push(v);
        }
        wall_tris.push(StageCollisionTriangle {
            v,
            stage_index: 0,
            surface_attr: WALL_SURFACE_ATTR,
        });
        cam_wall_tris.push(StageCollisionTriangle {
            v,
            stage_index: 0,
            surface_attr: CAMERA_SURFACE_ATTR,
        });
    }
    let destructibles = extract_nso_destructible_obstacles(pac, shift)?;
    ensure!(!wall_tris.is_empty(), "stage wall HITS produced zero wall triangles");

    // Keep destructible obstacle interiors walkable in `playable_grid` and `ground_sbc` so
    // hunters and monsters can traverse the footprint once `uKowareObj` disables SBC group `k`.
    let playable_grid = build_playable_floor_grid(&raw_walkable, &barrier_wall_tris, seed_xz)?;

    let mut ground_tris = Vec::new();
    let mut shell_ground_tris = Vec::new();
    let mut cam_tris = Vec::new();
    for (v, stage_index) in raw_ground {
        if !playable_grid.overlaps_ground_triangle(&v) {
            continue;
        }
        ground_tris.push(StageCollisionTriangle {
            v,
            stage_index,
            surface_attr: GROUND_SURFACE_ATTR,
        });
        shell_ground_tris.push(StageCollisionTriangle {
            v,
            stage_index: 0,
            surface_attr: GROUND_SURFACE_ATTR,
        });
        cam_tris.push(StageCollisionTriangle {
            v,
            stage_index: 0,
            surface_attr: CAMERA_SURFACE_ATTR,
        });
    }
    ensure!(
        !ground_tris.is_empty(),
        "stage ground HITS produced zero playable interior triangles"
    );
    cam_tris.extend(cam_wall_tris);

    let mut obs_wall_sets: Vec<(u32, Vec<StageCollisionTriangle>)> = Vec::with_capacity(destructibles.len());
    let mut obs_cam_sets: Vec<(u32, Vec<StageCollisionTriangle>)> = Vec::with_capacity(destructibles.len());
    for obs in &destructibles {
        let mut ow = Vec::new();
        let mut oc = Vec::new();
        for &v in &obs.walls {
            if !non_degenerate(&v) {
                continue;
            }
            ow.push(StageCollisionTriangle {
                v,
                stage_index: 0,
                surface_attr: WALL_SURFACE_ATTR,
            });
            oc.push(StageCollisionTriangle {
                v,
                stage_index: 0,
                surface_attr: CAMERA_SURFACE_ATTR,
            });
        }
        if !ow.is_empty() {
            // GU `uKowareObj` (`sub_513260` -> `sub_4FFDC4`) uses a pair of SBC group IDs per
            // `mId = k`: `2*k - 1` is enabled while intact and disabled on break, while `2*k`
            // is disabled while intact and enabled on break.
            let intact_sbc_group = obs.group_id * 2 - 1;
            obs_wall_sets.push((intact_sbc_group, ow));
            obs_cam_sets.push((intact_sbc_group, oc));
        }
    }

    let mut wall_groups = Vec::with_capacity(1 + obs_wall_sets.len());
    wall_groups.push(SbcObjectGroup {
        group_id: 0,
        triangles: &wall_tris,
    });
    for (gid, tris) in &obs_wall_sets {
        wall_groups.push(SbcObjectGroup {
            group_id: *gid,
            triangles: tris,
        });
    }

    let mut cam_groups = Vec::with_capacity(1 + obs_cam_sets.len());
    cam_groups.push(SbcObjectGroup {
        group_id: 0,
        triangles: &cam_tris,
    });
    for (gid, tris) in &obs_cam_sets {
        cam_groups.push(SbcObjectGroup {
            group_id: *gid,
            triangles: tris,
        });
    }

    Ok((
        AreaCollisions {
            ground_sbc: sbc::build_sbc_multi(&ground_tris, &ground_rows)?,
            wall_sbc: sbc::build_sbc_groups(&wall_groups, &[WALL_STAGE])?,
            shell_ground_sbc: sbc::build_sbc_multi(&shell_ground_tris, &[SHELL_GROUND_STAGE])?,
            shell_wall_sbc: sbc::build_sbc_groups(&wall_groups, &[SHELL_WALL_STAGE])?,
            cam_sbc: sbc::build_sbc_groups(&cam_groups, &[CAMERA_STAGE])?,
        },
        playable_grid,
    ))
}

/// Evaluate walkable floor `Y` in MHF-Z coordinates before shifting, capping hits at `max_y`.
fn snap_ground_y_below(
    hits: &Hits,
    raw_x: f32,
    raw_z: f32,
    max_y: f32,
    label: &str,
) -> Result<f32> {
    let mut best: Option<f32> = None;
    for t in &hits.triangles {
        if t.is_abyss_catch() || t.normal[1] <= 0.25 {
            continue;
        }
        let [a, b, c] = t.vertices;
        let v0 = [c[0] - a[0], c[2] - a[2]];
        let v1 = [b[0] - a[0], b[2] - a[2]];
        let v2 = [raw_x - a[0], raw_z - a[2]];
        let dot00 = v0[0] * v0[0] + v0[1] * v0[1];
        let dot01 = v0[0] * v1[0] + v0[1] * v1[1];
        let dot02 = v0[0] * v2[0] + v0[1] * v2[1];
        let dot11 = v1[0] * v1[0] + v1[1] * v1[1];
        let dot12 = v1[0] * v2[0] + v1[1] * v2[1];
        let denom = dot00 * dot11 - dot01 * dot01;
        if denom.abs() < 1e-5 {
            continue;
        }
        let u = (dot11 * dot02 - dot01 * dot12) / denom;
        let v = (dot00 * dot12 - dot01 * dot02) / denom;
        if u >= -0.02 && v >= -0.02 && u + v <= 1.02 {
            let y = -(t.normal[0] * raw_x + t.normal[2] * raw_z + t.plane_d) / t.normal[1];
            if y <= max_y {
                best = Some(best.map_or(y, |prev| prev.max(y)));
            }
        }
    }
    best.with_context(|| {
        format!("{label} ({raw_x}, {raw_z}) is not over walkable ground HITS <= {max_y}")
    })
}

/// Evaluate exact walkable floor `Y` in MHF-Z coordinates before shifting.
fn snap_ground_y(hits: &Hits, raw_x: f32, raw_z: f32, label: &str) -> Result<f32> {
    snap_ground_y_below(hits, raw_x, raw_z, f32::INFINITY, label)
}

/// Evaluate open walkable floor `Y` in MHF-Z coordinates before shifting, ignoring elevated prop tops
/// such as camp chest lids (`Y > 80`).
fn snap_floor_y(hits: &Hits, raw_x: f32, raw_z: f32, label: &str) -> Result<f32> {
    snap_ground_y_below(hits, raw_x, raw_z, 80.0, label)
}

struct StageTexCache {
    prefix: String,
    tex_stem: String,
    assets: Vec<Asset>,
    tex_paths: Vec<String>,
    decoded: BTreeMap<(u32, u32, Option<(u8, u8)>), (usize, bool, bool, bool)>,
    white_slot: Option<usize>,
}

fn flipbook_max_mips(width: u32, height: u32, cols: u8, rows: u8) -> u32 {
    let cw = width / u32::from(cols).max(1);
    let ch = height / u32::from(rows).max(1);
    let cell = cw.min(ch).max(1);
    cell.ilog2().saturating_sub(1).max(1)
}

fn gcd_u64(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a
}

fn resolve_continuous_scroll(sub: &NsoSubObject) -> Option<StageUvAnim> {
    let pu = if sub.has_uv_scroll_u() {
        sub.uv_period[0]
    } else {
        0
    };
    let pv = if sub.has_uv_scroll_v() {
        sub.uv_period[1]
    } else {
        0
    };
    match (pu, pv) {
        (0, 0) => None,
        (u, 0) => Some(StageUvAnim::Scroll {
            duration: u32::from(u.unsigned_abs()),
            delta_u: i32::from(u.signum()),
            delta_v: 0,
        }),
        (0, v) => Some(StageUvAnim::Scroll {
            duration: u32::from(v.unsigned_abs()),
            delta_u: 0,
            delta_v: i32::from(v.signum()),
        }),
        (u, v) => {
            let au = u64::from(u.unsigned_abs());
            let av = u64::from(v.unsigned_abs());
            let g = gcd_u64(au, av);
            let lcm = (au / g).saturating_mul(av);
            if lcm <= 600_000 {
                Some(StageUvAnim::Scroll {
                    duration: lcm as u32,
                    delta_u: i32::from(u.signum()) * (lcm / au) as i32,
                    delta_v: i32::from(v.signum()) * (lcm / av) as i32,
                })
            } else {
                let mut best: Option<(f64, u64, u64, u64)> = None;
                for ku in 1u64..=12 {
                    for kv in 1u64..=12 {
                        if gcd_u64(ku, kv) != 1 {
                            continue;
                        }
                        let t = (ku * au + kv * av + 1) / 2;
                        let err = ((t as f64 / ku as f64 - au as f64).abs() / au as f64)
                            .max((t as f64 / kv as f64 - av as f64).abs() / av as f64);
                        if best.map_or(true, |(b_err, ..)| err < b_err) {
                            best = Some((err, t, ku, kv));
                        }
                    }
                }
                let (_, t, ku, kv) = best?;
                Some(StageUvAnim::Scroll {
                    duration: u32::try_from(t.max(1)).ok()?,
                    delta_u: i32::from(u.signum()) * ku as i32,
                    delta_v: i32::from(v.signum()) * kv as i32,
                })
            }
        }
    }
}

fn resolve_flipbook(sub: &NsoSubObject) -> Option<StageUvAnim> {
    if !sub.is_uv_flipbook() || sub.uv_period[0] <= 1 || sub.uv_period[1] <= 0 {
        return None;
    }
    let n = sub.uv_period[0] as u32;
    let side = (n as f64).sqrt().round() as u32;
    if !(2..=16).contains(&side) || side * side != n {
        return None;
    }
    Some(StageUvAnim::Flipbook {
        duration: sub.uv_period[1] as u32,
        grid_cols: side as u8,
        grid_rows: side as u8,
        phase_cell: (u32::from(sub.uv_seed) % n) as u8,
    })
}

fn resolve_cloud_dome_scroll(
    sub: &NsoSubObject,
    meta: Option<&NsoMeta>,
    pos: &[[f32; 3]],
    uvs: &[[f32; 2]],
    faces: &Faces<'_>,
    is_near_ground_or_prop: bool,
    is_base_sky_dome: bool,
    rw: RenderWords,
) -> Option<StageUvAnim> {
    resolve_cloud_dome_scroll_strips(
        sub,
        meta,
        pos,
        uvs,
        faces.strips().map(|(_, strip)| strip.indices.as_slice()),
        is_near_ground_or_prop,
        is_base_sky_dome,
        rw,
    )
}

fn resolve_cloud_dome_scroll_strips<'a>(
    sub: &NsoSubObject,
    meta: Option<&NsoMeta>,
    pos: &[[f32; 3]],
    uvs: &[[f32; 2]],
    strips: impl IntoIterator<Item = &'a [u32]>,
    is_near_ground_or_prop: bool,
    is_base_sky_dome: bool,
    rw: RenderWords,
) -> Option<StageUvAnim> {
    if is_near_ground_or_prop
        || is_base_sky_dome
        || sub.rot_track == 0
        || sub.uv_period != [0, 0]
        || rw.address != 0
    {
        return None;
    }
    let keys: Vec<_> = meta?.transform_track(sub.rot_track).collect();
    if keys.len() < 2 {
        return None;
    }
    let first = keys.first()?;
    let last = keys.last()?;
    let dt = last.time - first.time;
    let dy = last.value[1] - first.value[1];
    let dx = (last.value[0] - first.value[0]).abs();
    let dz = (last.value[2] - first.value[2]).abs();
    if dt <= 0 || dx >= 1.0 || dz >= 1.0 || (dy.abs() - 360.0).abs() > 36.0 {
        return None;
    }

    let mut pos_votes = 0usize;
    let mut neg_votes = 0usize;
    let mut sum_abs_slope = 0.0f32;
    for strip_indices in strips {
        for w in strip_indices.windows(2) {
            let (a, b) = (w[0] as usize, w[1] as usize);
            if a == b {
                continue;
            }
            let (Some(&p0), Some(&p1)) = (pos.get(a), pos.get(b)) else {
                continue;
            };
            let (Some(&uv0), Some(&uv1)) = (uvs.get(a), uvs.get(b)) else {
                continue;
            };
            let r0 = p0[0].hypot(p0[2]);
            let r1 = p1[0].hypot(p1[2]);
            if r0 <= 5000.0 || r1 <= 5000.0 || (p0[1] - p1[1]).abs() >= 200.0 {
                continue;
            }
            let mut dphi = p1[0].atan2(p1[2]) - p0[0].atan2(p0[2]);
            if dphi > std::f32::consts::PI {
                dphi -= std::f32::consts::TAU;
            } else if dphi < -std::f32::consts::PI {
                dphi += std::f32::consts::TAU;
            }
            let du = uv1[0] - uv0[0];
            if dphi.abs() <= 0.02
                || dphi.abs() >= 1.0
                || du.abs() <= 0.01
                || du.abs() >= 0.6
            {
                continue;
            }
            let slope = du / dphi;
            if slope > 0.0 {
                pos_votes += 1;
            } else {
                neg_votes += 1;
            }
            sum_abs_slope += slope.abs();
        }
    }

    let total = pos_votes + neg_votes;
    if total < 8 || pos_votes.max(neg_votes) * 10 < total * 9 {
        return None;
    }
    let avg_abs_slope = sum_abs_slope / total as f32;
    let repeats = (avg_abs_slope * std::f32::consts::TAU).round() as u32;
    if !(1..=16).contains(&repeats) {
        return None;
    }
    let rot_sign = if dy > 0.0 { 1 } else { -1 };
    let du_dphi_sign = if pos_votes >= neg_votes { 1 } else { -1 };
    Some(StageUvAnim::Scroll {
        duration: (dt as u32 / repeats).max(1),
        delta_u: -(rot_sign * du_dphi_sign),
        delta_v: 0,
    })
}

impl StageTexCache {
    fn ensure_nso_tex(
        &mut self,
        nso_id: u32,
        nso: &NsoArchive,
        image_id: u32,
        flipbook_grid: Option<(u8, u8)>,
    ) -> Result<(usize, bool, bool, bool)> {
        if let Some(&cached) = self.decoded.get(&(nso_id, image_id, flipbook_grid)) {
            return Ok(cached);
        }
        let png = nso
            .texture_png(image_id as usize)
            .with_context(|| format!("NSO {nso_id:#06x} missing texture {image_id}"))?;
        let decoded = mhf_image::decode(&png)
            .with_context(|| format!("decode PNG {image_id} in NSO {nso_id:#06x}"))?;
        let mut cutout_px = 0usize;
        let mut soft_px = 0usize;
        for px in decoded.rgba.chunks_exact(4) {
            if px[3] < 250 {
                cutout_px += 1;
            }
            if px[3] >= 16 && px[3] <= 235 {
                soft_px += 1;
            }
        }
        let total_px = (decoded.width as usize * decoded.height as usize).max(1);
        let has_cutout = cutout_px > 0;
        // Keep anti-aliased foliage cards (<20% mid-alpha) on Z-buffered Cutout while
        // smoothly blending clouds/mist (>20% soft) and sparse scrolling water foam (>1% soft).
        let has_soft = soft_px * 5 > total_px;
        let has_soft_foam = soft_px * 100 > total_px;
        let max_mips = flipbook_grid.map_or(u32::MAX, |(cols, rows)| {
            flipbook_max_mips(decoded.width, decoded.height, cols, rows)
        });

        let slot = self.tex_paths.len();
        let path = format!("{}\\{}_t{slot:03}", self.prefix, self.tex_stem);
        self.assets.push(Asset {
            name: path.clone(),
            kind: TEXTURE,
            data: tex::rgba8_mip_limit(decoded.width, decoded.height, &decoded.rgba, max_mips)?,
        });
        self.tex_paths.push(path);
        let info = (slot, has_cutout, has_soft, has_soft_foam);
        self.decoded.insert((nso_id, image_id, flipbook_grid), info);
        Ok(info)
    }

    fn ensure_white_tex(&mut self) -> Result<(usize, bool, bool, bool)> {
        if let Some(slot) = self.white_slot {
            return Ok((slot, false, false, false));
        }
        let slot = self.tex_paths.len();
        let path = format!("{}\\{}_white", self.prefix, self.tex_stem);
        self.assets.push(Asset {
            name: path.clone(),
            kind: TEXTURE,
            data: tex::rgba8(4, 4, &[255u8; 64])?,
        });
        self.tex_paths.push(path);
        self.white_slot = Some(slot);
        Ok((slot, false, false, false))
    }
}

fn convert_stage_area_visuals(
    pac: &StagePac,
    map_id: u8,
    area_idx: u8,
    shift: [f32; 3],
    mrl_templates: &[&[u8]],
) -> Result<Vec<Asset>> {
    let prefix = format!("stage\\m{map_id:02}d\\m{map_id:02}a{area_idx:02}d");
    let stem = format!("m{map_id:02}a{area_idx:02}d");
    convert_nso_visual_subset(
        pac,
        area_idx,
        &prefix,
        &stem,
        &stem,
        shift,
        mrl_templates,
        |_, nso| !nso.has_chunk_type(13),
    )
}

fn convert_stage_area_destructibles(
    pac: &StagePac,
    map_id: u8,
    area_idx: u8,
    shift: [f32; 3],
    mrl_templates: &[&[u8]],
    sdl_template: &[u8],
    sync_start: u8,
) -> Result<(Vec<Asset>, Vec<KowareObjEntry>)> {
    let obstacles = extract_nso_destructible_obstacles(pac, shift)?;
    let prefix = format!("stage\\m{map_id:02}d\\m{map_id:02}a{area_idx:02}d");
    let mut assets = Vec::new();
    let mut entries = Vec::with_capacity(obstacles.len());
    for (idx, obs) in obstacles.iter().enumerate() {
        let k = obs.group_id;
        let model_stem = format!("m{map_id:02}a{area_idx:02}d-k{k:02}m01");
        let tex_stem = format!("m{map_id:02}a{area_idx:02}d-k{k:02}");
        // Author the breakable prop MOD in local coordinates around its XZ center so `uKowareModel`
        // places it at `mPos[0] = [cx, 0, cz]` and drops it to `[cx, -2000, cz]` on break.
        let local_shift = [shift[0] - obs.center_xz[0], shift[1], shift[2] - obs.center_xz[1]];
        let prop_assets = convert_nso_visual_subset(
            pac,
            area_idx,
            &prefix,
            &model_stem,
            &tex_stem,
            local_shift,
            mrl_templates,
            |nso_id, _| nso_id == obs.nso_id,
        )?;
        assets.extend(prop_assets);
        assets.push(Asset {
            name: format!("{prefix}\\sdl\\m{map_id:02}a{area_idx:02}d-k{k:02}"),
            kind: SCENE_DRAW_LIST,
            data: patch_koware_sdl_template(sdl_template, map_id, area_idx, obs)?,
        });
        entries.push(KowareObjEntry {
            area: area_idx,
            id: k as u8,
            sync_idx: sync_start + idx as u8,
            flag: 0,
            hp: 200,
        });
    }
    Ok((assets, entries))
}

#[allow(clippy::too_many_arguments)]
fn convert_nso_visual_subset<F>(
    pac: &StagePac,
    area_idx: u8,
    prefix: &str,
    model_stem: &str,
    tex_stem: &str,
    shift: [f32; 3],
    mrl_templates: &[&[u8]],
    include_nso: F,
) -> Result<Vec<Asset>>
where
    F: Fn(u32, &NsoArchive) -> bool,
{
    let bundle = pac
        .nso_bundle
        .as_ref()
        .with_context(|| format!("area {area_idx} has no Entry[31] NSO bundle"))?;

    let model_name = format!("{prefix}\\{model_stem}");

    let mut tex_cache = StageTexCache {
        prefix: prefix.to_string(),
        tex_stem: tex_stem.to_string(),
        assets: Vec::new(),
        tex_paths: Vec::new(),
        decoded: BTreeMap::new(),
        white_slot: None,
    };
    let mut mat_map: BTreeMap<MatKey, u32> = BTreeMap::new();
    let mut stage_mats: Vec<StageMaterial> = Vec::new();
    // (sort_tier, StageMeshGroup)
    let mut tiered_groups: Vec<(u8, StageMeshGroup)> = Vec::new();

    for (&nso_id, nso) in &bundle.nsos {
        if !include_nso(nso_id, nso) {
            continue;
        }
        let Some(fmod_bytes) = nso.fmod_bytes.as_deref() else {
            continue;
        };
        let fmod = Fmod::parse(fmod_bytes)
            .with_context(|| format!("parse FMOD in NSO {nso_id:#06x} of area {area_idx}"))?;
        let fmod_objs: Vec<&Object<'_>> = fmod.objects().collect();
        let fmod_mats: Vec<_> = fmod.materials().collect();
        let fmod_texs: Vec<_> = fmod.textures().collect();
        let placement = bundle.placement_for(nso_id);

        let subs = nso_sub_objects(nso, fmod_objs.len());

        let mut ground_decal_rank = 0u32;
        for (sub_idx, sub) in subs.iter().enumerate() {
            let is_crossed_flame_billboard = (sub.flags & 0x2) != 0
                && (sub.flags & 0x10001) == 0
                && sub.is_uv_flipbook()
                && !sub.has_transform_track();
            // Skip hidden/billboard/spline meshes and unplaced origin effect templates (`0x0004_c000`),
            // while converting static flipbook torch flame billboards into crossed X-quads.
            if sub.is_hidden()
                || (sub.is_billboard() && !is_crossed_flame_billboard)
                || sub.is_spline_animated()
                || (sub.flags & 0x0004_c000) != 0
            {
                continue;
            }
            // MHF-Z stores 6 weather/time-of-day sky systems in one NSO; evaluate Slot 1 (Daytime)
            // so sunset, night, storm, and grey fallback sky domes stay hidden (`alpha == 0`).
            let color_tint = nso
                .meta
                .as_ref()
                .map_or([255u8; 4], |m| m.color_for_sub_in_slot(sub_idx, 1));
            if color_tint[3] == 0 {
                continue;
            }
            let tint_f = color_tint.map(|c| c as f32 / 255.0);
            let Some(&obj) = fmod_objs.get(sub.mesh_index as usize) else {
                continue;
            };
            let Some(pos_block) = obj.positions() else {
                continue;
            };
            let Some(faces) = obj.faces() else {
                continue;
            };
            if pos_block.values.is_empty() || pos_block.values.len() > u16::MAX as usize {
                continue;
            }

            let rw = object_render_words(obj);
            let normals = obj.normals().map(|b| b.values.as_slice());
            let uvs = obj.uvs().map(|b| b.values.as_slice());
            let colors = obj.components.iter().find_map(|c| match c {
                Component::Colors(cb) => Some(cb.values.as_slice()),
                _ => None,
            });
            let mut mat_list = None;
            let mut mat_assign = None;
            for c in &obj.components {
                match c {
                    Component::MaterialList(v) => mat_list = Some(v.values.as_slice()),
                    Component::MaterialMap(v) => mat_assign = Some(v.values.as_slice()),
                    _ => {}
                }
            }
            let material_diffuse_rgba = if rw.color_source == 1 {
                mat_list
                    .and_then(|ml| ml.first().copied())
                    .and_then(|m_idx| fmod_mats.get(m_idx as usize))
                    .map(|m| m.diffuse_rgba())
                    .unwrap_or([1.0; 4])
            } else {
                [1.0; 4]
            };

            let (world_mat, normal_mat) = sub_object_transform(sub, placement, shift);
            let mut vertices = Vec::with_capacity(pos_block.values.len());
            let mut vert_faded = Vec::with_capacity(pos_block.values.len());
            let mut bmin = Vec3::splat(f32::INFINITY);
            let mut bmax = Vec3::splat(f32::NEG_INFINITY);
            let mut uv_min = Vec2::splat(f32::INFINITY);
            let mut uv_max = Vec2::splat(f32::NEG_INFINITY);
            let mut verts_have_alpha_fade = false;
            let mut opaque_verts = 0usize;
            for (vi, &p) in pos_block.values.iter().enumerate() {
                let wp = world_mat.transform_point3(Vec3::from_array(p));
                bmin = bmin.min(wp);
                bmax = bmax.max(wp);
                let wn = normals
                    .and_then(|ns| ns.get(vi))
                    .map(|&n| (normal_mat * Vec3::from_array(n)).normalize_or_zero())
                    .unwrap_or(Vec3::Y);
                let uv = uvs
                    .and_then(|us| us.get(vi))
                    .map(|&u| Vec2::from_array(u))
                    .unwrap_or(Vec2::ZERO);
                uv_min = uv_min.min(uv);
                uv_max = uv_max.max(uv);
                let raw_rgba = if rw.color_source == 1 {
                    material_diffuse_rgba
                } else {
                    colors
                        .and_then(|cs| cs.get(vi))
                        .map(|&c| [c[0] / 255.0, c[1] / 255.0, c[2] / 255.0, c[3] / 255.0])
                        .unwrap_or([1.0; 4])
                };
                let tinted = [
                    raw_rgba[0] * tint_f[0],
                    raw_rgba[1] * tint_f[1],
                    raw_rgba[2] * tint_f[2],
                    raw_rgba[3] * tint_f[3],
                ];
                let faded = tinted[3] < 245.0 / 255.0;
                if faded {
                    verts_have_alpha_fade = true;
                } else {
                    opaque_verts += 1;
                }
                vert_faded.push(faded);
                let color = StageVertex::encode_rgba(tinted);
                vertices.push(StageVertex {
                    position: wp,
                    normal: wn,
                    uv,
                    color,
                });
            }

            // Skip moving flipbook actors that rely on missing stage skeletal transforms (e.g. circling birds),
            // and keep static UV flipbooks (water caustics + crossed-quad torch flames).
            if sub.is_uv_flipbook() && sub.has_transform_track() {
                continue;
            }
            if is_crossed_flame_billboard
                && (rw.uv_matrix == 0 || resolve_flipbook(sub).is_none())
            {
                continue;
            }
            let orig_vcount = pos_block.values.len();
            if is_crossed_flame_billboard {
                ensure!(
                    orig_vcount * 2 <= u16::MAX as usize,
                    "crossed flame vertex count overflow"
                );
                vertices.reserve(orig_vcount);
                vert_faded.reserve(orig_vcount);
                for vi in 0..orig_vcount {
                    let p = pos_block.values[vi];
                    let rot_p = Vec3::new(p[2], p[1], -p[0]);
                    let wp = world_mat.transform_point3(rot_p);
                    bmin = bmin.min(wp);
                    bmax = bmax.max(wp);
                    let wn = normals
                        .and_then(|ns| ns.get(vi))
                        .map(|&n| {
                            (normal_mat * Vec3::new(n[2], n[1], -n[0])).normalize_or_zero()
                        })
                        .unwrap_or(Vec3::Y);
                    let src = &vertices[vi];
                    vertices.push(StageVertex {
                        position: wp,
                        normal: wn,
                        uv: src.uv,
                        color: src.color,
                    });
                    vert_faded.push(vert_faded[vi]);
                }
            }

            let max_span_xz = (bmax.x - bmin.x).max(bmax.z - bmin.z);
            let uv_span = if uvs.is_some() {
                (uv_max.x - uv_min.x).max(uv_max.y - uv_min.y)
            } else {
                0.0
            };
            let is_near_ground_or_prop = (bmax.y < 2000.0 && max_span_xz < 20000.0)
                || (bmin.y >= -120.0 && bmax.y <= 50.0);
            let is_base_sky_dome = !is_near_ground_or_prop
                && max_span_xz > 50000.0
                && !verts_have_alpha_fade
                && uv_span < 0.05;
            let is_water_scroll = (sub.flags & 0x0380) != 0;
            let uv_anim = if rw.uv_matrix != 0 {
                resolve_continuous_scroll(sub)
                    .or_else(|| resolve_flipbook(sub))
                    .unwrap_or(StageUvAnim::None)
            } else if let Some(uvs_slice) = uvs {
                resolve_cloud_dome_scroll(
                    sub,
                    nso.meta.as_ref(),
                    &pos_block.values,
                    uvs_slice,
                    faces,
                    is_near_ground_or_prop,
                    is_base_sky_dome,
                    rw,
                )
                .unwrap_or(StageUvAnim::None)
            } else {
                StageUvAnim::None
            };
            let flipbook_grid = match uv_anim {
                StageUvAnim::Flipbook {
                    grid_cols,
                    grid_rows,
                    ..
                } => Some((grid_cols, grid_rows)),
                _ => None,
            };

            let total_verts = vertices.len();
            // Split opaque base-floor strips onto Z-writing `tier = 0` only when a mesh is
            // predominantly opaque (>=85% `a=255` verts, e.g. `st461` `sub[39]` at 91.6%),
            // keeping coplanar translucent decal overlays (<85%) wholly in the blended pass.
            let is_predominantly_opaque_mesh =
                total_verts > 0 && opaque_verts * 100 >= total_verts * 85;
            let mut mat_has_alpha_fade: BTreeMap<u32, bool> = BTreeMap::new();
            let mut pre_ordinal = 0usize;
            for g in &faces.groups {
                let FaceGroup::Strips(sg) = g else {
                    bail!("unsupported FMOD face group in NSO {nso_id:#06x}");
                };
                for strip in &sg.strips {
                    let local_slot = mat_assign
                        .and_then(|a| a.get(pre_ordinal))
                        .copied()
                        .unwrap_or(0) as usize;
                    let fmod_mat = mat_list
                        .and_then(|ml| ml.get(local_slot))
                        .copied()
                        .unwrap_or(local_slot as u32);
                    pre_ordinal += 1;
                    if strip.indices.len() < 3 {
                        continue;
                    }
                    if strip
                        .indices
                        .iter()
                        .any(|&vi| vert_faded.get(vi as usize).copied().unwrap_or(false))
                    {
                        mat_has_alpha_fade.insert(fmod_mat, true);
                    }
                }
            }

            let mut opaque_strips: BTreeMap<u32, Vec<u16>> = BTreeMap::new();
            let mut opaque_unlit = false;
            let mut trans_strips: BTreeMap<u32, Vec<u16>> = BTreeMap::new();
            let mut trans_unlit = false;
            let mut ordinal = 0usize;

            for g in &faces.groups {
                let FaceGroup::Strips(sg) = g else {
                    bail!("unsupported FMOD face group in NSO {nso_id:#06x}");
                };
                for strip in &sg.strips {
                    let local_slot = mat_assign
                        .and_then(|a| a.get(ordinal))
                        .copied()
                        .unwrap_or(0) as usize;
                    let fmod_mat = mat_list
                        .and_then(|ml| ml.get(local_slot))
                        .copied()
                        .unwrap_or(local_slot as u32);
                    ordinal += 1;
                    if strip.indices.len() < 3 {
                        continue;
                    }

                    let (albedo_slot, has_cutout, has_soft, has_soft_foam) = match fmod_mats
                        .get(fmod_mat as usize)
                        .and_then(|m| m.diffuse_texture())
                    {
                        Some(tex_ref) => {
                            let image_id =
                                fmod_texs.get(tex_ref as usize).map_or(0, |t| t.image_id);
                            tex_cache.ensure_nso_tex(nso_id, nso, image_id, flipbook_grid)?
                        }
                        None => tex_cache.ensure_white_tex()?,
                    };

                    let strip_has_alpha_fade = if is_predominantly_opaque_mesh {
                        strip
                            .indices
                            .iter()
                            .any(|&vi| vert_faded.get(vi as usize).copied().unwrap_or(false))
                    } else {
                        mat_has_alpha_fade.get(&fmod_mat).copied().unwrap_or(false)
                    };

                    let (blend, unlit, two_sided, mut wrap_uv) = classify_blend_and_lighting(
                        sub,
                        rw,
                        has_cutout,
                        has_soft,
                        has_soft_foam,
                        strip_has_alpha_fade,
                        is_near_ground_or_prop,
                        is_base_sky_dome,
                        is_water_scroll,
                    );
                    wrap_uv = wrap_uv || matches!(uv_anim, StageUvAnim::Scroll { .. });
                    let is_trans_strip =
                        matches!(blend, StageBlendMode::AlphaBlend | StageBlendMode::Additive);

                    let mkey = MatKey {
                        nso_id,
                        fmod_mat,
                        blend,
                        unlit,
                        two_sided,
                        wrap_uv,
                        uv_anim,
                    };
                    let gu_mat_idx = if let Some(&idx) = mat_map.get(&mkey) {
                        idx
                    } else {
                        let idx = stage_mats.len() as u32;
                        stage_mats.push(StageMaterial {
                            name: format!("{tex_stem}_m{idx:03}"),
                            albedo: albedo_slot,
                            blend,
                            unlit,
                            two_sided,
                            wrap_uv,
                            uv_anim,
                        });
                        mat_map.insert(mkey, idx);
                        idx
                    };

                    let out = if is_trans_strip {
                        trans_unlit |= unlit;
                        trans_strips.entry(gu_mat_idx).or_default()
                    } else {
                        opaque_unlit |= unlit;
                        opaque_strips.entry(gu_mat_idx).or_default()
                    };
                    if !out.is_empty() {
                        out.push(u16::MAX);
                    }
                    if strip.reversed() {
                        out.push(u16::try_from(strip.indices[0])?);
                    }
                    for &idx in &strip.indices {
                        out.push(u16::try_from(idx)?);
                    }
                    if is_crossed_flame_billboard {
                        let v_offset = u16::try_from(orig_vcount)?;
                        out.push(u16::MAX);
                        if strip.reversed() {
                            out.push(u16::try_from(strip.indices[0])? + v_offset);
                        }
                        for &idx in &strip.indices {
                            out.push(u16::try_from(idx)? + v_offset);
                        }
                    }
                }
            }

            if !opaque_strips.is_empty() {
                let tier = if opaque_unlit { 1 } else { 0 };
                let verts = if trans_strips.is_empty() {
                    std::mem::take(&mut vertices)
                } else {
                    vertices.clone()
                };
                tiered_groups.push((
                    tier,
                    StageMeshGroup {
                        vertices: verts,
                        strips: opaque_strips,
                        transparent: false,
                    },
                ));
            }
            if !trans_strips.is_empty() {
                let is_ground_decal =
                    (!trans_unlit || (bmax.y - bmin.y) < 10.0) && bmin.y <= 50.0 && bmax.y <= 400.0;
                if is_ground_decal {
                    // Lift coplanar ground/water blend overlays slightly in authored order to prevent Z-fighting.
                    let y_bias = 0.5 + 0.35 * (ground_decal_rank as f32);
                    ground_decal_rank += 1;
                    for v in &mut vertices {
                        v.position.y += y_bias;
                    }
                }
                // Paint distant background/sky/valley transparent layers (`tier = 2`) BEFORE
                // playable-area ground decals and water (`tier = 3`) in back-to-front order.
                let tier = if is_near_ground_or_prop { 3 } else { 2 };
                tiered_groups.push((
                    tier,
                    StageMeshGroup {
                        vertices,
                        strips: trans_strips,
                        transparent: true,
                    },
                ));
            }
        }
    }

    ensure!(!tiered_groups.is_empty(), "area {area_idx} produced zero stage meshes");
    tiered_groups.sort_by_key(|(tier, _)| *tier);
    let groups: Vec<StageMeshGroup> = tiered_groups.into_iter().map(|(_, g)| g).collect();

    let mut tex_paths = tex_cache.tex_paths;
    let mut assets = tex_cache.assets;

    // Neutral flat specular texture for lit terrain shaders.
    let spec_slot = tex_paths.len();
    let spec_path = format!("{prefix}\\{tex_stem}_sp");
    assets.push(Asset {
        name: spec_path.clone(),
        kind: TEXTURE,
        data: tex::rgba8(4, 4, &[12u8, 12, 12, 255].repeat(16))?,
    });
    tex_paths.push(spec_path);

    let mrl_bytes = mrl::encode_stage(mrl_templates, &tex_paths, &stage_mats, Some(spec_slot))?;
    let mat_names: Vec<String> = stage_mats.iter().map(|m| m.name.clone()).collect();
    let mod_bytes = model::static_stage_colored(&groups, &mat_names)?;

    assets.push(Asset {
        name: model_name.clone(),
        kind: MATERIAL,
        data: mrl_bytes,
    });
    assets.push(Asset {
        name: model_name,
        kind: MODEL,
        data: mod_bytes,
    });
    Ok(assets)
}

fn build_ancient_ruins_sis(
    st460: &StagePac,
    st461: &StagePac,
) -> Result<(StageInfoSet, StageInfoSet)> {
    // Area 0 (`st460` Camp): all interactive cylinders snapped to open floor `Y = 0` (never elevated
    // chest lids at `Y = +183.25`) so MHGU's `sub_319278` vertical interval `[y - 150, y + 150)`
    // always includes hunters standing in front of the tent and boxes, with radii reaching comfortably
    // past chest wall collision boxes (`~117u` + hunter collision radius `~65u`):
    // - Tent interior (`w[136]`..`w[145]` = `raw X: 12359..12674`): `(12480, y=0, 9180)` -> `(1230, 0, -1820)`, `r=230`
    // - Blue Supply Box front (`sub[59]` East chest): `(12960, y=0, 10265)` -> `(1710, 0, -735)`, `r=280`
    // - Red Delivery Box front (`sub[59]` West chest): `(11845, y=0, 10260)` -> `(595, 0, -740)`, `r=280`
    // - West corridor exit curtain: 4 overlapping walk-in cylinders (`header = 0, r = 520, h = 800`)
    //   advanced `200u` in front of diagonal end wall `w[0]` (`(6968, 10840)..(7558, 13030)`) so the
    //   front trigger edge sits right at Torch Pair 2 (`~636u` from `w[0]`) instead of deep in the dead-end.
    let y_camp_spawn = snap_ground_y(&st460.ground_hits, 13500.0, 11350.0, "camp spawn")?;
    let y_bed = snap_floor_y(&st460.ground_hits, 12480.0, 9180.0, "camp bed")?;
    let y_supply = snap_floor_y(&st460.ground_hits, 12960.0, 10400.0, "supply box floor")?;
    let y_delivery = snap_floor_y(&st460.ground_hits, 11845.0, 10400.0, "delivery box floor")?;

    let exit_p0 = [6968.0f32, 10840.0f32];
    let exit_p1 = [7558.0f32, 13030.0f32];
    let exit_nx = 0.9657f32;
    let exit_nz = -0.2598f32;
    let mut area_moves = Vec::with_capacity(4);
    for u in [0.125f32, 0.375, 0.625, 0.875] {
        let px = exit_p0[0] + (exit_p1[0] - exit_p0[0]) * u;
        let pz = exit_p0[1] + (exit_p1[1] - exit_p0[1]) * u;
        let y_exit = snap_floor_y(
            &st460.ground_hits,
            px + 150.0 * exit_nx,
            pz + 150.0 * exit_nz,
            "camp corridor exit",
        )?;
        area_moves.push(SiAreaMove::new(
            1,
            shift_pos(
                [px + 200.0 * exit_nx, y_exit, pz + 200.0 * exit_nz],
                A00_SHIFT,
            ),
            520.0,
            800.0,
        ));
    }

    let camp_spawn_pos = shift_pos([13500.0, y_camp_spawn, 11350.0], A00_SHIFT);
    let camp_yaw: u16 = 0x9800; // Facing NW toward both chests, tent, and West corridor

    let sis_a00 = StageInfoSet {
        default_spawn: SiSpawn {
            pos: camp_spawn_pos,
            pad: 0,
            angle: camp_yaw,
        },
        acts: vec![
            SiActCylinder::new(
                ActKind::Bed,
                shift_pos([12480.0, y_bed, 9180.0], A00_SHIFT),
                0x0000,
                230.0,
                300.0,
            ),
            SiActCylinder::new(
                ActKind::SupplyBox,
                shift_pos([12960.0, y_supply, 10265.0], A00_SHIFT),
                0x0000,
                280.0,
                300.0,
            ),
            SiActCylinder::new(
                ActKind::DeliveryBox,
                shift_pos([11845.0, y_delivery, 10260.0], A00_SHIFT),
                0x0000,
                280.0,
                300.0,
            ),
        ],
        area_moves,
        area_appears: vec![
            SiAreaAppear::new(0xff, camp_spawn_pos, camp_yaw),
            SiAreaAppear::new(1, camp_spawn_pos, camp_yaw),
        ],
        sun_shades: Vec::new(),
    };

    // Area 1 (`st461` Arena): authored entry `(7980, y, 10525)` facing North (`-Z = 0x8000`).
    // One-way jump-in boss arena (zero `area_moves` triggers so combat never zones out).
    let y_arena_entry = snap_ground_y(&st461.ground_hits, 7980.0, 10525.0, "arena entry")?;
    let _ = snap_ground_y(&st461.ground_hits, 8044.0, 7800.0, "arena boss spawn")?;
    let arena_entry_pos = shift_pos([7980.0, y_arena_entry, 10525.0], A01_SHIFT);
    let arena_yaw: u16 = 0x8000; // Facing North (-Z) toward arena center (0, 0, 0)

    let sis_a01 = StageInfoSet {
        default_spawn: SiSpawn {
            pos: arena_entry_pos,
            pad: 0,
            angle: arena_yaw,
        },
        acts: Vec::new(),
        area_moves: Vec::new(),
        area_appears: vec![
            SiAreaAppear::new(0, arena_entry_pos, arena_yaw),
            SiAreaAppear::new(0xff, arena_entry_pos, arena_yaw),
        ],
        sun_shades: Vec::new(),
    };

    Ok((sis_a00, sis_a01))
}

const PLAYABLE_GRID_RES: usize = 512;
const PLAYABLE_GRID_HALF_SPAN: f32 = 10000.0;

struct PlayableGrid {
    mask: Vec<u8>,
}

impl PlayableGrid {
    fn contains_world(&self, wx: f32, wz: f32) -> bool {
        let gx = ((wx / PLAYABLE_GRID_HALF_SPAN) * 0.5 + 0.5) * (PLAYABLE_GRID_RES as f32);
        let gz = ((wz / PLAYABLE_GRID_HALF_SPAN) * 0.5 + 0.5) * (PLAYABLE_GRID_RES as f32);
        if gx < 0.0
            || gz < 0.0
            || gx >= PLAYABLE_GRID_RES as f32
            || gz >= PLAYABLE_GRID_RES as f32
        {
            return false;
        }
        self.mask[(gz as usize) * PLAYABLE_GRID_RES + (gx as usize)] != 0
    }

    fn world_bounds(&self) -> (f32, f32, f32, f32) {
        let cell_w = (2.0 * PLAYABLE_GRID_HALF_SPAN) / (PLAYABLE_GRID_RES as f32);
        let mut min_x = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut min_z = f32::INFINITY;
        let mut max_z = f32::NEG_INFINITY;
        for gy in 0..PLAYABLE_GRID_RES {
            for gx in 0..PLAYABLE_GRID_RES {
                if self.mask[gy * PLAYABLE_GRID_RES + gx] == 0 {
                    continue;
                }
                let wx = ((gx as f32 + 0.5) / (PLAYABLE_GRID_RES as f32) - 0.5)
                    * 2.0
                    * PLAYABLE_GRID_HALF_SPAN;
                let wz = ((gy as f32 + 0.5) / (PLAYABLE_GRID_RES as f32) - 0.5)
                    * 2.0
                    * PLAYABLE_GRID_HALF_SPAN;
                min_x = min_x.min(wx - 0.5 * cell_w);
                max_x = max_x.max(wx + 0.5 * cell_w);
                min_z = min_z.min(wz - 0.5 * cell_w);
                max_z = max_z.max(wz + 0.5 * cell_w);
            }
        }
        (min_x, max_x, min_z, max_z)
    }

    fn overlaps_ground_triangle(&self, v: &[[f32; 3]; 3]) -> bool {
        if v.iter().any(|p| p[1] < -500.0) {
            return false;
        }
        const G: isize = PLAYABLE_GRID_RES as isize;
        let samples = [
            v[0],
            v[1],
            v[2],
            [0.5 * (v[0][0] + v[1][0]), 0.0, 0.5 * (v[0][2] + v[1][2])],
            [0.5 * (v[1][0] + v[2][0]), 0.0, 0.5 * (v[1][2] + v[2][2])],
            [0.5 * (v[2][0] + v[0][0]), 0.0, 0.5 * (v[2][2] + v[0][2])],
            [
                (v[0][0] + v[1][0] + v[2][0]) / 3.0,
                0.0,
                (v[0][2] + v[1][2] + v[2][2]) / 3.0,
            ],
        ];
        samples.into_iter().any(|p| {
            let gx =
                (((p[0] / PLAYABLE_GRID_HALF_SPAN) * 0.5 + 0.5) * (PLAYABLE_GRID_RES as f32))
                    .floor() as isize;
            let gz =
                (((p[2] / PLAYABLE_GRID_HALF_SPAN) * 0.5 + 0.5) * (PLAYABLE_GRID_RES as f32))
                    .floor() as isize;
            for dz in -2isize..=2 {
                for dx in -2isize..=2 {
                    let nx = gx + dx;
                    let nz = gz + dz;
                    if (0..G).contains(&nx)
                        && (0..G).contains(&nz)
                        && self.mask[(nz as usize) * PLAYABLE_GRID_RES + (nx as usize)] != 0
                    {
                        return true;
                    }
                }
            }
            false
        })
    }
}

/// Isolate the true enclosed playable interior from MHF-Z's `20040x20040` outer ground plane
/// by rasterizing walkable floor triangles + waist-height wall barriers and BFS flood-filling
/// from `seed_xz` to trim out-of-bounds ground SBC triangles and measure playable bounds.
fn build_playable_floor_grid(
    walkable_tris: &[[[f32; 3]; 3]],
    wall_tris: &[[[f32; 3]; 3]],
    seed_xz: [f32; 2],
) -> Result<PlayableGrid> {
    const G: usize = PLAYABLE_GRID_RES;
    let to_grid = |wx: f32, wz: f32| -> (f32, f32) {
        (
            ((wx / PLAYABLE_GRID_HALF_SPAN) * 0.5 + 0.5) * (G as f32),
            ((wz / PLAYABLE_GRID_HALF_SPAN) * 0.5 + 0.5) * (G as f32),
        )
    };

    let mut walkable = vec![0u8; G * G];
    let mut floor_y = vec![f32::NEG_INFINITY; G * G];

    for tri in walkable_tris {
        let p0 = to_grid(tri[0][0], tri[0][2]);
        let p1 = to_grid(tri[1][0], tri[1][2]);
        let p2 = to_grid(tri[2][0], tri[2][2]);
        let min_x = p0.0.min(p1.0).min(p2.0).floor().max(0.0) as usize;
        let max_x = p0.0.max(p1.0).max(p2.0).ceil().min((G - 1) as f32) as usize;
        let min_y = p0.1.min(p1.1).min(p2.1).floor().max(0.0) as usize;
        let max_y = p0.1.max(p1.1).max(p2.1).ceil().min((G - 1) as f32) as usize;
        let denom = (p1.1 - p2.1) * (p0.0 - p2.0) + (p2.0 - p1.0) * (p0.1 - p2.1);
        if denom.abs() < 1e-4 {
            continue;
        }
        for gy in min_y..=max_y {
            for gx in min_x..=max_x {
                let fx = gx as f32 + 0.5;
                let fy = gy as f32 + 0.5;
                let w0 = ((p1.1 - p2.1) * (fx - p2.0) + (p2.0 - p1.0) * (fy - p2.1)) / denom;
                let w1 = ((p2.1 - p0.1) * (fx - p2.0) + (p0.0 - p2.0) * (fy - p2.1)) / denom;
                let w2 = 1.0 - w0 - w1;
                if w0 >= -0.03 && w1 >= -0.03 && w2 >= -0.03 {
                    let idx = gy * G + gx;
                    walkable[idx] = 1;
                    let y = w0 * tri[0][1] + w1 * tri[1][1] + w2 * tri[2][1];
                    floor_y[idx] = floor_y[idx].max(y);
                }
            }
        }
    }

    let local_floor = |cx: usize, cy: usize| -> Option<f32> {
        let mut best = f32::NEG_INFINITY;
        for dy in -2isize..=2 {
            for dx in -2isize..=2 {
                let nx = cx as isize + dx;
                let ny = cy as isize + dy;
                if nx >= 0 && ny >= 0 && nx < G as isize && ny < G as isize {
                    let fy = floor_y[(ny as usize) * G + (nx as usize)];
                    if fy.is_finite() {
                        best = best.max(fy);
                    }
                }
            }
        }
        best.is_finite().then_some(best)
    };

    let mut blocked = vec![0u8; G * G];
    let mut mark_wall_seg = |a: [f32; 3], b: [f32; 3], tri_min_y: f32, tri_max_y: f32| {
        let ga = to_grid(a[0], a[2]);
        let gb = to_grid(b[0], b[2]);
        let steps = ((ga.0 - gb.0).hypot(ga.1 - gb.1).ceil() as usize * 2).max(1);
        for s in 0..=steps {
            let t = (s as f32) / (steps as f32);
            let gx = (ga.0 + (gb.0 - ga.0) * t).floor() as isize;
            let gy = (ga.1 + (gb.1 - ga.1) * t).floor() as isize;
            if gx < 0 || gy < 0 || gx >= G as isize || gy >= G as isize {
                continue;
            }
            let Some(fy) = local_floor(gx as usize, gy as usize) else {
                continue;
            };
            // Only walls spanning hunter waist/chest height above the local floor block movement;
            // high arches, tent roofs, and tiny floor curbs remain passable.
            if tri_min_y <= fy + 140.0 && tri_max_y >= fy + 45.0 {
                for dy in -1isize..=1 {
                    for dx in -1isize..=1 {
                        let nx = gx + dx;
                        let ny = gy + dy;
                        if nx >= 0 && ny >= 0 && nx < G as isize && ny < G as isize {
                            blocked[(ny as usize) * G + (nx as usize)] = 1;
                        }
                    }
                }
            }
        }
    };

    for tri in wall_tris {
        let tri_min_y = tri[0][1].min(tri[1][1]).min(tri[2][1]);
        let tri_max_y = tri[0][1].max(tri[1][1]).max(tri[2][1]);
        mark_wall_seg(tri[0], tri[1], tri_min_y, tri_max_y);
        mark_wall_seg(tri[1], tri[2], tri_min_y, tri_max_y);
        mark_wall_seg(tri[2], tri[0], tri_min_y, tri_max_y);
    }

    let (sx_f, sy_f) = to_grid(seed_xz[0], seed_xz[1]);
    let sx0 = (sx_f.floor() as isize).clamp(0, (G - 1) as isize);
    let sy0 = (sy_f.floor() as isize).clamp(0, (G - 1) as isize);
    let mut visited = vec![0u8; G * G];
    let mut queue = VecDeque::new();
    for r in 0isize..=6 {
        for dy in -r..=r {
            for dx in -r..=r {
                let nx = sx0 + dx;
                let ny = sy0 + dy;
                if nx >= 0 && ny >= 0 && nx < G as isize && ny < G as isize {
                    let idx = (ny as usize) * G + (nx as usize);
                    if walkable[idx] != 0 && blocked[idx] == 0 && visited[idx] == 0 {
                        visited[idx] = 1;
                        queue.push_back((nx as usize, ny as usize));
                    }
                }
            }
        }
        if !queue.is_empty() {
            break;
        }
    }
    ensure!(!queue.is_empty(), "minimap flood-fill seed {seed_xz:?} found no walkable cell");

    while let Some((cx, cy)) = queue.pop_front() {
        for (dx, dy) in [(-1isize, 0isize), (1, 0), (0, -1), (0, 1)] {
            let nx = cx as isize + dx;
            let ny = cy as isize + dy;
            if nx < 0 || ny < 0 || nx >= G as isize || ny >= G as isize {
                continue;
            }
            let nidx = (ny as usize) * G + (nx as usize);
            if visited[nidx] == 0 && walkable[nidx] != 0 && blocked[nidx] == 0 {
                visited[nidx] = 1;
                queue.push_back((nx as usize, ny as usize));
            }
        }
    }

    // Dilate 1 cell onto the inner face of the 3x3 wall brush so walls align flush with player stops.
    let mut mask = visited.clone();
    for y in 1..G - 1 {
        for x in 1..G - 1 {
            let idx = y * G + x;
            if visited[idx] != 0 {
                for (dx, dy) in [(-1isize, 0isize), (1, 0), (0, -1), (0, 1)] {
                    let nidx = ((y as isize + dy) as usize) * G + ((x as isize + dx) as usize);
                    if walkable[nidx] != 0 {
                        mask[nidx] = 1;
                    }
                }
            }
        }
    }

    let filled_cells: usize = mask.iter().map(|&b| usize::from(b != 0)).sum();
    ensure!(
        filled_cells > 200,
        "minimap flood-fill produced too few playable cells ({filled_cells})"
    );
    Ok(PlayableGrid { mask })
}

/// Source pixel bounding boxes inside MHF-Z `dat/map.txb[58]` (Ancient Ruins `256x256`).
#[derive(Clone, Copy, Debug)]
struct PixelBounds {
    min_x: f32,
    max_x: f32,
    min_y: f32,
    max_y: f32,
}

impl PixelBounds {
    fn width(self) -> f32 {
        (self.max_x - self.min_x).max(1.0)
    }
    fn height(self) -> f32 {
        (self.max_y - self.min_y).max(1.0)
    }
    fn center(self) -> (f32, f32) {
        (0.5 * (self.min_x + self.max_x), 0.5 * (self.min_y + self.max_y))
    }
}

fn extract_ancient_ruins_map_regions(
    img: &mhf_image::Image,
) -> Result<(PixelBounds, PixelBounds)> {
    ensure!(
        img.width == 256 && img.height == 256,
        "expected 256x256 Ancient Ruins map.txb texture, got {}x{}",
        img.width,
        img.height
    );
    let mut a1_min_x = u32::MAX;
    let mut a1_max_x = 0u32;
    let mut a1_min_y = u32::MAX;
    let mut a1_max_y = 0u32;
    let mut a0_min_x = u32::MAX;
    let mut a0_max_x = 0u32;
    let mut a0_min_y = u32::MAX;
    let mut a0_max_y = 0u32;

    for y in 0..img.height {
        for x in 0..img.width {
            let i = ((y * img.width + x) * 4) as usize;
            let [r, g, b, a] = [img.rgba[i], img.rgba[i + 1], img.rgba[i + 2], img.rgba[i + 3]];
            if a <= 128 {
                continue;
            }
            // Area 1 main circular arena (green island in upper-left, above south corridor at y >= 114)
            if x <= 140 && y < 114 && g > r.saturating_add(25) && g > b.saturating_add(25) {
                a1_min_x = a1_min_x.min(x);
                a1_max_x = a1_max_x.max(x);
                a1_min_y = a1_min_y.min(y);
                a1_max_y = a1_max_y.max(y);
            }
            // Area 0 camp polygon (grey textured region in lower-right)
            if x >= 123 && y >= 170 && r > 70 && g > 70 && b > 60 {
                a0_min_x = a0_min_x.min(x);
                a0_max_x = a0_max_x.max(x);
                a0_min_y = a0_min_y.min(y);
                a0_max_y = a0_max_y.max(y);
            }
        }
    }
    ensure!(
        a1_min_x <= a1_max_x && a0_min_x <= a0_max_x,
        "failed to locate Area 0 and Area 1 islands inside MHF-Z map.txb[58]"
    );
    Ok((
        PixelBounds {
            min_x: a0_min_x as f32,
            max_x: a0_max_x as f32 + 1.0,
            min_y: a0_min_y as f32,
            max_y: a0_max_y as f32 + 1.0,
        },
        PixelBounds {
            min_x: a1_min_x as f32,
            max_x: a1_max_x as f32 + 1.0,
            min_y: a1_min_y as f32,
            max_y: a1_max_y as f32 + 1.0,
        },
    ))
}

fn sample_premultiplied_rgba_cropped(
    img: &mhf_image::Image,
    sx: f32,
    sy: f32,
    crop: Option<PixelBounds>,
) -> [f32; 4] {
    let px = sx.floor() as isize;
    let py = sy.floor() as isize;
    let fx = sx - px as f32;
    let fy = sy - py as f32;
    let fetch = |x: isize, y: isize| -> [f32; 4] {
        if x < 0 || y < 0 || x >= img.width as isize || y >= img.height as isize {
            return [0.0; 4];
        }
        if let Some(c) = crop {
            let xf = x as f32 + 0.5;
            let yf = y as f32 + 0.5;
            if xf < c.min_x || xf >= c.max_x || yf < c.min_y || yf >= c.max_y {
                return [0.0; 4];
            }
        }
        let i = ((y as usize) * (img.width as usize) + (x as usize)) * 4;
        let a = img.rgba[i + 3] as f32 / 255.0;
        [
            (img.rgba[i] as f32 / 255.0) * a,
            (img.rgba[i + 1] as f32 / 255.0) * a,
            (img.rgba[i + 2] as f32 / 255.0) * a,
            a,
        ]
    };
    let c00 = fetch(px, py);
    let c10 = fetch(px + 1, py);
    let c01 = fetch(px, py + 1);
    let c11 = fetch(px + 1, py + 1);
    let mut out = [0.0f32; 4];
    for k in 0..4 {
        let top = c00[k] * (1.0 - fx) + c10[k] * fx;
        let bot = c01[k] * (1.0 - fx) + c11[k] * fx;
        out[k] = top * (1.0 - fy) + bot * fy;
    }
    out
}

/// Resample MHF-Z's authored minimap texture (`map.txb`) onto a `256x256` RGBA8 target buffer
/// with premultiplied-alpha filtering (3x3 supersampling) so thin 1px dark outlines stay crisp
/// without black edge fringes.
fn resample_minimap_from_source(
    img: &mhf_image::Image,
    src_crop: Option<PixelBounds>,
    src_origin: (f32, f32),
    src_step_per_dst_px: (f32, f32),
    dst_origin: (f32, f32),
) -> Vec<u8> {
    const W: usize = 256;
    const H: usize = 256;
    let mut out = vec![0u8; W * H * 4];
    let sub_offs = [-0.25f32, 0.0, 0.25];
    for py in 0..H {
        for px in 0..W {
            let mut acc = [0.0f32; 4];
            for sy_off in sub_offs {
                for sx_off in sub_offs {
                    let dx = (px as f32 + 0.5 + sx_off) - dst_origin.0;
                    let dy = (py as f32 + 0.5 + sy_off) - dst_origin.1;
                    let sx = src_origin.0 + dx * src_step_per_dst_px.0 - 0.5;
                    let sy = src_origin.1 + dy * src_step_per_dst_px.1 - 0.5;
                    let s = sample_premultiplied_rgba_cropped(img, sx, sy, src_crop);
                    for k in 0..4 {
                        acc[k] += s[k];
                    }
                }
            }
            let inv = 1.0 / 9.0;
            let a = (acc[3] * inv).clamp(0.0, 1.0);
            let idx = (py * W + px) * 4;
            if a <= 1e-4 {
                continue;
            }
            out[idx] = ((acc[0] * inv / a).clamp(0.0, 1.0) * 255.0).round() as u8;
            out[idx + 1] = ((acc[1] * inv / a).clamp(0.0, 1.0) * 255.0).round() as u8;
            out[idx + 2] = ((acc[2] * inv / a).clamp(0.0, 1.0) * 255.0).round() as u8;
            out[idx + 3] = (a * 255.0).round() as u8;
        }
    }
    out
}

/// Paint a 1px dark-outlined square marker onto a `256x256` RGBA8 minimap texture at the exact
/// projected pixel for `world_xz`.
fn draw_minimap_marker(
    rgba: &mut [u8],
    center_px: (f32, f32),
    px_per_unit: f32,
    world_xz: (f32, f32),
    half_size: isize,
    fill: [u8; 4],
) {
    const W: isize = 256;
    let cx = (center_px.0 + world_xz.0 * px_per_unit).round() as isize;
    let cy = (center_px.1 + world_xz.1 * px_per_unit).round() as isize;
    let outline = [36u8, 28, 22, 255];
    for dy in -(half_size + 1)..=(half_size + 1) {
        for dx in -(half_size + 1)..=(half_size + 1) {
            let px = cx + dx;
            let py = cy + dy;
            if !(0..W).contains(&px) || !(0..W).contains(&py) {
                continue;
            }
            let is_inner = dx.abs() <= half_size && dy.abs() <= half_size;
            let color = if is_inner { fill } else { outline };
            let idx = ((py as usize) * (W as usize) + (px as usize)) * 4;
            rgba[idx..idx + 4].copy_from_slice(&color);
        }
    }
}

/// Zero out Sanctuary's baked pale-yellow highlight oval (`area01` in `map16dn.gui`, `Tex_area01` in
/// `m16a00dn.gui`) in the MT Framework `.gui` `v0x22715` `Vec4` pool (`[Size, VertexColor]`).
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

    let mut matches = 0usize;
    let mut off = p_vec;
    while off + 32 <= sbase {
        if gui[off..off + 32] == pattern {
            // Zero `Size` (`0..16`) and `VertexColor` alpha (`28..32`) so the Sanctuary oval never draws.
            gui[off..off + 16].fill(0);
            gui[off + 28..off + 32].copy_from_slice(&0.0f32.to_le_bytes());
            matches += 1;
        }
        off += 16;
    }
    ensure!(
        matches == 1,
        "expected exactly 1 Sanctuary highlight oval {expected_size:?} in GUI vec pool, found {matches}"
    );
    Ok(())
}

fn rename_stage_path(s: &str, map_id: u8) -> String {
    let m_tag = format!("m{map_id:02}");
    let map_tag = format!("map{map_id:02}");
    let map_u_tag = format!("map_{map_id:02}");
    let ase_tag = format!("ase{map_id:02}");
    s.replace("map_16", &map_u_tag)
        .replace("map16", &map_tag)
        .replace("m16", &m_tag)
        .replace("ase16", &ase_tag)
}

fn read_arc(path: &Path) -> Result<Vec<Asset>> {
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

fn write_arc(path: &Path, assets: &[Asset]) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, arc::encode(assets)?)?;
    Ok(())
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

    // Load retail stage MRL templates providing both lit `MaterialStd` (`0x5fb0ebe4`, opaque + cutout)
    // and unlit `MaterialConstant` (`0x23823d1b`) permutations for `IANonSkinBC`.
    let m16_a00_arc = read_arc(&native.join("arc/stage/m16d/a00.arc"))?;
    let m02_a00_arc = read_arc(&native.join("arc/stage/m02d/a00.arc"))?;
    let m16_mrl = m16_a00_arc
        .iter()
        .find(|a| a.kind == MATERIAL && a.name.ends_with("m16a00d"))
        .context("missing m16a00d MRL in m16d/a00.arc")?
        .data
        .clone();
    let m02_mrl = m02_a00_arc
        .iter()
        .find(|a| a.kind == MATERIAL && a.name.ends_with("m02a00d"))
        .context("missing m02a00d MRL in m02d/a00.arc")?
        .data
        .clone();
    let mrl_templates: [&[u8]; 2] = [&m16_mrl, &m02_mrl];

    // Parse MHF-Z Ancient Ruins camp (`st460`) and boss arena (`st461`) via typed `StagePac`.
    let st460 = StagePac::parse(
        fs::read(args.dat.join("stage/st460.pac")).context("read stage/st460.pac")?,
    )
    .context("parse stage/st460.pac")?;
    let st461 = StagePac::parse(
        fs::read(args.dat.join("stage/st461.pac")).context("read stage/st461.pac")?,
    )
    .context("parse stage/st461.pac")?;

    let (sis_a00, sis_a01) = build_ancient_ruins_sis(&st460, &st461)?;
    let (col_a00, camp_grid) = build_area_collisions(
        &st460,
        A00_SHIFT,
        [sis_a00.default_spawn.pos[0], sis_a00.default_spawn.pos[2]],
    )?;
    let (col_a01, arena_grid) = build_area_collisions(&st461, A01_SHIFT, [0.0, 0.0])?;

    let mut vis_a00 = convert_stage_area_visuals(&st460, map_id, 0, A00_SHIFT, &mrl_templates)?;
    let mut vis_a01 = convert_stage_area_visuals(&st461, map_id, 1, A01_SHIFT, &mrl_templates)?;

    let m_tag = format!("m{map_id:02}");
    let map_tag = format!("map{map_id:02}");
    let map_u_tag = format!("map_{map_id:02}");

    // 1. Emit `arc/stage/m{id}d/a00.arc` and `a01.arc` with daylight lighting SDL (`-f`) and area SE.
    for (area_idx, vis) in [(0u8, &mut vis_a00), (1u8, &mut vis_a01)] {
        let mut out_assets = std::mem::take(vis);
        let light_arc = native.join(format!("arc/stage/m02d/a{area_idx:02}.arc"));
        for mut a in read_arc(&light_arc)? {
            if a.kind == SCENE_DRAW_LIST && a.name.ends_with("-f") {
                a.name = a.name.replace("m02", &m_tag);
                a.data = retarget_fixed_ascii(a.data, &[("m02", &m_tag)])?;
                out_assets.push(a);
            }
        }
        let sound_arc = native.join(format!("arc/stage/m16d/a{area_idx:02}.arc"));
        for mut a in read_arc(&sound_arc)? {
            if a.name.starts_with("sound\\") {
                a.name = rename_stage_path(&a.name, map_id);
                if matches!(a.kind, 0x15d7_82fb | 0x1bcc_4966 | 0x2543_b93e) {
                    a.data = retarget_fixed_ascii(a.data, &[("m16", &m_tag)])?;
                }
                out_assets.push(a);
            }
        }
        write_arc(
            &args.output.join(format!("arc/stage/m{map_id:02}d/a{area_idx:02}.arc")),
            &out_assets,
        )?;
    }

    // 2. Emit `arc/stage/m{id}d/m{id}d.arc` (retargeting `m{id}d-item` MRL textures + BGM/SDL,
    //    replacing Sanctuary's `-k01`/`-rock` with converted MHF-Z `chunk 13` destructible props).
    let mut koware_entries: Vec<KowareObjEntry> = Vec::new();
    {
        let base_assets = read_arc(&native.join("arc/stage/m16d/m16d.arc"))?;
        let koware_sdl_template = base_assets
            .iter()
            .find(|a| a.kind == SCENE_DRAW_LIST && a.name.ends_with("m16a01d-k01"))
            .map(|a| a.data.clone())
            .context("m16d.arc missing m16a01d-k01 SDL template")?;

        let mut out_assets = Vec::with_capacity(base_assets.len() + 64);
        for mut a in base_assets {
            if a.name.contains("-k01") || a.name.contains("-rock") {
                continue;
            }
            a.name = rename_stage_path(&a.name, map_id);
            if matches!(a.kind, MATERIAL | SCENE_DRAW_LIST | 0x167d_bbff) {
                a.data = retarget_fixed_ascii(a.data, &[("m16", &m_tag)])?;
            }
            out_assets.push(a);
        }

        for (area_idx, pac, shift) in [(0u8, &st460, A00_SHIFT), (1u8, &st461, A01_SHIFT)] {
            let sync_start = koware_entries.len() as u8;
            let (prop_assets, entries) = convert_stage_area_destructibles(
                pac,
                map_id,
                area_idx,
                shift,
                &mrl_templates,
                &koware_sdl_template,
                sync_start,
            )?;
            out_assets.extend(prop_assets);
            koware_entries.extend(entries);
        }

        write_arc(
            &args.output.join(format!("arc/stage/m{map_id:02}d/m{map_id:02}d.arc")),
            &out_assets,
        )?;
    }

    // 3. Copy stage BGM stream files so `bgm_m{id}d` resolves cleanly.
    let bgm_src = native.join("sound/bgm/map/m16d/wav");
    if bgm_src.is_dir() {
        let bgm_dst = args.output.join(format!("sound/bgm/map/m{map_id:02}d/wav"));
        fs::create_dir_all(&bgm_dst)?;
        for entry in fs::read_dir(&bgm_src)? {
            let entry = entry?;
            let fname = entry.file_name().to_string_lossy().replace("m16", &m_tag);
            fs::copy(entry.path(), bgm_dst.join(fname))?;
        }
    }

    // 4. Decode MHF-Z's authored Ancient Ruins minimap (`dat/map.txb[58]`) and align its Camp &
    //    Arena islands with `camp_grid` / `arena_grid` world bounds to compute exact `rAreaInfo` offsets.
    ensure!(
        !camp_grid.contains_world(-9000.0, -9000.0)
            && !arena_grid.contains_world(-9000.0, -9000.0),
        "floor flood-fill leaked into outer 20040x20040 boundary"
    );
    let map_txb_bytes = fs::read(args.dat.join("map.txb")).context("read dat/map.txb")?;
    let map_png = read_map_txb_png(&map_txb_bytes, ANCIENT_RUINS_MAP_TXB_INDEX)
        .context("extract Ancient Ruins map.txb[58]")?;
    let map_src = mhf_image::decode(&map_png).context("decode Ancient Ruins map.txb[58] PNG")?;
    let (a0_src, a1_src) = extract_ancient_ruins_map_regions(&map_src)?;
    let a0_wb = camp_grid.world_bounds();
    let a1_wb = arena_grid.world_bounds();
    let a0_world_w = (a0_wb.1 - a0_wb.0).max(1.0);
    let a0_world_h = (a0_wb.3 - a0_wb.2).max(1.0);
    let a1_world_w = (a1_wb.1 - a1_wb.0).max(1.0);
    let a1_world_h = (a1_wb.3 - a1_wb.2).max(1.0);
    let a0_world_c = (0.5 * (a0_wb.0 + a0_wb.1), 0.5 * (a0_wb.2 + a0_wb.3));
    let a1_world_c = (0.5 * (a1_wb.0 + a1_wb.1), 0.5 * (a1_wb.2 + a1_wb.3));

    let src_scale = 0.25
        * (a1_src.width() / a1_world_w
            + a1_src.height() / a1_world_h
            + a0_src.width() / a0_world_w
            + a0_src.height() / a0_world_h);
    let overview_ratio = OVERVIEW_PX_PER_UNIT / src_scale;
    let a0_src_c = a0_src.center();
    let a1_src_c = a1_src.center();
    let mid_src = (0.5 * (a1_src_c.0 + a0_src_c.0), 0.5 * (a1_src_c.1 + a0_src_c.1));

    let a00_overview_offset = (
        ((a0_src_c.0 - mid_src.0) * overview_ratio / OVERVIEW_PX_PER_UNIT - a0_world_c.0).round()
            as i32,
        ((a0_src_c.1 - mid_src.1) * overview_ratio / OVERVIEW_PX_PER_UNIT - a0_world_c.1).round()
            as i32,
    );
    let a01_overview_offset = (
        ((a1_src_c.0 - mid_src.0) * overview_ratio / OVERVIEW_PX_PER_UNIT - a1_world_c.0).round()
            as i32,
        ((a1_src_c.1 - mid_src.1) * overview_ratio / OVERVIEW_PX_PER_UNIT - a1_world_c.1).round()
            as i32,
    );

    // 5. Emit `loc/arc/stage/map_com/m{id}.arc` with typed SBCs, SIS, rAreaInfo, rSetItemData,
    //    RPP, WAY, IPL, IPS, and zero Sanctuary camera-rail or breakable-rock leaks.
    {
        let camp_spawn = sis_a00.default_spawn.pos;
        let arena_entry = sis_a01.default_spawn.pos;
        let area_info = AreaInfo {
            areas: vec![
                AreaRecord {
                    map_offset_x: a00_overview_offset.0,
                    map_offset_z: a00_overview_offset.1,
                    map_scale: MINIMAP_HALF_SPAN,
                    extra_0a: 0,
                    temp_flag: 0,
                    cart_pos: [
                        camp_spawn[0].round() as i16,
                        camp_spawn[1].round() as i16,
                        camp_spawn[2].round() as i16,
                    ],
                    cart_flags: 0x00fa,
                },
                AreaRecord {
                    map_offset_x: a01_overview_offset.0,
                    map_offset_z: a01_overview_offset.1,
                    map_scale: MINIMAP_HALF_SPAN,
                    extra_0a: 0,
                    temp_flag: 0,
                    cart_pos: [
                        arena_entry[0].round() as i16,
                        arena_entry[1].round() as i16,
                        arena_entry[2].round() as i16,
                    ],
                    cart_flags: 0x0140,
                },
            ],
        };
        let set_item_data = SetItemData::camp_and_arenas(2, false);

        let base_assets = read_arc(&native.join("loc/arc/stage/map_com/m16.arc"))?;
        let mut out_assets = Vec::with_capacity(base_assets.len());
        for mut a in base_assets {
            // Omit Sanctuary camp camera rail (`0x6b41a2f9`) and replace `0x02dd067f` below.
            if matches!(a.kind, 0x02dd_067f | 0x6b41_a2f9) {
                continue;
            }
            let new_path = rename_stage_path(&a.name, map_id);
            let is_a00 = new_path.contains(&format!("m{map_id:02}a00"));
            match a.kind {
                0x51fc_779f => {
                    let c = if is_a00 { &col_a00 } else { &col_a01 };
                    a.data = if new_path.ends_with("-a-g00") {
                        c.ground_sbc.clone()
                    } else if new_path.ends_with("-a-w00") {
                        c.wall_sbc.clone()
                    } else if new_path.ends_with("-a-g00-shell") {
                        c.shell_ground_sbc.clone()
                    } else if new_path.ends_with("-a-w00-shell") {
                        c.shell_wall_sbc.clone()
                    } else if new_path.ends_with("-a-cam") {
                        c.cam_sbc.clone()
                    } else {
                        bail!("unexpected stage SBC entry {new_path}");
                    };
                }
                STAGE_INFO_SET => {
                    a.data = if is_a00 {
                        sis_a00.to_bytes()
                    } else {
                        sis_a01.to_bytes()
                    };
                }
                AREA_INFO => {
                    a.data = area_info.to_bytes();
                }
                SET_ITEM_DATA => {
                    a.data = set_item_data.to_bytes();
                }
                POINT_POS => {
                    a.data = empty_point_pos();
                }
                WAY_POINT => {
                    a.data = empty_way_point();
                }
                ITEM_POP_LIST => {
                    a.data = empty_item_pop_list();
                }
                ITEM_POP_SET => {
                    a.data = empty_item_pop_set(2);
                }
                0x5a52_5c16 => {
                    // Replace Sanctuary particle emitters (`m16_000` / `m16_100`) with empty PEL headers.
                    a.data = EMPTY_PEL.to_vec();
                }
                _ => {}
            }
            a.name = new_path;
            out_assets.push(a);
        }
        if !koware_entries.is_empty() {
            out_assets.push(Asset {
                name: format!("table\\stage\\kowareObjData\\m{map_id:02}d"),
                kind: 0x02dd_067f,
                data: encode_koware_obj_data(&koware_entries),
            });
        }
        write_arc(
            &args.output.join(format!("loc/arc/stage/map_com/m{map_id:02}.arc")),
            &out_assets,
        )?;
    }

    // 6. Resample MHF-Z's original `map.txb[58]` minimap (matching `CF0[16]` & `DEC[16]`) and emit
    //    localized `map_com` + `mapUI` ARCs for all 7 languages with Sanctuary's yellow oval hidden.
    let a0_crop = PixelBounds {
        min_x: 122.0,
        max_x: 235.0,
        min_y: 166.0,
        max_y: 235.0,
    };
    let a1_crop = PixelBounds {
        min_x: 8.0,
        max_x: 145.0,
        min_y: 6.0,
        max_y: 128.0,
    };
    let mut camp_rgba = resample_minimap_from_source(
        &map_src,
        Some(a0_crop),
        a0_src_c,
        (
            (a0_src.width() / a0_world_w) / A00_DETAIL_PX_PER_UNIT,
            (a0_src.height() / a0_world_h) / A00_DETAIL_PX_PER_UNIT,
        ),
        (
            A00_DETAIL_CENTER_PX.0 + a0_world_c.0 * A00_DETAIL_PX_PER_UNIT,
            A00_DETAIL_CENTER_PX.1 + a0_world_c.1 * A00_DETAIL_PX_PER_UNIT,
        ),
    );
    draw_minimap_marker(
        &mut camp_rgba,
        A00_DETAIL_CENTER_PX,
        A00_DETAIL_PX_PER_UNIT,
        (sis_a00.acts[0].pos[0], sis_a00.acts[0].pos[2]),
        3,
        [246, 242, 232, 255],
    );
    draw_minimap_marker(
        &mut camp_rgba,
        A00_DETAIL_CENTER_PX,
        A00_DETAIL_PX_PER_UNIT,
        (sis_a00.acts[1].pos[0], sis_a00.acts[1].pos[2]),
        3,
        [74, 168, 244, 255],
    );
    draw_minimap_marker(
        &mut camp_rgba,
        A00_DETAIL_CENTER_PX,
        A00_DETAIL_PX_PER_UNIT,
        (sis_a00.acts[2].pos[0], sis_a00.acts[2].pos[2]),
        3,
        [224, 78, 72, 255],
    );
    let arena_rgba = resample_minimap_from_source(
        &map_src,
        Some(a1_crop),
        a1_src_c,
        (
            (a1_src.width() / a1_world_w) / A01_DETAIL_PX_PER_UNIT,
            (a1_src.height() / a1_world_h) / A01_DETAIL_PX_PER_UNIT,
        ),
        (
            A01_DETAIL_CENTER_PX.0 + a1_world_c.0 * A01_DETAIL_PX_PER_UNIT,
            A01_DETAIL_CENTER_PX.1 + a1_world_c.1 * A01_DETAIL_PX_PER_UNIT,
        ),
    );
    let overview_rgba = resample_minimap_from_source(
        &map_src,
        None,
        mid_src,
        (1.0 / overview_ratio, 1.0 / overview_ratio),
        OVERVIEW_CENTER_PX,
    );
    let camp_map_tex = tex::rgba8_unmipped(256, 256, &camp_rgba)?;
    let arena_map_tex = tex::rgba8_unmipped(256, 256, &arena_rgba)?;
    let overview_map_tex = tex::rgba8_unmipped(256, 256, &overview_rgba)?;

    for lang in LANGUAGES {
        let map_com_src = native.join(format!("{lang}/arc/stage/map_com/m16_{lang}.arc"));
        if map_com_src.exists() {
            let mut assets = read_arc(&map_com_src)?;
            for a in &mut assets {
                if a.kind == TEXTURE && a.name.contains("HD_map_16dn_BM_NOMIP") {
                    a.data = overview_map_tex.clone();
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
                a.name = rename_stage_path(&a.name, map_id);
            }
            write_arc(
                &args.output.join(format!("{lang}/arc/stage/map_com/m{map_id:02}_{lang}.arc")),
                &assets,
            )?;
        }

        // Use `a00_ui` as the clean area-minimap GUI base for both Area 0 and Area 1
        // so Sanctuary's `HD_gmk_m16_BM_NOMIP` breakable-rock icon never appears in Area 1.
        let clean_area_ui_src = native.join(format!("{lang}/arc/stage/mapUI/m16d/a00_ui_{lang}.arc"));
        if clean_area_ui_src.exists() {
            let template_assets = read_arc(&clean_area_ui_src)?;
            for (area_idx, area_tex) in [(0u8, &camp_map_tex), (1u8, &arena_map_tex)] {
                let target_area_tag = format!("m{map_id:02}a{area_idx:02}dn");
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
                write_arc(
                    &args.output.join(format!(
                        "{lang}/arc/stage/mapUI/m{map_id:02}d/a{area_idx:02}_ui_{lang}.arc"
                    )),
                    &assets,
                )?;
            }
        }
    }

    println!(
        "Ported MHF-Z Ancient Ruins (st460 camp + st461 arena + 6 intact pillars) -> m{map_id:02}"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floor_flood_fill_stops_at_waist_walls_and_resamples_map_cleanly() {
        // Huge outer floor [-9000..9000]^2 enclosed by a waist-height box wall [-2000..2000]^2.
        let floor = [
            [[-9000.0, 0.0, -9000.0], [9000.0, 0.0, -9000.0], [9000.0, 0.0, 9000.0]],
            [[-9000.0, 0.0, -9000.0], [9000.0, 0.0, 9000.0], [-9000.0, 0.0, 9000.0]],
        ];
        let wall_seg = |x0: f32, z0: f32, x1: f32, z1: f32| -> [[[f32; 3]; 3]; 2] {
            [
                [[x0, 0.0, z0], [x1, 0.0, z1], [x1, 300.0, z1]],
                [[x0, 0.0, z0], [x1, 300.0, z1], [x0, 300.0, z0]],
            ]
        };
        let mut walls = Vec::new();
        walls.extend_from_slice(&wall_seg(-2000.0, -2000.0, 2000.0, -2000.0));
        walls.extend_from_slice(&wall_seg(2000.0, -2000.0, 2000.0, 2000.0));
        walls.extend_from_slice(&wall_seg(2000.0, 2000.0, -2000.0, 2000.0));
        walls.extend_from_slice(&wall_seg(-2000.0, 2000.0, -2000.0, -2000.0));

        let grid = build_playable_floor_grid(&floor, &walls, [0.0, 0.0]).unwrap();
        assert!(grid.contains_world(0.0, 0.0));
        assert!(!grid.contains_world(-6000.0, -6000.0));
        let wb = grid.world_bounds();
        assert!(wb.0 >= -2100.0 && wb.1 <= 2100.0 && wb.2 >= -2100.0 && wb.3 <= 2100.0, "{wb:?}");
        assert!(grid.overlaps_ground_triangle(&[
            [-100.0, 0.0, -100.0],
            [100.0, 0.0, -100.0],
            [0.0, 0.0, 100.0],
        ]));
        assert!(grid.overlaps_ground_triangle(&[
            [1960.0, 0.0, 0.0],
            [2050.0, 0.0, 0.0],
            [2000.0, 0.0, 50.0],
        ]));
        assert!(!grid.overlaps_ground_triangle(&[
            [-6200.0, 0.0, -6200.0],
            [-5800.0, 0.0, -6200.0],
            [-6000.0, 0.0, -5800.0],
        ]));
        assert!(!grid.overlaps_ground_triangle(&[
            [-100.0, -2000.0, -100.0],
            [100.0, -2000.0, -100.0],
            [0.0, -2000.0, 100.0],
        ]));

        // Synthetic 256x256 MHF-Z minimap: upper-left green Arena circle + lower-right grey Camp box.
        let mut rgba = vec![0u8; 256 * 256 * 4];
        for y in 0..256u32 {
            for x in 0..256u32 {
                let i = ((y * 256 + x) * 4) as usize;
                if (20..=120).contains(&x) && (20..=110).contains(&y) {
                    rgba[i..i + 4].copy_from_slice(&[98, 180, 37, 255]);
                } else if (130..=220).contains(&x) && (175..=225).contains(&y) {
                    rgba[i..i + 4].copy_from_slice(&[150, 142, 134, 255]);
                }
            }
        }
        let img = mhf_image::Image {
            width: 256,
            height: 256,
            rgba,
        };
        let (a0, a1) = extract_ancient_ruins_map_regions(&img).unwrap();
        assert_eq!(a1.min_x, 20.0);
        assert_eq!(a1.max_x, 121.0);
        assert_eq!(a0.min_x, 130.0);
        assert_eq!(a0.max_y, 226.0);

        let mut resampled = resample_minimap_from_source(
            &img,
            Some(a0),
            a0.center(),
            (1.0, 1.0),
            (128.0, 128.0),
        );
        let center = (128 * 256 + 128) * 4;
        assert_eq!(&resampled[center..center + 4], &[150, 142, 134, 255]);
        assert_eq!(&resampled[0..4], &[0, 0, 0, 0]);
        assert!((OVERVIEW_PX_PER_UNIT - 128.0 / 15000.0).abs() < 1e-7);

        draw_minimap_marker(
            &mut resampled,
            OVERVIEW_CENTER_PX,
            OVERVIEW_PX_PER_UNIT,
            (0.0, 0.0),
            2,
            [74, 168, 244, 255],
        );
        assert_eq!(&resampled[center..center + 4], &[74, 168, 244, 255]);
    }

    #[test]
    fn rename_stage_path_covers_overview_and_area_tags() {
        assert_eq!(
            rename_stage_path("eng\\GUI\\99_texture\\map\\HD_map_16dn_BM_NOMIP", 28),
            "eng\\GUI\\99_texture\\map\\HD_map_28dn_BM_NOMIP"
        );
        assert_eq!(
            rename_stage_path("eng\\GUI\\01_quest\\map\\m16\\map16dn", 28),
            "eng\\GUI\\01_quest\\map\\m28\\map28dn"
        );
    }

    #[test]
    fn convex_hull_extrudes_outward_walls_and_sky_water_materials_classify_cleanly() {
        let pts = [
            [100.0, 200.0],
            [300.0, 200.0],
            [200.0, 260.0], // interior point
            [300.0, 400.0],
            [100.0, 400.0],
        ];
        let hull = convex_hull_xz(&pts);
        assert_eq!(hull.len(), 4);
        let (area, centroid) = polygon_area_and_centroid(&hull);
        assert!((area - 40000.0).abs() < 1e-2);
        assert!((centroid[0] - 200.0).abs() < 1e-2 && (centroid[1] - 300.0).abs() < 1e-2);

        let walls = extrude_hull_outward_walls(&hull, -200.0, 1200.0);
        assert_eq!(walls.len(), 8);
        for v in &walls {
            let e1 = Vec3::from_array(v[1]) - Vec3::from_array(v[0]);
            let e2 = Vec3::from_array(v[2]) - Vec3::from_array(v[0]);
            let n = e1.cross(e2);
            let tri_mid = (Vec3::from_array(v[0]) + Vec3::from_array(v[1]) + Vec3::from_array(v[2])) / 3.0;
            let outward_dot = n.x * (tri_mid.x - centroid[0]) + n.z * (tri_mid.z - centroid[1]);
            assert!(outward_dot > 0.0, "expected outward wall normal, dot={outward_dot}");
        }

        let dummy_sub = |flags: u32, alpha_ref: u8| NsoSubObject {
            pos: [0.0; 3],
            scale: [1.0; 3],
            rot_rad: [0.0; 3],
            unk_24: [0; 2],
            uv_period: [0; 2],
            uv_seed: 0,
            bone: 0,
            rot_order: 0,
            unk_2f: 0,
            flags,
            mesh_index: 0,
            alpha_ref,
            color_track: 0,
            pos_track: 0,
            scale_track: 0,
            rot_track: 0,
            unk_3a: 0,
            light_group: 0,
            tail: [0; 8],
        };
        let rw = RenderWords::default();

        // Base vertex-colored sky dome stays opaque unlit with depth write enabled.
        assert_eq!(
            classify_blend_and_lighting(&dummy_sub(0, 0), rw, true, true, true, false, false, true, false),
            (StageBlendMode::Opaque, true, true, false)
        );
        // Flowing water/foam scroll planes (`0x80`/`0x100`/`0x200`) smoothly blend on the lit shader.
        assert_eq!(
            classify_blend_and_lighting(&dummy_sub(0x204, 0), rw, false, true, true, true, true, false, true),
            (StageBlendMode::AlphaBlend, false, true, true)
        );
        // Opaque flowing water bed (`alpha_ref = 128` but opaque texture + no vertex fade) stays opaque.
        assert_eq!(
            classify_blend_and_lighting(&dummy_sub(0x80, 128), rw, false, false, false, false, true, false, true),
            (StageBlendMode::Opaque, false, false, true)
        );
        // Foliage/flower cards with sharp/anti-aliased cutout edges (<20% soft pixels) stay Cutout even when `src_blend == 4`.
        let mut leaf_rw = rw;
        leaf_rw.src_blend = 4;
        assert_eq!(
            classify_blend_and_lighting(&dummy_sub(0, 0), leaf_rw, true, false, true, false, true, false, false),
            (StageBlendMode::Cutout, false, true, true)
        );
        // Additive render state (`src_blend == 1 && dest_blend == 1 && blend_op == 0`) encodes Additive.
        let mut add_rw = rw;
        add_rw.src_blend = 1;
        add_rw.dest_blend = 1;
        assert_eq!(
            classify_blend_and_lighting(&dummy_sub(0, 0), add_rw, false, false, false, false, false, false, false),
            (StageBlendMode::Additive, true, true, true)
        );
    }

    #[test]
    fn resolves_stage_scroll_flipbook_and_monotonic_cloud_animations() {
        use mhfz_resource::stage::NsoTransformKey;

        let make_sub = |flags: u32, uv_period: [i16; 2], uv_seed: u8, rot_track: u8| NsoSubObject {
            pos: [0.0; 3],
            scale: [1.0; 3],
            rot_rad: [0.0; 3],
            unk_24: [0; 2],
            uv_period,
            uv_seed,
            bone: 0,
            rot_order: 0,
            unk_2f: 0,
            flags,
            mesh_index: 0,
            alpha_ref: 0,
            color_track: 0,
            pos_track: 0,
            scale_track: 0,
            rot_track,
            unk_3a: 0,
            light_group: 0,
            tail: [0; 8],
        };

        // Single-axis and exact-LCM dual-axis water scrolls (`st460 sub[36,37]`, `st461 sub[45,46]`)
        assert_eq!(
            resolve_continuous_scroll(&make_sub(0x0088, [2000, 5000], 0, 0)),
            Some(StageUvAnim::Scroll {
                duration: 10000,
                delta_u: 5,
                delta_v: 2,
            })
        );
        assert_eq!(
            resolve_continuous_scroll(&make_sub(0x020c, [0, 512], 0, 0)),
            Some(StageUvAnim::Scroll {
                duration: 512,
                delta_u: 0,
                delta_v: 1,
            })
        );
        assert_eq!(
            resolve_continuous_scroll(&make_sub(0x0204, [0, -3800], 0, 0)),
            Some(StageUvAnim::Scroll {
                duration: 3800,
                delta_u: 0,
                delta_v: -1,
            })
        );
        assert_eq!(
            resolve_continuous_scroll(&make_sub(0x0104, [-2000, 0], 0, 0)),
            Some(StageUvAnim::Scroll {
                duration: 2000,
                delta_u: -1,
                delta_v: 0,
            })
        );
        // Large-LCM coprime dual-axis water scroll (`st461 sub[37]`: (25536, -30000))
        assert_eq!(
            resolve_continuous_scroll(&make_sub(0x0080, [25536, -30000], 0, 0)),
            Some(StageUvAnim::Scroll {
                duration: 179376,
                delta_u: 7,
                delta_v: -6,
            })
        );

        // 4x4 flipbooks with phase seeds (`st460 sub[38]` and `sub[82]`)
        assert_eq!(
            resolve_flipbook(&make_sub(0x040c, [16, 64], 0, 0)),
            Some(StageUvAnim::Flipbook {
                duration: 64,
                grid_cols: 4,
                grid_rows: 4,
                phase_cell: 0,
            })
        );
        assert_eq!(
            resolve_flipbook(&make_sub(0x0406, [16, 32], 10, 0)),
            Some(StageUvAnim::Flipbook {
                duration: 32,
                grid_cols: 4,
                grid_rows: 4,
                phase_cell: 10,
            })
        );

        // Monotonic 4-repeat cloud dome (`st460 sub[1]` / `st461 sub[1]`) vs ping-pong (`st460 sub[2]`)
        let meta = NsoMeta {
            version: 8,
            counts: [0, 2, 0, 0, 0],
            sub_objects: Vec::new(),
            transform_tracks: vec![
                NsoTransformKey {
                    value: [0.0, 0.0, 0.0],
                    time: 0,
                    flags: 1,
                    track_id: 1,
                    unk_13: 0,
                    tail: [0; 4],
                },
                NsoTransformKey {
                    value: [0.0, 360.0, 0.0],
                    time: 85000,
                    flags: 1,
                    track_id: 1,
                    unk_13: 0,
                    tail: [0; 4],
                },
            ],
            color_tracks: Vec::new(),
            events: Vec::new(),
        };
        let n = 16usize;
        let mut mono_pos = Vec::with_capacity(n + 1);
        let mut mono_uv = Vec::with_capacity(n + 1);
        let mut ping_uv = Vec::with_capacity(n + 1);
        let mut strip_indices = Vec::with_capacity(n + 1);
        for i in 0..=n {
            let phi = (i as f32 / n as f32) * std::f32::consts::TAU;
            mono_pos.push([10000.0 * phi.sin(), 2000.0, 10000.0 * phi.cos()]);
            mono_uv.push([((i % 4) as f32) * 0.25, 0.2]);
            let ping = match i % 4 {
                0 => 0.0,
                1 => 0.25,
                2 => 0.5,
                _ => 0.25,
            };
            ping_uv.push([ping, 0.2]);
            strip_indices.push(i as u32);
        }
        let strips = [strip_indices.as_slice()];
        let rw = RenderWords::default();
        assert_eq!(
            resolve_cloud_dome_scroll_strips(
                &make_sub(0x0004, [0, 0], 0, 1),
                Some(&meta),
                &mono_pos,
                &mono_uv,
                strips,
                false,
                false,
                rw,
            ),
            Some(StageUvAnim::Scroll {
                duration: 21250,
                delta_u: -1,
                delta_v: 0,
            })
        );
        assert_eq!(
            resolve_cloud_dome_scroll_strips(
                &make_sub(0x0004, [0, 0], 0, 1),
                Some(&meta),
                &mono_pos,
                &ping_uv,
                strips,
                false,
                false,
                rw,
            ),
            None
        );

        // MatKey must separate identical FMOD materials that have different animations (`st461 m28`).
        let k0 = MatKey {
            nso_id: 0x0635,
            fmod_mat: 28,
            blend: StageBlendMode::AlphaBlend,
            unlit: false,
            two_sided: true,
            wrap_uv: true,
            uv_anim: StageUvAnim::Scroll {
                duration: 10000,
                delta_u: 1,
                delta_v: 1,
            },
        };
        let k1 = MatKey {
            uv_anim: StageUvAnim::Scroll {
                duration: 3800,
                delta_u: 0,
                delta_v: -1,
            },
            ..k0
        };
        assert_ne!(k0, k1);
    }
}
