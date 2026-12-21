//! Dependency resolution and MEF/LMT to GU particle routes.
use super::{Extensions, appearance::mrl_albedo};
use crate::source::ResolvedAssets;
use anyhow::{Context, Result, ensure};
use glam::Vec3;
use mh4u_resource::{
    arc::{self as m4_arc, Asset as ArcAsset},
    effect::{self, EflDep, MefDef, PelEntry},
    model::ModFile,
    mrl::{self, MrlFile},
    tex,
};
use mhgu_resource::{
    arc::{self as gu_arc, Asset as GuAsset},
    model::{StaticPart, Vertex, particle_parts},
    mrl::{self as gu_mrl, EffectCull},
    tex as gu_tex,
};
use std::collections::{BTreeMap, BTreeSet};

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

fn convert_model(
    orig: &str,
    parsed_mod: &ModFile,
    parsed_mrl: &MrlFile,
    mut texture: impl FnMut(Option<&str>, bool) -> Result<String>,
) -> Result<(Vec<u8>, Vec<u8>)> {
    let mut materials = Vec::with_capacity(parsed_mod.material_names.len());
    let mut vertex_alpha = Vec::with_capacity(parsed_mod.material_names.len());
    for mname in &parsed_mod.material_names {
        let m = parsed_mrl
            .find_by_name(mname)
            .with_context(|| format!("missing effect material {orig}/{mname}"))?;
        let std = m
            .standard
            .with_context(|| format!("missing CBMaterialStd {orig}/{mname}"))?;
        let albedo = mrl_albedo(parsed_mrl, m);
        ensure!(
            albedo.is_none() || m.albedo_sampler == Some(mrl::SS_ALBEDO),
            "unsupported MH4U effect sampler on {orig}/{mname}"
        );
        // 625428 multiplies the emitter by CBMaterialStd.diffuse.
        // The EFL still owns blend and depth on each submission.
        let cull = match m.raster_state {
            mrl::RS_MESH => EffectCull::Back,
            mrl::RS_MESH_CF => EffectCull::Front,
            mrl::RS_MESH_CN => EffectCull::None,
            rs => anyhow::bail!("unsupported MH4U effect raster state {rs:#x}"),
        };
        vertex_alpha.push(std.vertex_alpha);
        materials.push(gu_mrl::EffectMaterial {
            name: mname,
            atlas: texture(albedo, std.albedo_alpha)?,
            wrap: true,
            cull,
            color: std::array::from_fn(|i| std.albedo[i] * std.diffuse[i]),
            emission: std.emission,
        });
    }
    let gu_mrl = gu_mrl::encode_effects(&materials)?;

    let mut verts = Vec::new();
    let mut colors = Vec::new();
    let mut parts_owned: Vec<(u16, u32, Vec<u16>)> = Vec::new();
    for mesh in &parsed_mod.meshes {
        let base = u16::try_from(verts.len())?;
        let use_alpha = *vertex_alpha
            .get(usize::from(mesh.material_index))
            .context("invalid MH4U effect material slot")?;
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
            let mut color = v.color;
            if !use_alpha {
                color[3] = 255;
            }
            colors.push(color);
        }
        let strip: Vec<u16> = mesh
            .strip_indices
            .iter()
            .map(|&idx| {
                if idx == u16::MAX {
                    u16::MAX
                } else {
                    idx + base
                }
            })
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
    let gu_mod = particle_parts(&verts, &parts, &parsed_mod.material_names, Some(&colors))?;
    Ok((gu_mod, gu_mrl))
}

pub(super) struct ConvertedEffects {
    pub(super) assets: Vec<GuAsset>,
    pub(super) pel_path: String,
    pub(super) named_routes: BTreeMap<String, usize>,
    pub(super) mef_defs: BTreeMap<u16, MefDef>,
    pub(super) mef_routes: BTreeMap<u16, u16>,
    pub(super) routes: Vec<(u16, u16)>,
    pub(super) spans: Vec<effect::LmtEffectSpan>,
}

