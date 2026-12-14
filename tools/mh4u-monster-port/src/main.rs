//! Convert MH4U 3DS large-monster archives (primary + optional companion entity)
//! into Switch MHGU 1.4 enemy ARCs, icons, battle BGM STQR/Opus, and Rust SDK bindings.
mod companion;

use anyhow::{Context, Result, ensure};
use clap::Parser;
use glam::Vec3;
use mh4u_resource::{
    arc::{self as m4_arc, Asset as ArcAsset},
    audio,
    effect::{self, EflDep, MefDef, PelEntry},
    emc::EmcFile,
    etd::{AttackRow, AttackShape, EmdFile, EtdFile},
    model::ModFile,
    mrl::{BS_ADD_ALPHA, BS_BLEND_ALPHA, BS_SOLID, MrlFile, MrlMaterial},
    opus::{self, SwitchOpusMeta},
    sound, tex,
};
use mhgu_resource::{
    arc::{self as gu_arc, Asset as GuAsset},
    model::{
        Bone, GroupedSkinMesh, MeshGroup, SkinLayers, StaticPart, Vertex, encode_skinned_grouped,
        static_colored_parts_grouped, static_prop_parts,
    },
    mrl::{self as gu_mrl, Material as GuMaterial, SkinBlend},
    tex as gu_tex,
};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    fs,
    num::NonZeroU8,
    path::{Path, PathBuf},
};

const AREA_TABLES: &[(&str, u32, &str)] = &[
    ("area_link", 0x4bf8_4f6f, "AreaLink"),
    ("area_eat", 0x56d8_92d0, "AreaEat"),
    ("map_info", 0x197e_4d7a, "MapInfo"),
    ("area_select", 0x15e9_8d21, "AreaSelect"),
    ("area_patrol", 0x0947_f3c8, "AreaPatrol"),
];

const KIND_COLLISION: u32 = 0x51fc_779f;
const KIND_HDE: u32 = 0x70bb_64ba;
const KIND_HTS: u32 = 0x5653_c1b0;
const KIND_BDD: u32 = 0x1ac7_b52d;
const KIND_DTB: u32 = 0x59d9_c3da;
const KIND_DTT: u32 = 0x48e8_ac29;
const KIND_DTP: u32 = 0x1bbc_291e;
const KIND_HAGI: u32 = 0x33a8_4e14;