pub(super) fn convert_effects(
    source: &ResolvedAssets,
    em_arc: &[ArcAsset],
    core_common: &[ArcAsset],
    core_quest: &[ArcAsset],
    proof: &[u8; 160],
    ext: &Extensions,
    tag_name: &str,
) -> Result<ConvertedEffects> {
    let pools = [em_arc, core_common, core_quest];
    let surface_mask = |flags| match ext.effect_surface {
        Some(surface) => effect::surface_mask(flags, surface),
        None => Ok(u32::from_le_bytes(proof[76..80].try_into().unwrap())),
    };
    let ns = format!(r"effect\mh4u_{tag_name}");

    // Parse all MEF defs and LMT group-2 effect spans.
    let mut mef_defs = BTreeMap::new();
    for asset in em_arc.iter().filter(|a| a.kind == m4_arc::MOTION_EFFECT) {
        for def in effect::parse_mef(&asset.data)? {
            mef_defs.insert(def.key, def);
        }
    }
    let mut spans = Vec::new();
    for (&bank, lmt) in &source.motions {
        spans.extend(effect::extract_lmt_effect_spans(&lmt.data, bank)?);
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
            1 => format!(
                r"effect\efl\qe\qe{:03}\qe{:03}_{:03}",
                def.bank, def.bank, def.efl_id
            ),
            5 => format!(
                r"effect\efl\em\em{:03}\em{:03}_{:03}",
                def.bank, def.bank, def.efl_id
            ),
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

    // Explicit quest effects may be dispatched from code and have no MEF.
    for spec in ext.effect_routes {
        if let Some((bank, _)) = spec.efl.split_once('_')
            && bank.starts_with("qe")
        {
            let path = format!(r"effect\efl\qe\{bank}\{}", spec.efl);
            if seen_efl.insert(path.clone()) {
                efl_sources.push((
                    path.clone(),
                    m4_arc::find_asset(core_quest, &path, effect::EFL_KIND)?
                        .data
                        .clone(),
                ));
            }
        }
    }

    ensure!(
        !ext.stage_dust_color || ext.effect_surface.is_some(),
        "stage dust requires a surface selector"
    );
    let Lists {
        mut assets,
        paths,
        dust_layers,
    } = lists(&ns, &pools, &efl_sources, false, ext.stage_dust_color)?;

    // Build PEL v15 pointing to every converted EFL.
    let mut pel_entries = Vec::with_capacity(paths.len());
    let mut named_routes = BTreeMap::new();
    for (idx, (orig_name, gu_name)) in paths.iter().enumerate() {
        let leaf = orig_name
            .rsplit('\\')
            .next()
            .unwrap_or(orig_name)
            .to_owned();
        named_routes.insert(leaf, idx);
        pel_entries.push(PelEntry {
            efl_path: gu_name.clone(),
            index: idx as u16,
            offset: [0.0; 3],
            rotation: [0.0; 3],
            scale: [1.0; 3],
            generator_mask: u32::MAX,
            surface_mask: surface_mask(0)?,
            stage_color: false,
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
        let Some(&base) = named_routes.get(&leaf) else {
            continue;
        };
        let mut entry = pel_entries[base].clone();
        entry.index = u16::try_from(pel_entries.len())?;
        entry.generator_mask = def.generator_mask();
        entry.surface_mask = surface_mask(def.flags)?;
        if def.flags & 0x200 != 0 {
            entry.scale = def.scale;
            entry.rotation = def.rotation;
        }
        mef_routes.insert(def.key, entry.index);
        pel_entries.push(entry);
    }
    for spec in ext.effect_routes {
        let name = spec.name;
        ensure!(
            !name.is_empty()
                && name
                    .bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_'),
            "invalid effect route name {name}"
        );
        let &base = named_routes
            .get(spec.efl)
            .filter(|&&i| i < paths.len())
            .with_context(|| format!("missing source EFL {}", spec.efl))?;
        let mut entry = pel_entries[base].clone();
        entry.index = u16::try_from(pel_entries.len())?;
        entry.scale = spec.scale;
        entry.generator_mask = spec.mask;
        ensure!(
            entry.scale.iter().all(|x| x.is_finite() && *x > 0.),
            "invalid scale for {name}"
        );
        ensure!(entry.generator_mask != 0, "empty generator mask for {name}");
        ensure!(
            named_routes
                .insert(name.to_owned(), pel_entries.len())
                .is_none(),
            "duplicate effect route {name}"
        );
        pel_entries.push(entry);
    }
    // Logical route IDs remain stable even when GU needs two colour modes.
    let mut routes = Vec::with_capacity(pel_entries.len());
    let mut selectors = Vec::with_capacity(pel_entries.len());
    for mut entry in pel_entries {
        let first = u16::try_from(selectors.len())?;
        entry.index = first;
        if let Some(layers) = dust_layers.get(&entry.efl_path)
            && entry.surface_mask & 2 != 0
            && entry.generator_mask & layers.dust != 0
        {
            if entry.generator_mask & layers.other != 0 {
                selectors.push(entry.clone());
                entry.index = u16::try_from(selectors.len())?;
            }
            if layers.other != 0 {
                entry.surface_mask = effect::DRY_DUST;
            }
            entry.stage_color = true;
        }
        routes.push((first, entry.index - first + 1));
        selectors.push(entry);
    }
    let pel_bytes = effect::encode_gu_pel(&selectors, proof)?;

    if !routes.is_empty() {
        assets.push(GuAsset {
            name: pel_path.clone(),
            kind: effect::GU_PEL_KIND,
            data: pel_bytes,
        });
    }

    Ok(ConvertedEffects {
        assets,
        pel_path,
        named_routes,
        mef_routes,
        routes,
        mef_defs,
        spans,
    })
}

struct Lists {
    assets: Vec<GuAsset>,
    paths: Vec<(String, String)>,
    dust_layers: BTreeMap<String, effect::DustLayers>,
}

/// Scene SDLs bind individual lists through uEffect.mpEffectList. They do
/// not use the monster's PEL or its MEF dispatch indices.
pub(super) fn scene_lists(
    tag: &str,
    scene: &[ArcAsset],
    common: &[ArcAsset],
    quest: &[ArcAsset],
) -> Result<Vec<GuAsset>> {
    let sources = scene
        .iter()
        .filter(|r| r.kind == effect::EFL_KIND)
        .map(|r| (r.name.clone(), r.data.clone()))
        .collect::<Vec<_>>();
    Ok(lists(
        &format!(r"effect\mh4u_{tag}"),
        &[scene, common, quest],
        &sources,
        true,
        false,
    )?
    .assets)
}

fn lists(
    ns: &str,
    pools: &[&[ArcAsset]],
    efl_sources: &[(String, Vec<u8>)],
    keep_paths: bool,
    split_dust: bool,
) -> Result<Lists> {
    // Rewrite effect dependencies under the target namespace.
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
    let mut dust_layers = BTreeMap::new();
    for (idx, (orig_name, raw)) in efl_sources.iter().enumerate() {
        let (mut gu_efl, deps) = effect::efl_4u_to_gu(raw, &mut rewrite_dep)?;
        all_deps.extend(deps);
        let gu_name = if keep_paths {
            orig_name.clone()
        } else {
            format!(r"{ns}\e{idx:02}")
        };
        if split_dust {
            dust_layers.insert(gu_name.clone(), effect::separate_dry_dust(&mut gu_efl)?);
        }
        converted_efls.push((orig_name.clone(), gu_name, gu_efl));
    }

    // Convert every referenced dependency (TEX, EAN, MOD+MRL+MOD's TEXs) in strict order.
    let mut tex_assets: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut ean_assets: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut mrl_assets: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut mod_assets: BTreeMap<String, Vec<u8>> = BTreeMap::new();

    // EFL sprites and models can share the same image. Only reuse it when
    // the material uses its alpha, otherwise make a separate opaque copy.
    let mut texture_paths = BTreeMap::<_, String>::new();
    let mut texture = |orig: Option<&str>, alpha: bool| -> Result<String> {
        let Some(orig) = orig else {
            let white = format!(r"{ns}\white4");
            if !tex_assets.contains_key(&white) {
                tex_assets.insert(white.clone(), gu_tex::rgba8_unmipped(4, 4, &[255; 64])?);
            }
            return Ok(white);
        };
        let key = (orig.to_owned(), alpha);
        if let Some(path) = texture_paths.get(&key) {
            return Ok(path.clone());
        }
        let path = dep_paths
            .get(&EflDep::Texture(orig.to_owned()))
            .filter(|_| alpha)
            .cloned()
            .unwrap_or_else(|| format!(r"{ns}\mt{:03}", tex_assets.len() + 100));
        let asset = find_in_pool(pools, orig, m4_arc::TEXTURE)
            .with_context(|| format!("missing effect TEX {orig}"))?;
        let mut dec = tex::decode(&asset.data)?;
        if !alpha {
            // GU samples alpha even on volume draws. Clear the mask before generating mips.
            for px in dec.face_rgba[0].as_chunks_mut::<4>().0 {
                px[3] = 255;
            }
        }
        let bytes = if orig.ends_with("_NOMIP") {
            gu_tex::rgba8_unmipped(dec.width, dec.height, dec.rgba())?
        } else {
            gu_tex::rgba8(dec.width, dec.height, dec.rgba())?
        };
        tex_assets.insert(path.clone(), bytes);
        texture_paths.insert(key, path.clone());
        Ok(path)
    };
    for dep in &all_deps {
        let gu_path = dep_paths[dep].clone();
        match dep {
            EflDep::Texture(orig) => {
                texture(Some(orig), true)?;
            }
            EflDep::Ean(orig) => {
                let asset = find_in_pool(pools, orig, effect::EAN_KIND)
                    .with_context(|| format!("missing effect EAN {orig}"))?;
                ean_assets.insert(gu_path, effect::ean_4u_to_gu(&asset.data)?);
            }
            EflDep::Model(orig) => {
                let mod_raw = find_in_pool(pools, orig, m4_arc::MODEL)
                    .with_context(|| format!("missing effect MOD {orig}"))?;
                let mrl_raw = find_in_pool(pools, orig, m4_arc::MATERIAL)
                    .with_context(|| format!("missing effect MRL {orig}"))?;
                let parsed_mod = ModFile::parse(&mod_raw.data)?;
                let parsed_mrl = MrlFile::parse(&mrl_raw.data)?;

                let (gu_mod, gu_mrl) = convert_model(orig, &parsed_mod, &parsed_mrl, &mut texture)
                    .with_context(|| format!("convert MH4U particle model {orig}"))?;
                mrl_assets.insert(gu_path.clone(), gu_mrl);
                mod_assets.insert(gu_path, gu_mod);
            }
        }
    }

    // Assemble in strict GU rArchive dependency order: TEX -> EAN -> MRL -> MOD -> EFL -> PEL.
    let mut assets = Vec::new();
    for (name, data) in tex_assets {
        assets.push(GuAsset {
            name,
            kind: gu_arc::TEXTURE,
            data,
        });
    }
    for (name, data) in ean_assets {
        assets.push(GuAsset {
            name,
            kind: effect::EAN_KIND,
            data,
        });
    }
    for (name, data) in mrl_assets {
        assets.push(GuAsset {
            name,
            kind: gu_arc::MATERIAL,
            data,
        });
    }
    for (name, data) in mod_assets {
        assets.push(GuAsset {
            name,
            kind: gu_arc::MODEL,
            data,
        });
    }
    let mut paths = Vec::new();
    for (source, name, data) in converted_efls {
        paths.push((source, name.clone()));
        assets.push(GuAsset {
            name,
            kind: effect::EFL_KIND,
            data,
        });
    }
    Ok(Lists {
        assets,
        paths,
        dust_layers,
    })
}