#[derive(Parser)]
struct Args {
    #[arg(long)]
    profile: PathBuf,
    #[arg(long)]
    dat: PathBuf,
    #[arg(long)]
    romfs: PathBuf,
    #[arg(long)]
    output_native: PathBuf,
    #[arg(long)]
    bindings: PathBuf,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Profile {
    target: u8,
    #[serde(default)]
    target_variant: u8,
    source: u8,
    arc: String,
    icon_tile: [u32; 2],
    #[serde(default)]
    body_carve_joint: Option<u8>,
    #[serde(default)]
    body_carve_radius: Option<u16>,
    #[serde(default)]
    companion: Option<CompanionProfile>,
    #[serde(default)]
    bgm: Option<BgmProfile>,
    /// Plugin-selected effects, independent of the animation MEF bindings.
    #[serde(default)]
    effect_routes: BTreeMap<String, EffectRoute>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EffectRoute {
    efl: String,
    scale: Option<[f32; 3]>,
    mask: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CompanionProfile {
    relative_root: u8,
    target: u8,
    #[serde(default)]
    target_variant: u8,
    source: u8,
    arc: String,
    icon_tile: [u32; 2],
    tail_part: u8,
    tail_sever_hp: u16,
    #[serde(default)]
    rear_carve_joint: Option<u8>,
    #[serde(default)]
    rear_carve_radius: Option<u16>,
    #[serde(default)]
    tail_carve_radius: Option<u16>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BgmProfile {
    phase1: String,
    phase2: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DropRow {
    item: u16,
    quantity: u8,
    weight: u8,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CarvePoint {
    count: NonZeroU8,
    items: Vec<DropRow>,
    low: Option<Vec<DropRow>>,
    high: Option<Vec<DropRow>>,
    g: Option<Vec<DropRow>>,
}

impl CarvePoint {
    fn drops(&self, bank: u8) -> &[DropRow] {
        match bank {
            1 => self.low.as_deref(),
            2 => self.high.as_deref(),
            4 => self.g.as_deref(),
            _ => None,
        }
        .unwrap_or(&self.items)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GatheringManifest {
    body: Option<CarvePoint>,
    rear: Option<CarvePoint>,
    tail: Option<CarvePoint>,
}

#[derive(Deserialize)]
struct MaterialsManifest {
    items: Vec<MaterialEntry>,
}

#[derive(Deserialize)]
struct MaterialEntry {
    id: u16,
}

fn tag(base: u8, variant: u8) -> String {
    format!("em{base:03}_{variant:02}")
}

fn emit_file(root: &Path, rel: &str, bytes: &[u8]) -> Result<()> {
    let dst = root.join(rel);
    if let Some(p) = dst.parent() {
        fs::create_dir_all(p)?;
    }
    fs::write(&dst, bytes).with_context(|| format!("write {}", dst.display()))
}

fn crop_and_upscale_icon(micon_rgba: &[u8], sheet_w: u32, col: u32, row: u32) -> Result<Vec<u8>> {
    const CELL: u32 = 36;
    const OUT: u32 = 128;
    let x0 = col * CELL;
    let y0 = row * CELL;
    let mut dst = vec![0u8; (OUT * OUT * 4) as usize];
    for y in 0..OUT {
        let fy = (y as f32 + 0.5) * (CELL as f32 / OUT as f32) - 0.5;
        let iy = fy.floor().clamp(0.0, (CELL - 1) as f32) as u32;
        let iy1 = (iy + 1).min(CELL - 1);
        let wy = (fy - iy as f32).clamp(0.0, 1.0);
        for x in 0..OUT {
            let fx = (x as f32 + 0.5) * (CELL as f32 / OUT as f32) - 0.5;
            let ix = fx.floor().clamp(0.0, (CELL - 1) as f32) as u32;
            let ix1 = (ix + 1).min(CELL - 1);
            let wx = (fx - ix as f32).clamp(0.0, 1.0);
            let sample = |sx: u32, sy: u32| -> [f32; 4] {
                let idx = (((y0 + sy) * sheet_w + (x0 + sx)) * 4) as usize;
                let a = f32::from(micon_rgba[idx + 3]);
                [
                    f32::from(micon_rgba[idx]) * a,
                    f32::from(micon_rgba[idx + 1]) * a,
                    f32::from(micon_rgba[idx + 2]) * a,
                    a,
                ]
            };
            let p00 = sample(ix, iy);
            let p10 = sample(ix1, iy);
            let p01 = sample(ix, iy1);
            let p11 = sample(ix1, iy1);
            let mut acc = [0.0f32; 4];
            for k in 0..4 {
                let top = p00[k] * (1.0 - wx) + p10[k] * wx;
                let bot = p01[k] * (1.0 - wx) + p11[k] * wx;
                acc[k] = top * (1.0 - wy) + bot * wy;
            }
            let a = acc[3].clamp(0.0, 255.0);
            let o = ((y * OUT + x) * 4) as usize;
            if a > 0.5 {
                dst[o] = (acc[0] / a).round().clamp(0.0, 255.0) as u8;
                dst[o + 1] = (acc[1] / a).round().clamp(0.0, 255.0) as u8;
                dst[o + 2] = (acc[2] / a).round().clamp(0.0, 255.0) as u8;
                dst[o + 3] = a.round() as u8;
            }
        }
    }
    gu_tex::rgba8_unmipped(OUT, OUT, &dst)
}

fn build_psb_carve(
    body: Option<&CarvePoint>,
    tail: Option<&CarvePoint>,
    valid_items: &BTreeSet<u16>,
    bank: u8,
) -> Result<Vec<u8>> {
    const END: [u8; 4] = [255, 255, 0, 0];
    let mut data = vec![255u8; 26];
    data[..4].copy_from_slice(&0x1412_0103u32.to_le_bytes());
    let mut rows = 0usize;
    for (header, point) in [(8usize, tail), (5usize, body)] {
        let Some(point) = point else { continue };
        let drops = point.drops(bank);
        ensure!(rows + drops.len() < 80, "PSB bank {bank} exceeds 80 rows");
        data[header] = rows as u8;
        let mut total = 0u32;
        for d in drops {
            ensure!(
                (1..=2990).contains(&d.item) || valid_items.contains(&d.item),
                "unregistered carve item {}",
                d.item
            );
            ensure!(d.weight > 0 && (1..=99).contains(&d.quantity));
            total += u32::from(d.weight);
            data.extend([d.weight, d.quantity]);
            data.extend(d.item.to_le_bytes());
        }
        ensure!(
            total == 100,
            "PSB bank {bank} slot {header} weights sum to {total}, expected 100"
        );
        data.extend(END);
        rows += drops.len() + 1;
    }
    data[4] = rows as u8;
    for _ in rows..80 {
        data.extend(END);
    }
    Ok(data)
}

fn build_dtp(body: Option<(u8, u16, u8)>, tail: Option<(u8, u16)>) -> Vec<u8> {
    let mut parts = vec![0u8; 77];
    parts[..4].copy_from_slice(b"DTP\0");
    parts[4..8].copy_from_slice(&2016_0203u32.to_le_bytes());
    parts[10] = u8::from(tail.is_some()) + u8::from(body.is_some());
    parts[13] = u8::from(tail.is_some());
    if let Some((count, radius)) = tail {
        parts.extend([1, count, 0, 0]);
        parts.extend(f32::from(radius).to_le_bytes());
        parts.extend([0, 255, 0, 0]);
    }
    if let Some((count, radius, joint)) = body {
        parts.extend([0, count, 0, 0]);
        parts.extend(f32::from(radius).to_le_bytes());
        parts.extend([0, joint, 0, 0]);
    }
    if tail.is_some() {
        parts.extend([0; 16]);
        parts.extend(1.0f32.to_le_bytes());
        parts.extend(0.0f32.to_le_bytes());
    }
    parts
}

fn mrl_albedo<'a>(mrl: &'a MrlFile, mat: &MrlMaterial) -> Option<&'a str> {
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
    let rows = model.get_mut(start..start + count * 48).context("short GU draw table")?;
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

fn convert_skinned_body(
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
            let mask: Vec<u8> = decoded.rgba().chunks_exact(4)
                .flat_map(|p| [p[3], p[3], p[3], 255]).collect();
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
        let mat = mrl_file.find_by_name(name)
            .with_context(|| format!("missing body material {name}"))?;
        let src = mrl_albedo(mrl_file, mat).context("missing base texture")?;
        let albedo = *tex_idx_by_src.get(src).with_context(|| format!("missing body albedo {name}"))?;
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
        skin_mrl_tpl, &tex_paths, &gu_mats, spec_idx, &blends, None, Some(&maps),
    )?;

    // Build skinned MOD preserving all 56 bones, exact logical IDs, and sparse draw groups.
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
    let mut gu_mod_bytes =
        encode_skinned_grouped(&joints, &objects, &mod_file.material_names, &logical, &layers)?;

    apply_shadow_passes(mod_file, &mut gu_mod_bytes)?;
    Ok((tex_assets, gu_mrl_bytes, gu_mod_bytes))
}

fn convert_tail_prop(
    tail_mod: &ModFile,
    tail_mrl_bytes: &[u8],
    body_tex_paths: &[String],
    spec_idx: usize,
    skin_mrl_tpl: &[u8],
    sphere_tpl: &[u8],
) -> Result<(Vec<u8>, Vec<u8>)> {
    let mut vertices = Vec::new();
    let mut parts_owned: Vec<(u16, u32, Vec<u16>)> = Vec::new();
    for mesh in &tail_mod.meshes {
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
            .map(|&idx| if idx == u16::MAX { u16::MAX } else { idx + base })
            .collect();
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
    let mut mod_bytes = static_prop_parts(&vertices, &parts, &tail_mod.material_names)?;
    apply_shadow_passes(tail_mod, &mut mod_bytes)?;

    let mrl = MrlFile::parse(tail_mrl_bytes)?;
    let mut maps = gu_mrl::SkinMaps::new(sphere_tpl);
    let mut mats = Vec::with_capacity(tail_mod.material_names.len());
    let texture_index = |i: usize| -> Result<usize> {
        let leaf = mrl.textures[i].path.rsplit('\\').next().context("empty tail texture")?;
        body_tex_paths.iter().position(|tp| tp.ends_with(leaf))
            .with_context(|| format!("missing tail texture {leaf}"))
    };
    for (i, name) in tail_mod.material_names.iter().enumerate() {
        let mat = mrl.find_by_name(name).context("missing tail material")?;
        let albedo = texture_index(mat.albedo_tex.context("missing tail albedo")?)?;
        if let Some(ti) = mat.sphere_texture() {
            maps.sphere.insert(i as u32, texture_index(ti)?);
            maps.specular.insert(i as u32, albedo);
        }
        mats.push(GuMaterial { name: name.clone(), albedo, cutout: false });
    }
    let mrl_bytes = gu_mrl::encode_skin_with_maps(
        skin_mrl_tpl, body_tex_paths, &mats, spec_idx, &BTreeMap::new(), None, Some(&maps),
    )?;
    Ok((mrl_bytes, mod_bytes))
}

fn find_in_pool<'a>(pools: &[&'a [ArcAsset]], name: &str, kind: u32) -> Option<&'a ArcAsset> {
    for pool in pools {
        if let Ok(a) = m4_arc::find_asset(pool, name, kind) {
            return Some(a);
        }
    }
    None
}

fn sanitize_leaf(path: &str) -> String {
    let mut s = path
        .rsplit('\\')
        .next()
        .unwrap_or(path)
        .to_ascii_lowercase();
    if s.len() > 28 {
        s.truncate(28);
    }
    s
}

struct ConvertedEffects {
    assets: Vec<GuAsset>,
    pel_path: String,
    named_routes: BTreeMap<String, usize>,
    mef_defs: BTreeMap<u16, MefDef>,
    mef_routes: BTreeMap<u16, u16>,
    route_count: usize,
    spans: Vec<effect::LmtEffectSpan>,
}

fn convert_effects(
    em_arc: &[ArcAsset],
    core_common: &[ArcAsset],
    core_quest: &[ArcAsset],
    fx_mrl_tpl: &[u8],
    proof: &[u8; 160],
    effect_routes: &BTreeMap<String, EffectRoute>,
    tag_name: &str,
) -> Result<ConvertedEffects> {
    let pools = [em_arc, core_common, core_quest];
    let ns = format!(r"effect\mh4u_{tag_name}");

    // Parse all MEF defs and LMT group-2 effect spans.
    let mut mef_defs = BTreeMap::new();
    for asset in em_arc.iter().filter(|a| a.kind == m4_arc::MOTION_EFFECT) {
        for def in effect::parse_mef(&asset.data)? {
            mef_defs.insert(def.key, def);
        }
    }
    let mut spans = Vec::new();
    for (bank, suffix) in [(0u8, "_0"), (2u8, "_2"), (3u8, "_3")] {
        if let Some(lmt) = em_arc
            .iter()
            .find(|a| a.kind == m4_arc::MOTION_LIST && a.name.ends_with(suffix))
        {
            spans.extend(effect::extract_lmt_effect_spans(&lmt.data, bank)?);
        }
    }

    // Collect all enemy EFLs + quest common EFLs referenced by MEF defs.
    let mut efl_sources: Vec<(String, Vec<u8>)> = Vec::new();
    let mut seen_efl = BTreeSet::new();
    for asset in em_arc.iter().filter(|a| a.kind == effect::EFL_KIND) {
        if seen_efl.insert(asset.name.clone()) {
            efl_sources.push((asset.name.clone(), asset.data.clone()));
        }
    }
    for def in mef_defs.values() {
        let name = match def.kind {
            1 => format!(r"effect\efl\qe\qe{:03}\qe{:03}_{:03}", def.bank, def.bank, def.efl_id),
            5 => format!(r"effect\efl\em\em{:03}\em{:03}_{:03}", def.bank, def.bank, def.efl_id),
            _ => continue,
        };
        if seen_efl.contains(&name) {
            continue;
        }
        if let Some(a) = find_in_pool(&pools, &name, effect::EFL_KIND) {
            seen_efl.insert(name.clone());
            efl_sources.push((name, a.data.clone()));
        }
    }

    // Rewriting rules for all EFL dependencies -> short unique paths under `effect\mh4u_em090_00\`.
    let mut dep_paths: BTreeMap<EflDep, String> = BTreeMap::new();
    let mut rewrite_dep = |dep: &EflDep| -> Option<String> {
        if let Some(p) = dep_paths.get(dep) {
            return Some(p.clone());
        }
        let idx = dep_paths.len();
        let new_path = match dep {
            EflDep::Model(orig) => format!(r"{ns}\m{idx:02}_{}", sanitize_leaf(orig)),
            EflDep::Texture(orig) => format!(r"{ns}\t{idx:02}_{}", sanitize_leaf(orig)),
            EflDep::Ean(orig) => format!(r"{ns}\a{idx:02}_{}", sanitize_leaf(orig)),
        };
        let truncated = if new_path.len() >= 60 {
            format!(r"{ns}\r{idx:03}")
        } else {
            new_path
        };
        dep_paths.insert(dep.clone(), truncated.clone());
        Some(truncated)
    };

    let mut converted_efls: Vec<(String, String, Vec<u8>)> = Vec::new();
    let mut all_deps: BTreeSet<EflDep> = BTreeSet::new();
    for (idx, (orig_name, raw)) in efl_sources.iter().enumerate() {
        let (gu_efl, deps) = effect::efl_4u_to_gu(raw, &mut rewrite_dep)?;
        all_deps.extend(deps);
        let gu_name = format!(r"{ns}\e{idx:02}");
        converted_efls.push((orig_name.clone(), gu_name, gu_efl));
    }

    // Convert every referenced dependency (TEX, EAN, MOD+MRL+MOD's TEXs) in strict order.
    let mut tex_assets: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut ean_assets: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut mrl_assets: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut mod_assets: BTreeMap<String, Vec<u8>> = BTreeMap::new();

    let add_tex = |tex_assets: &mut BTreeMap<String, Vec<u8>>, orig: &str, gu_path: &str| -> Result<()> {
        if tex_assets.contains_key(gu_path) {
            return Ok(());
        }
        let asset = find_in_pool(&pools, orig, m4_arc::TEXTURE)
            .with_context(|| format!("missing effect TEX {orig}"))?;
        let dec = tex::decode(&asset.data)?;
        let bytes = gu_tex::rgba8(dec.width, dec.height, dec.rgba())?;
        tex_assets.insert(gu_path.to_owned(), bytes);
        Ok(())
    };

    for dep in &all_deps {
        let gu_path = dep_paths[dep].clone();
        match dep {
            EflDep::Texture(orig) => add_tex(&mut tex_assets, orig, &gu_path)?,
            EflDep::Ean(orig) => {
                let asset = find_in_pool(&pools, orig, effect::EAN_KIND)
                    .with_context(|| format!("missing effect EAN {orig}"))?;
                ean_assets.insert(gu_path, effect::ean_4u_to_gu(&asset.data)?);
            }
            EflDep::Model(orig) => {
                let mod_raw = find_in_pool(&pools, orig, m4_arc::MODEL)
                    .with_context(|| format!("missing effect MOD {orig}"))?;
                let mrl_raw = find_in_pool(&pools, orig, m4_arc::MATERIAL)
                    .with_context(|| format!("missing effect MRL {orig}"))?;
                let parsed_mod = ModFile::parse(&mod_raw.data)?;
                let parsed_mrl = MrlFile::parse(&mrl_raw.data)?;

                // Convert each material texture for this effect model.
                let mut mat_names = Vec::with_capacity(parsed_mod.material_names.len());
                let mut mat_tex_paths = Vec::with_capacity(parsed_mod.material_names.len());
                for (mi, mname) in parsed_mod.material_names.iter().enumerate() {
                    let crc = !crc32fast::hash(mname.as_bytes());
                    let m = parsed_mrl
                        .materials
                        .iter()
                        .find(|x| x.name_crc == crc)
                        .or_else(|| parsed_mrl.materials.get(mi));
                    let t_path = if let Some(orig_t) = m.and_then(|x| mrl_albedo(&parsed_mrl, x)) {
                        let key = EflDep::Texture(orig_t.to_owned());
                        let tp = dep_paths.get(&key).cloned().unwrap_or_else(|| {
                            let idx = tex_assets.len() + 100;
                            format!(r"{ns}\mt{idx:03}")
                        });
                        add_tex(&mut tex_assets, orig_t, &tp)?;
                        tp
                    } else {
                        // Fallback 4x4 white texture if an effect material has no explicit albedo.
                        let tp = format!(r"{ns}\white4");
                        if !tex_assets.contains_key(&tp) {
                            let white = vec![255u8; 4 * 4 * 4];
                            tex_assets.insert(tp.clone(), gu_tex::rgba8_unmipped(4, 4, &white)?);
                        }
                        tp
                    };
                    mat_names.push(mname.clone());
                    mat_tex_paths.push(t_path);
                }

                let gu_mrl_bytes = gu_mrl::effect_set(fx_mrl_tpl, &mat_names, &mat_tex_paths, true)?;
                mrl_assets.insert(gu_path.clone(), gu_mrl_bytes);

                let mut verts = Vec::new();
                let mut colors = Vec::new();
                let mut parts_owned: Vec<(u16, u32, Vec<u16>)> = Vec::new();
                for mesh in &parsed_mod.meshes {
                    let base = u16::try_from(verts.len())?;
                    for v in &mesh.vertices {
                        verts.push(Vertex {
                            position: v.position,
                            normal: v.normal,
                            uv: v.uv,
                            tangent: Vec3::ZERO,
                            bitangent: Vec3::ZERO,
                            bones: [0; 4],
                            weights: [0.0; 4],
                        });
                        colors.push([
                            f32::from(v.color[0]) / 127.0,
                            f32::from(v.color[1]) / 127.0,
                            f32::from(v.color[2]) / 127.0,
                            f32::from(v.color[3]) / 255.0,
                        ]);
                    }
                    let strip: Vec<u16> = mesh
                        .strip_indices
                        .iter()
                        .map(|&idx| if idx == u16::MAX { u16::MAX } else { idx + base })
                        .collect();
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
                let gu_mod = static_colored_parts_grouped(
                    &verts,
                    &parts,
                    &parsed_mod.material_names,
                    Some(&colors),
                )?;
                mod_assets.insert(gu_path, gu_mod);
            }
        }
    }

    // Build PEL v15 pointing to every converted EFL.
    let mut pel_entries = Vec::with_capacity(converted_efls.len());
    let mut named_routes = BTreeMap::new();
    for (idx, (orig_name, gu_name, _)) in converted_efls.iter().enumerate() {
        let leaf = orig_name.rsplit('\\').next().unwrap_or(orig_name).to_owned();
        named_routes.insert(leaf, idx);
        pel_entries.push(PelEntry {
            efl_path: gu_name.clone(),
            index: idx as u16,
            offset: [0.0; 3],
            rotation: [0.0; 3],
            scale: [1.0; 3],
            generator_mask: u32::MAX,
        });
    }
    let pel_path = format!(r"{ns}\particles");
    // A single EFL can have several MEF transforms. Keep shell selectors
    // stable and let each animation definition select its own PEL record.
    let mut mef_routes = BTreeMap::new();
    for def in mef_defs.values() {
        let prefix = match def.kind {
            1 => "qe",
            5 => "em",
            _ => continue,
        };
        let leaf = format!("{prefix}{:03}_{:03}", def.bank, def.efl_id);
        let Some(&base) = named_routes.get(&leaf) else { continue };
        let mut entry = pel_entries[base].clone();
        entry.index = u16::try_from(pel_entries.len())?;
        entry.generator_mask = def.generator_mask();
        if def.flags & 0x200 != 0 {
            entry.scale = def.scale;
            entry.rotation = def.rotation;
        }
        mef_routes.insert(def.key, entry.index);
        pel_entries.push(entry);
    }
    for (name, spec) in effect_routes {
        ensure!(
            !name.is_empty() && name.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_'),
            "invalid effect route name {name}"
        );
        let &base = named_routes.get(&spec.efl)
            .filter(|&&i| i < converted_efls.len())
            .with_context(|| format!("missing source EFL {}", spec.efl))?;
        let mut entry = pel_entries[base].clone();
        entry.index = u16::try_from(pel_entries.len())?;
        entry.scale = spec.scale.unwrap_or([1.; 3]);
        entry.generator_mask = spec.mask.unwrap_or(u32::MAX);
        ensure!(entry.scale.iter().all(|x| x.is_finite() && *x > 0.), "invalid scale for {name}");
        ensure!(entry.generator_mask != 0, "empty generator mask for {name}");
        ensure!(named_routes.insert(name.clone(), pel_entries.len()).is_none(), "duplicate effect route {name}");
        pel_entries.push(entry);
    }
    let route_count = pel_entries.len();
    let pel_bytes = effect::encode_gu_pel(&pel_entries, proof)?;

    // Assemble in strict GU rArchive dependency order: TEX -> EAN -> MRL -> MOD -> EFL -> PEL.
    let mut assets = Vec::new();
    for (name, data) in tex_assets {
        assets.push(GuAsset { name, kind: gu_arc::TEXTURE, data });
    }
    for (name, data) in ean_assets {
        assets.push(GuAsset { name, kind: effect::EAN_KIND, data });
    }
    for (name, data) in mrl_assets {
        assets.push(GuAsset { name, kind: gu_arc::MATERIAL, data });
    }
    for (name, data) in mod_assets {
        assets.push(GuAsset { name, kind: gu_arc::MODEL, data });
    }
    for (_, name, data) in converted_efls {
        assets.push(GuAsset { name, kind: effect::EFL_KIND, data });
    }
    assets.push(GuAsset {
        name: pel_path.clone(),
        kind: effect::GU_PEL_KIND,
        data: pel_bytes,
    });

    Ok(ConvertedEffects {
        assets,
        pel_path,
        named_routes,
        mef_routes,
        route_count,
        mef_defs,
        spans,
    })
}

fn append_dalamadur_shell_attacks(etd: &mut EtdFile) {
    // Append 4 extra shell attack rows & 2 shape groups after em024's 69 native rows:
    //   row 69: Hyperbeam normal (power 120, Guard Up, reaction 3, sphere r=800)
    //   row 70: Hyperbeam surge @ frame>=380 (power 150, Guard Up, reaction 3, sphere r=800)
    //   row 71: Meteor heavy subtypes 2/3 (power 60, reaction 2, sphere r=270)
    //   row 72: Meteor light subtype 4 (power 45, reaction 2, sphere r=270)
    let beam_group = etd.shape_groups.len() as u8;
    etd.shape_groups.push(vec![AttackShape {
        joint0: u16::MAX,
        joint1: u16::MAX,
        kind: 0,
        unk6: 0,
        flags: 0,
        unk10: 0,
        radius: 800.0,
        p0: [0.0; 3],
        p1: [0.0; 3],
    }]);
    let meteor_group = etd.shape_groups.len() as u8;
    etd.shape_groups.push(vec![AttackShape {
        joint0: u16::MAX,
        joint1: u16::MAX,
        kind: 0,
        unk6: 0,
        flags: 0,
        unk10: 0,
        radius: 270.0,
        p0: [0.0; 3],
        p1: [0.0; 3],
    }]);

    let make_row = |power: u16, reaction: u8, guard: u8, group: u8| AttackRow {
        start_frame: 0,
        duration: 180,
        power,
        reaction,
        unk7: 0,
        guard_flags: guard,
        unblockable_flags: 0,
        unk10: 0,
        guard_knockback: 2,
        element_flags: 0,
        status_flags: 0,
        raw_20_24: [0; 4],
        status_amount: 0,
        shape_group: group,
        unk26: 0,
        unk27: 0,
        unk28: 0,
        stun: 0,
        raw_30_32: [0; 2],
    };
    etd.attacks.push(make_row(120, 3, 0x20, beam_group)); // 69
    etd.attacks.push(make_row(150, 3, 0x20, beam_group)); // 70
    etd.attacks.push(make_row(60, 2, 0x00, meteor_group)); // 71
    etd.attacks.push(make_row(45, 2, 0x00, meteor_group)); // 72
}

struct BuiltEntity {
    parent_joint: Option<u8>,
    target: u8,
    variant: u8,
    resource_slots: Vec<(&'static str, String)>,
    sound_srqr_path: String,
    surface_sbcs: Vec<(i32, String)>,
    logical_to_physical: BTreeMap<u8, u8>,
}

#[allow(clippy::too_many_arguments)]
fn build_entity_arc(
    em_arc: &[ArcAsset],
    em_data_arc: &[ArcAsset],
    source_species: u8,
    target: u8,
    variant: u8,
    relative_root: Option<u8>,
    skin_mrl_tpl: &[u8],
    sphere_tpl: &[u8],
    area_templates: &[(&'static str, u32, &'static str, Vec<u8>)],
    carve_body: Option<(&CarvePoint, u16, u8)>,
    carve_tail: Option<(&CarvePoint, u16, u8, u16)>, // (point, radius, cut_part, sever_hp)
    valid_items: &BTreeSet<u16>,
    extra_effects: Option<Vec<GuAsset>>,
    output_native: &Path,
) -> Result<BuiltEntity> {
    let tag_name = tag(target, variant);
    let mut assets: Vec<GuAsset> = Vec::new();
    let mut slots: Vec<(&'static str, String)> = Vec::new();

    // 1. Model + MRL + Textures (shared em024.mod skeleton and sparse draw groups).
    let src_mod_asset = em_arc
        .iter()
        .find(|a| a.kind == m4_arc::MODEL && a.name.ends_with(r"\em024"))
        .context("missing em024.mod")?;
    let src_mrl_asset = em_arc
        .iter()
        .find(|a| a.kind == m4_arc::MATERIAL && a.name.ends_with(r"\em024"))
        .context("missing em024.mrl")?;
    let mod_file = ModFile::parse(&src_mod_asset.data)?;
    let mrl_file = MrlFile::parse(&src_mrl_asset.data)?;

    let mut logical_to_physical = BTreeMap::new();
    for (phys, bone) in mod_file.bones.iter().enumerate() {
        logical_to_physical.insert(bone.id, phys as u8);
    }

    let (tex_assets, gu_mrl_bytes, gu_mod_bytes) = convert_skinned_body(
        &mod_file,
        &mrl_file,
        em_arc,
        skin_mrl_tpl,
        sphere_tpl,
        &tag_name,
    )?;
    let body_tex_paths: Vec<String> = tex_assets.iter().map(|a| a.name.clone()).collect();
    let spec_idx = body_tex_paths.iter().position(|p| p.ends_with(r"\spec_flat")).context("missing fallback specular")?;
    assets.extend(tex_assets);

    let mod_path = format!(r"enemy\{tag_name}\mod\{tag_name}");
    assets.push(GuAsset {
        name: mod_path.clone(),
        kind: gu_arc::MATERIAL,
        data: gu_mrl_bytes,
    });
    assets.push(GuAsset {
        name: mod_path.clone(),
        kind: gu_arc::MODEL,
        data: gu_mod_bytes,
    });
    slots.push(("Model", mod_path));

    // Optional severed tail model (`em024_tail.mod`).
    if carve_tail.is_some()
        && let Some(tail_mod_asset) = em_arc
            .iter()
            .find(|a| a.kind == m4_arc::MODEL && a.name.ends_with("_tail"))
    {
        let tail_mod = ModFile::parse(&tail_mod_asset.data)?;
        let tail_mrl_raw = em_arc
            .iter()
            .find(|a| a.kind == m4_arc::MATERIAL && a.name.ends_with("_tail"))
            .map(|a| a.data.as_slice())
            .unwrap_or(&[]);
        let (tail_mrl_bytes, tail_mod_bytes) = convert_tail_prop(
            &tail_mod,
            tail_mrl_raw,
            &body_tex_paths,
            spec_idx,
            skin_mrl_tpl,
            sphere_tpl,
        )?;
        let tail_path = format!(r"enemy\{tag_name}\mod\{tag_name}_tail");
        assets.push(GuAsset {
            name: tail_path.clone(),
            kind: gu_arc::MATERIAL,
            data: tail_mrl_bytes,
        });
        assets.push(GuAsset {
            name: tail_path.clone(),
            kind: gu_arc::MODEL,
            data: tail_mod_bytes,
        });
        slots.push(("TailModel", tail_path));
    }

    // 2. Lossless Sound: ADPCM waves -> SBKR -> SRQR (+4096) -> MSS (+4096).
    let sndb_raw = &em_arc
        .iter()
        .find(|a| a.kind == sound::MH4U_SNDB_KIND)
        .context("missing SNDB")?
        .data;
    let sreq_raw = &em_arc
        .iter()
        .find(|a| a.kind == sound::MH4U_SREQ_KIND)
        .context("missing SREQ")?
        .data;
    let mss_raw = &em_arc
        .iter()
        .find(|a| a.kind == sound::MH4U_MSS_KIND)
        .context("missing MSS")?
        .data;

    let wave_prefix = format!(r"sound\se\em\{tag_name}\wav");
    let (sbkr_bytes, orig_waves) = sound::sndb_to_gu_sbkr(sndb_raw, |w| {
        let leaf = w.rsplit('\\').next().unwrap_or(w);
        format!(r"{wave_prefix}\{leaf}")
    })?;
    for orig_w in &orig_waves {
        let wave_asset = m4_arc::find_asset(em_arc, orig_w, sound::MH4U_MADP_KIND)
            .with_context(|| format!("missing MADP wave {orig_w}"))?;
        let leaf = orig_w.rsplit('\\').next().unwrap_or(orig_w);
        assets.push(GuAsset {
            name: format!(r"{wave_prefix}\{leaf}"),
            kind: sound::GU_ADPCM_KIND,
            data: audio::madp_to_gu_switch_adpcm(&wave_asset.data)?,
        });
    }
    let sound_path = format!(r"sound\se\em\{tag_name}\snd_{tag_name}");
    let srqr_bytes = sound::sreq_to_gu_srqr(sreq_raw, &sound_path, sound::GU_CUSTOM_CUE_OFFSET)?;
    let mss_bytes = sound::mss_to_gu_mss(mss_raw, sound::GU_CUSTOM_CUE_OFFSET)?;
    let mss_path = format!(r"sound\call\em\{tag_name}");
    assets.push(GuAsset {
        name: sound_path.clone(),
        kind: sound::GU_SBKR_KIND,
        data: sbkr_bytes,
    });
    assets.push(GuAsset {
        name: sound_path.clone(),
        kind: sound::GU_SRQR_KIND,
        data: srqr_bytes,
    });
    assets.push(GuAsset {
        name: mss_path.clone(),
        kind: sound::GU_MSS_KIND,
        data: mss_bytes,
    });
    slots.push(("SoundCall", mss_path));
    slots.push(("SoundBank", sound_path.clone()));

    // 3. Optional converted effects (TEX -> EAN -> MRL -> MOD -> EFL -> PEL).
    if let Some(fx_assets) = extra_effects {
        assets.extend(fx_assets);
    }

    // 4. Native LMT v67 motion banks (`Motion0`, `Motion2`, `Motion3`).
    let parent_joint = relative_root.map(|root| companion::parent_joint(&mod_file, root)).transpose()?;
    for (bank, slot_name) in [(0, "Motion0"), (2, "Motion2"), (3, "Motion3")] {
        let suffix = format!("_{bank}");
        let lmt = em_arc
            .iter()
            .find(|a| a.kind == m4_arc::MOTION_LIST && a.name.ends_with(&suffix))
            .with_context(|| format!("missing LMT {suffix}"))?;
        if let Some((root, parent)) = relative_root.zip(parent_joint) {
            companion::validate_relative_tracks(&lmt.data, root, parent)?;
        }
        let lmt_path = format!(r"enemy\{tag_name}\mot\{tag_name}{suffix}");
        assets.push(GuAsset {
            name: lmt_path.clone(),
            kind: gu_arc::MOTION,
            data: lmt.data.clone(),
        });
        slots.push((slot_name, lmt_path));
    }

    // 5. ETD + EMD combat tables & per-bone dynamic climbable surface SBCs.
    let src_tag = format!("em{source_species:03}");
    let etd_path_4u = format!(r"enemy\{src_tag}\data\{src_tag}");
    let mut etd = EtdFile::parse(
        &m4_arc::find_asset(em_data_arc, &etd_path_4u, mh4u_resource::etd::ETD_KIND)
            .with_context(|| format!("missing ETD {etd_path_4u}"))?
            .data,
    )?;
    if relative_root.is_none() {
        append_dalamadur_shell_attacks(&mut etd);
    }
    let emd = EmdFile::parse(
        &m4_arc::find_asset(em_data_arc, &etd_path_4u, mh4u_resource::etd::EMD_KIND)
            .with_context(|| format!("missing EMD {etd_path_4u}"))?
            .data,
    )?;

    let mut surface_sbcs = Vec::new();
    for (bone_id, sbc_bytes) in emd.encode_bone_surface_sbcs(1)? {
        let sbc_path = format!(r"enemy\{tag_name}\col\surf_b{bone_id:03}");
        assets.push(GuAsset {
            name: sbc_path.clone(),
            kind: KIND_COLLISION,
            data: sbc_bytes,
        });
        surface_sbcs.push((bone_id, sbc_path));
    }

    let hde_path = format!(r"enemy\hit_data\{tag_name}_attackdata");
    assets.push(GuAsset {
        name: hde_path.clone(),
        kind: KIND_HDE,
        data: etd.encode_gu_hde()?,
    });
    slots.push(("Attack", hde_path));

    let hts_path = format!(r"enemy\hit_data\{tag_name}_hitsize");
    assets.push(GuAsset {
        name: hts_path.clone(),
        kind: KIND_HTS,
        data: etd.encode_gu_hts()?,
    });
    slots.push(("HitSize", hts_path));

    let bdd_path = format!(r"enemy\body_data\{tag_name}_bodydata");
    assets.push(GuAsset {
        name: bdd_path.clone(),
        kind: KIND_BDD,
        data: emd.encode_gu_bdd()?,
    });
    slots.push(("Body", bdd_path));

    if !emd.camera_body.is_empty() {
        let cam_path = format!(r"enemy\cam_body_data\{tag_name}_cambodydata");
        assets.push(GuAsset {
            name: cam_path.clone(),
            kind: KIND_BDD,
            data: emd.encode_gu_camera_bdd()?,
        });
        slots.push(("CameraBody", cam_path));
    }

    let dtb_path = format!(r"enemy\dt_base\{tag_name}_dtbase");
    assets.push(GuAsset {
        name: dtb_path.clone(),
        kind: KIND_DTB,
        data: EtdFile::encode_gu_dtb(3600, 9, 400.0),
    });
    slots.push(("BaseParameters", dtb_path));

    let cut_cfg = carve_tail.map(|(_, _, part, sever_hp)| (part, sever_hp));
    let dtt_path = format!(r"enemy\dt_tune\{tag_name}_dttune");
    assets.push(GuAsset {
        name: dtt_path.clone(),
        kind: KIND_DTT,
        data: etd.encode_gu_dtt(None, cut_cfg, Some((140, 75, 2015, 300)))?,
    });
    slots.push(("Tuning", dtt_path));

    // GU reads DTP carve joints through the MOD's logical-to-physical bone remap table (`0x53AAD8`/`0xC1628`).
    let dtp_body = carve_body.map(|(pt, radius, logical_bone)| {
        (pt.count.get(), radius, logical_bone)
    });
    let dtp_tail = carve_tail.map(|(pt, radius, _, _)| (pt.count.get(), radius));
    let dtp_path = format!(r"enemy\dt_base\{tag_name}_dtbparts");
    assets.push(GuAsset {
        name: dtp_path.clone(),
        kind: KIND_DTP,
        data: build_dtp(dtp_body, dtp_tail),
    });
    slots.push(("Parts", dtp_path));

    // 6. EMC (fold MH4U 0x46 species checks and repack into GU 21-table EMC).
    let cmd_name_4u = format!(r"enemy\{src_tag}\data\{src_tag}_cmd");
    let cmd_asset = m4_arc::find_asset(em_arc, &cmd_name_4u, m4_arc::ENEMY_CMD)
        .with_context(|| format!("missing EMC {cmd_name_4u}"))?;
    let mut emc = EmcFile::parse(&cmd_asset.data)?;
    emc.fold_species_checks(source_species)?;
    let gu_emc = emc.encode_gu()?;
    let emc_path = format!(r"enemy\cmd_tbl\{tag_name}_cmdtbl");
    assets.push(GuAsset {
        name: emc_path.clone(),
        kind: gu_arc::COMMAND,
        data: gu_emc.clone(),
    });
    slots.push(("Commands", emc_path));
    emit_file(output_native, &format!("enemy/{tag_name}/main.emc"), &gu_emc)?;

    // 7. Area tables cloned from GU retail arena template.
    for &(dir, kind, slot_name, ref bytes) in area_templates {
        let p = format!(r"enemy\{dir}\{tag_name}");
        assets.push(GuAsset {
            name: p.clone(),
            kind,
            data: bytes.clone(),
        });
        slots.push((slot_name, p));
    }

    // 8. Carve tables (Carve0..Carve4).
    for (bank, slot_name) in ["Carve0", "Carve1", "Carve2", "Carve3", "Carve4"]
        .into_iter()
        .enumerate()
    {
        let hagi_path = format!(r"enemy\hagi\hagi_s{bank}_{tag_name}");
        let psb = build_psb_carve(
            carve_body.map(|(p, _, _)| p),
            carve_tail.map(|(p, _, _, _)| p),
            valid_items,
            bank as u8,
        )?;
        assets.push(GuAsset {
            name: hagi_path.clone(),
            kind: KIND_HAGI,
            data: psb,
        });
        slots.push((slot_name, hagi_path));
    }

    let arc_bytes = gu_arc::encode(&assets)?;
    emit_file(output_native, &format!("arc/enemy/{tag_name}.arc"), &arc_bytes)?;

    Ok(BuiltEntity {
        parent_joint,
        target,
        variant,
        resource_slots: slots,
        sound_srqr_path: sound_path,
        surface_sbcs,
        logical_to_physical,
    })
}

fn main() -> Result<()> {
    let args = Args::parse();
    let profile: Profile = toml::from_str(
        &fs::read_to_string(&args.profile)
            .with_context(|| format!("read {}", args.profile.display()))?,
    )?;
    ensure!(
        (90..=99).contains(&profile.target) && profile.target_variant <= 15,
        "target species outside MH4U convention 90..=99"
    );

    let root_dir = args.profile.parent().unwrap_or_else(|| Path::new("."));
    let gathering: GatheringManifest = serde_json::from_slice(
        &fs::read(root_dir.join("gathering.json")).context("read gathering.json")?,
    )?;
    let mut valid_items = BTreeSet::new();
    let mat_path = root_dir.join("materials.json");
    if mat_path.is_file() {
        let mats: MaterialsManifest = serde_json::from_slice(&fs::read(&mat_path)?)?;
        for item in mats.items {
            ensure!(
                (40000..=42999).contains(&item.id) && valid_items.insert(item.id),
                "invalid or duplicate MH4U material ID {}",
                item.id
            );
        }
    }

    // Load MH4U source archives.
    let em_arc = m4_arc::read_arc(&args.dat.join(&profile.arc))?;
    let em_data = m4_arc::read_arc(&args.dat.join("data/em_data.arc"))?;
    let core_common = m4_arc::read_arc(&args.dat.join("eng/data/core_common.arc"))?;
    let core_quest = m4_arc::read_arc(&args.dat.join("eng/data/core_quest.arc"))?;

    // GU monster materials with and without a sphere map, both using the
    // native skinned declaration without a tangent-space normal texture.
    let monster_mrl = |tag: &str| -> Result<Vec<u8>> {
        let raw = fs::read(args.romfs.join(format!("nativeNX/arc/enemy/{tag}.arc")))?;
        gu_arc::entries(&raw)?.into_iter()
            .find(|e| e.kind == gu_arc::MATERIAL && e.name.ends_with(&format!(r"\mod\{tag}")))
            .with_context(|| format!("missing GU monster material {tag}"))?
            .unpack()
    };
    let skin_mrl_tpl = monster_mrl("em030_00")?;
    let sphere_tpl = monster_mrl("em023_00")?;
    let fx_tpl_raw = fs::read(args.romfs.join("nativeNX/arc/player/quest/w00.arc"))
        .context("read GU player/quest/w00.arc template")?;
    let fx_mrl_tpl = gu_arc::entries(&fx_tpl_raw)?
        .into_iter()
        .find(|e| e.kind == gu_arc::MATERIAL && e.name == r"effect\base\cm153_000")
        .context("missing cm153_000 effect MRL template in player/quest/w00.arc")?
        .unpack()?;

    let gu_tpl_raw = fs::read(args.romfs.join("nativeNX/arc/enemy/em072_00.arc"))
        .context("read GU em072_00.arc template")?;
    let gu_entries = gu_arc::entries(&gu_tpl_raw)?;
    let mut area_templates = Vec::new();
    for &(dir, kind, slot_name) in AREA_TABLES {
        let entry = gu_entries
            .iter()
            .find(|e| e.kind == kind)
            .with_context(|| format!("missing GU area table {dir} in em072_00.arc"))?;
        area_templates.push((dir, kind, slot_name, entry.unpack()?));
    }

    // 1. Decode 3DS monster icon sheet and emit crisp 128x128 icons.
    let micon = tex::decode(
        &m4_arc::find_asset(
            &core_common,
            r"eng\lyt\common\texture\cmn_micon_BM_MQ_NOMIP",
            m4_arc::TEXTURE,
        )
        .context("missing cmn_micon_BM_MQ_NOMIP")?
        .data,
    )?;
    let primary_tag = tag(profile.target, profile.target_variant);
    let primary_icon = crop_and_upscale_icon(
        micon.rgba(),
        micon.width,
        profile.icon_tile[0],
        profile.icon_tile[1],
    )?;
    emit_file(
        &args.output_native,
        &format!("GUI/mh4u/species/{primary_tag}.tex"),
        &primary_icon,
    )?;

    // 2. Convert effects (23 enemy EFLs + 9 quest EFLs + dependencies -> PEL v15).
    let native_pel = gu_arc::entries(&fx_tpl_raw)?
        .into_iter()
        .find(|e| e.kind == effect::GU_PEL_KIND && e.name == r"effect\pel\pl\w00_000")
        .context("missing native particle proof")?
        .unpack()?;
    let proof = effect::proof_template(&native_pel, br"effect\pl\w00\w00_000")?;
    let effects = convert_effects(
        &em_arc, &core_common, &core_quest, &fx_mrl_tpl, &proof, &profile.effect_routes, &primary_tag,
    )?;

    // 3. Build primary entity ARC (`em090_00`).
    let primary = build_entity_arc(
        &em_arc,
        &em_data,
        profile.source,
        profile.target,
        profile.target_variant,
        None,
        &skin_mrl_tpl,
        &sphere_tpl,
        &area_templates,
        gathering.body.as_ref().map(|p| {
            (
                p,
                profile.body_carve_radius.unwrap_or(1200),
                profile.body_carve_joint.unwrap_or(5),
            )
        }),
        None,
        &valid_items,
        Some(effects.assets),
        &args.output_native,
    )?;

    // 4. Build optional companion entity ARC (`em091_00`).
    let companion = if let Some(ref comp) = profile.companion {
        ensure!(
            (90..=99).contains(&comp.target) && comp.target_variant <= 15,
            "companion species outside MH4U convention 90..=99"
        );
        let comp_tag = tag(comp.target, comp.target_variant);
        let comp_icon = crop_and_upscale_icon(
            micon.rgba(),
            micon.width,
            comp.icon_tile[0],
            comp.icon_tile[1],
        )?;
        emit_file(
            &args.output_native,
            &format!("GUI/mh4u/species/{comp_tag}.tex"),
            &comp_icon,
        )?;
        let comp_arc = if comp.arc == profile.arc {
            em_arc.clone()
        } else {
            m4_arc::read_arc(&args.dat.join(&comp.arc))?
        };
        let built = build_entity_arc(
            &comp_arc,
            &em_data,
            comp.source,
            comp.target,
            comp.target_variant,
            Some(comp.relative_root),
            &skin_mrl_tpl,
            &sphere_tpl,
            &area_templates,
            gathering.rear.as_ref().map(|p| {
                (
                    p,
                    comp.rear_carve_radius.unwrap_or(1700),
                    comp.rear_carve_joint.unwrap_or(101),
                )
            }),
            gathering.tail.as_ref().map(|p| {
                (
                    p,
                    comp.tail_carve_radius.unwrap_or(350),
                    comp.tail_part,
                    comp.tail_sever_hp,
                )
            }),
            &valid_items,
            None,
            &args.output_native,
        )?;
        Some(built)
    } else {
        None
    };

    // 5. Convert battle BGM Phase 1 & Phase 2 (.mca -> Switch .opus + standalone STQR v8).
    let bgm_stqr_rel = if let Some(ref bgm) = profile.bgm {
        let p1_wav = format!("sound/bgm/em/wav/bgm_{primary_tag}_p1");
        let p2_wav = format!("sound/bgm/em/wav/bgm_{primary_tag}_p2");
        let m1: SwitchOpusMeta = opus::convert_mca_file(
            &args.dat.join(&bgm.phase1),
            &args.output_native.join(format!("{p1_wav}.opus")),
        )?;
        let m2: SwitchOpusMeta = opus::convert_mca_file(
            &args.dat.join(&bgm.phase2),
            &args.output_native.join(format!("{p2_wav}.opus")),
        )?;
        let bgm_bt = fs::read(args.romfs.join("nativeNX/sound/bgm/battle/bgm_bt.stqr"))
            .context("read GU bgm_bt.stqr")?;
        let stqr = opus::build_battle_stqr_v8(
            &bgm_bt,
            &[
                (1, &p1_wav.replace('/', "\\"), m1),
                (2, &p2_wav.replace('/', "\\"), m2),
            ],
        )?;
        let stqr_path = format!("sound/bgm/em/bgm_{primary_tag}");
        emit_file(&args.output_native, &format!("{stqr_path}.stqr"), &stqr)?;
        Some(stqr_path.replace('/', "\\"))
    } else {
        None
    };

    // 6. Emit generated Rust `bindings.rs`.
    let mut out = String::new();
    writeln!(out, "//! Generated by mh4u-monster-port; do not edit manually.")?;
    writeln!(out, "use core::ffi::CStr;")?;
    writeln!(out, "use mhgu_sdk::monster::{{MonsterKind, species::{{Resource, ResourceSlot}}}};")?;
    writeln!(
        out,
        "pub const SPECIES_BODY: MonsterKind = MonsterKind::large({}, {}).unwrap();",
        primary.target, primary.variant
    )?;
    writeln!(out, "pub const RESOURCES_BODY: &[Resource] = &[")?;
    for (slot, path) in &primary.resource_slots {
        writeln!(out, "    Resource {{ slot: ResourceSlot::{slot}, path: c{path:?} }},")?;
    }
    writeln!(out, "];")?;
    writeln!(out, "pub const SOUND_BODY: &CStr = c{:?};", primary.sound_srqr_path)?;
    writeln!(out, "pub const SURFACE_SBCS_BODY: &[(u8, &CStr)] = &[")?;
    for (bone_id, path) in &primary.surface_sbcs {
        writeln!(out, "    ({bone_id}, c{path:?}),")?;
    }
    writeln!(out, "];")?;

    if let Some(ref comp) = companion {
        writeln!(
            out,
            "pub const SPECIES_TAIL: MonsterKind = MonsterKind::large({}, {}).unwrap();",
            comp.target, comp.variant
        )?;
        let joint = comp.parent_joint.context("missing companion parent joint")?;
        ensure!(primary.logical_to_physical.contains_key(&joint), "parent skeleton lacks joint {joint}");
        writeln!(out, "pub const COMPANION_PARENT_JOINT: u16 = {joint};")?;
        writeln!(out, "pub const RESOURCES_TAIL: &[Resource] = &[")?;
        for (slot, path) in &comp.resource_slots {
            writeln!(out, "    Resource {{ slot: ResourceSlot::{slot}, path: c{path:?} }},")?;
        }
        writeln!(out, "];")?;
        writeln!(out, "pub const SOUND_TAIL: &CStr = c{:?};", comp.sound_srqr_path)?;
        writeln!(out, "pub const SURFACE_SBCS_TAIL: &[(u8, &CStr)] = &[")?;
        for (bone_id, path) in &comp.surface_sbcs {
            writeln!(out, "    ({bone_id}, c{path:?}),")?;
        }
        writeln!(out, "];")?;
    }

    if let Some(ref stqr_path) = bgm_stqr_rel {
        writeln!(out, "pub const BGM_STQR: &CStr = c{stqr_path:?};")?;
        writeln!(out, "pub const BGM_TRACK_PHASE1: u32 = 1;")?;
        writeln!(out, "pub const BGM_TRACK_PHASE2: u32 = 2;")?;
    }

    // Physical joint indices for key logical bones (`0..255` -> physical `0..55`).
    writeln!(out, "pub const fn logical_to_physical(logical: u8) -> Option<u16> {{")?;
    writeln!(out, "    match logical {{")?;
    for (&log_id, &phys_id) in &primary.logical_to_physical {
        writeln!(out, "        {log_id} => Some({phys_id}),")?;
    }
    writeln!(out, "        _ => None,")?;
    writeln!(out, "    }}")?;
    writeln!(out, "}}")?;

    // Shell HDE attack row constants appended after em024's 69 native rows.
    writeln!(out, "pub const HDE_SHELL_BEAM_NORMAL: u16 = 69;")?;
    writeln!(out, "pub const HDE_SHELL_BEAM_SURGE: u16 = 70;")?;
    writeln!(out, "pub const HDE_SHELL_METEOR_HEAVY: u16 = 71;")?;
    writeln!(out, "pub const HDE_SHELL_METEOR_LIGHT: u16 = 72;")?;

    // Effects bank & named route constants.
    writeln!(out, "pub const EFFECT_PEL: &CStr = c{:?};", effects.pel_path)?;
    let mut route_bytes = Vec::with_capacity(effects.route_count * 4);
    for idx in 0..effects.route_count {
        let sel = idx as u16;
        route_bytes.extend(sel.to_le_bytes());
        route_bytes.extend(1u16.to_le_bytes());
    }
    writeln!(
        out,
        "pub static EFFECTS: mhgu_sdk::particle::Bank = mhgu_sdk::particle::Bank::new(EFFECT_PEL, &{route_bytes:?});"
    )?;
    for (efl_leaf, route_idx) in &effects.named_routes {
        let ident = efl_leaf.to_ascii_uppercase();
        writeln!(out, "pub const FX_{ident}: usize = {route_idx};")?;
    }

    // Compact MEF animation trigger table `(clip_id, start, end, route, logical_bone, gate, mode)`.
    writeln!(out, "#[derive(Clone, Copy)]")?;
    writeln!(out, "pub struct MefSpan {{")?;
    writeln!(out, "    pub clip: u16,")?;
    writeln!(out, "    pub start: u16,")?;
    writeln!(out, "    pub end: u16,")?;
    writeln!(out, "    pub route: u16,")?;
    writeln!(out, "    pub bone: i16,")?;
    writeln!(out, "    pub offset: [f32; 3],")?;
    writeln!(out, "    pub follow: bool,")?;
    writeln!(out, "    pub angles: [u16; 3],")?;
    writeln!(out, "    pub gate: u8,")?;
    writeln!(out, "    pub mode: u8,")?;
    writeln!(out, "}}")?;
    writeln!(out, "pub const MEF_SPANS: &[MefSpan] = &[")?;
    let mut emitted_spans = 0usize;
    for sp in &effects.spans {
        let Some(def) = effects.mef_defs.get(&sp.mef_key) else {
            continue;
        };
        let Some(&route) = effects.mef_routes.get(&sp.mef_key) else {
            continue;
        };
        let offset = if def.flags & 0x200 != 0 { def.offset } else { [0.; 3] };
        let rotation = if def.flags & 0x200 != 0 { def.rotation } else { [0.; 3] };
        writeln!(
            out,
            "    MefSpan {{ clip: {}, start: {}, end: {}, route: {}, bone: {}, offset: {:?}, follow: {}, angles: {:?}, gate: {}, mode: {} }},",
            sp.clip_id,
            sp.start_frame,
            sp.end_frame,
            route,
            def.joint,
            offset,
            def.flags & 1 != 0,
            rotation.map(|deg| (deg * (65536.0 / 360.0)) as i32 as u16),
            def.gate,
            def.mode,
        )?;
        emitted_spans += 1;
    }
    writeln!(out, "];")?;
    ensure!(emitted_spans >= 300, "expected >=300 resolved MEF spans, got {emitted_spans}");

    if let Some(p) = args.bindings.parent() {
        fs::create_dir_all(p)?;
    }
    fs::write(&args.bindings, out)?;
    Ok(())
}
