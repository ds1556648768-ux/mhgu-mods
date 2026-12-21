//! Convert MH4U 3DS monster archives for the primary and any named actors
//! into Switch MHGU 1.4 enemy ARCs, icons, battle BGM STQR/Opus, and Rust SDK bindings.
mod attacks;
mod commands;
mod companion;
mod native;
mod source;
pub use attacks::{WorldAttack, WorldCapsule};
pub use commands::{ActionLink, ActionMarker, Destination, single_area};
pub use mh4u_resource::emc::EmcFile;
pub use mh4u_resource::etd::AttackRow;
pub use mhgu_resource::dtp::BreakReward;
pub use native::{NativeQuery, inspect as inspect_actions};
use source::ResolvedAssets;

#[derive(Default)]
pub struct Extensions {
    pub carve_geometry: CarveGeometry,
    /// Build a separately loaded encounter scene using the same mesh conversion settings.
    pub scene: Option<fn(&SceneBuilder<'_>, &mut String) -> Result<()>>,
    /// Map this entity's MH4U EMD conditions to GU reward groups.
    pub break_rewards: &'static [(u8, BreakReward)],
    pub world_attacks: Vec<WorldAttack>,
    pub world_capsules: Vec<WorldCapsule>,
    pub effect_routes: &'static [EffectRoute],
    /// Fixed MH4U surface for encounters on a single terrain (C09908).
    /// Unset preserves the GU proof's surface selector.
    pub effect_surface: Option<u8>,
    /// Multiply dry dust by the current stage's native PEC colour.
    pub stage_dust_color: bool,
    /// Translucent sheets that use the GU additive glow pass, by albedo leaf.
    pub additive_glow: &'static [&'static str],
    /// Restore static joint rotations that were supplied by a source pose callback.
    pub joint_pose: Option<JointPose>,
    /// Logical root of the companion's relative subtree, if it shares the main skeleton.
    pub relative_root: Option<u8>,
    /// A shared model can include another actor's detachable tail.
    pub skip_tail_model: bool,
    /// A GUI atlas position verified by the content plugin.
    pub icon_tile: Option<[u32; 2]>,
    /// Optional primary battle cue from sound/bgm/battle/bgm_bat.stq.
    pub battle_track: Option<u16>,
    /// Adapt stage-specific commands after folding the source species, before event relocation.
    pub edit_commands: Option<fn(&mut EmcFile) -> Result<()>>,
    /// Unconditional end-of-motion sequences starting at a direct EMC action.
    pub action_chains: &'static [&'static [(u8, u8)]],
    /// Extra edges, including native conditions and early handoffs on a motion sample.
    pub action_links: &'static [ActionLink],
    /// Opt into native extraction only for handlers supported by this actor's player.
    pub native_handlers: &'static [u32],
    /// Bind source predicates to existing GU actor queries.
    pub native_queries: &'static [(NativeQuery, u8)],
}

pub struct JointPose {
    pub reference: u16,
    pub clips: &'static [u16],
    pub joints: &'static [u8],
}

pub struct EffectRoute {
    pub name: &'static str,
    pub efl: &'static str,
    pub scale: [f32; 3],
    pub mask: u32,
}

use anyhow::{Context, Result, ensure};
use clap::Parser;
use mh4u_resource::{
    arc::{self as m4_arc, Asset as ArcAsset},
    effect,
    etd::{BreakRow, EmdFile, EtdFile},
    model::ModFile,
    mrl::MrlFile,
    opus, tex,
};
use mhgu_resource::{
    arc::{self as gu_arc, Asset as GuAsset},
    dtp::PartBreak,
    tex as gu_tex,
};
mod appearance;
mod bindings;
mod effects;
mod sound;
use appearance::{convert_skinned_body, convert_tail_prop};
use effects::convert_effects;
pub use monster_port::carve::{BodyCarve, CarveGeometry};
use monster_port::gathering::Gathering;
use std::{
    collections::BTreeMap,
    fmt::Write as _,
    fs,
    path::{Path, PathBuf},
};

const KIND_COLLISION: u32 = 0x51fc_779f;
const KIND_HDE: u32 = 0x70bb_64ba;
const KIND_HTS: u32 = 0x5653_c1b0;
const KIND_BDD: u32 = 0x1ac7_b52d;
const KIND_DTB: u32 = 0x59d9_c3da;
const KIND_DTT: u32 = 0x48e8_ac29;

#[derive(Parser)]
struct Args {
    #[arg(long)]
    profile: PathBuf,
    #[arg(long)]
    dat: PathBuf,
    #[arg(long)]
    elf: Option<PathBuf>,
    #[arg(long)]
    romfs: PathBuf,
    #[arg(long)]
    output_native: PathBuf,
    #[arg(long)]
    bindings: PathBuf,
}

use monster_port::Entity;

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
    ensure!(
        col < sheet_w / CELL && row < micon_rgba.len() as u32 / 4 / sheet_w / CELL,
        "icon tile {col},{row} outside sheet"
    );
    // cmn_micon packs seven 36px columns per 256px page. The last
    // four pixels of each page are padding. Rows are contiguous.
    let x0 = (col / 7) * 256 + (col % 7) * CELL;
    let y0 = row * CELL;
    ensure!(x0 + CELL <= sheet_w, "icon crosses the sheet edge");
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

struct BuiltEntity {
    world_rows: BTreeMap<String, u16>,
    extra_events: Vec<(usize, usize, u8)>,
    follow_ups: commands::FollowUps,
    parent_joint: Option<u8>,
    resources: String,
    sound_srqr_path: String,
    surface_sets: Vec<Vec<(i32, String)>>,
    strips: Vec<Vec<mh4u_resource::etd::SurfaceStrip>>,
    logical_to_physical: BTreeMap<u8, u8>,
}

struct Inputs<'a> {
    args: &'a Args,
    em_data: &'a [ArcAsset],
    extensions: &'a Extensions,
    skin_mrl: &'a [u8],
    sphere_mrl: &'a [u8],
}

/// A content-specific scheduler can reference additional skinned props
/// without publishing their resources as part of an enemy's motion banks.
pub struct SceneBuilder<'a> {
    inputs: &'a Inputs<'a>,
    common: &'a [ArcAsset],
    quest: &'a [ArcAsset],
    pub dat: &'a std::path::Path,
    pub romfs: &'a std::path::Path,
    pub output: &'a std::path::Path,
    /// Native PEL template used for scene-local effect lists.
    pub proof: &'a [u8; 160],
}

impl SceneBuilder<'_> {
    /// Keep the original request IDs when the scene targets the new bank directly.
    pub fn sound_bank(
        &self,
        source: &[ArcAsset],
        request: &ArcAsset,
        path: &str,
    ) -> Result<Vec<GuAsset>> {
        let mut assets = Vec::new();
        sound::bank(
            source,
            request,
            path,
            &format!(r"{path}\wav"),
            0,
            &mut assets,
        )?;
        Ok(assets)
    }

    pub fn effects(&self, arc: &[ArcAsset], tag: &str) -> Result<Vec<GuAsset>> {
        effects::scene_lists(tag, arc, self.common, self.quest)
    }

    pub fn model(&self, arc: &[ArcAsset], source: &str, tag: &str) -> Result<Vec<GuAsset>> {
        let model = ModFile::parse(&m4_arc::find_asset(arc, source, m4_arc::MODEL)?.data)?;
        let material = MrlFile::parse(&m4_arc::find_asset(arc, source, m4_arc::MATERIAL)?.data)?;
        let (mut assets, mrl, model) =
            convert_skinned_body(&model, &material, None, arc, self.inputs, tag)?;
        let name = format!(r"enemy\{tag}\mod\{tag}");
        assets.push(GuAsset {
            name: name.clone(),
            kind: gu_arc::MATERIAL,
            data: mrl,
        });
        assets.push(GuAsset {
            name,
            kind: gu_arc::MODEL,
            data: model,
        });
        Ok(assets)
    }
}

fn map_breaks(rows: &[BreakRow], mapping: &[(u8, BreakReward)]) -> Result<Vec<PartBreak>> {
    if mapping.is_empty() {
        return Ok(Vec::new());
    }
    let rewards: BTreeMap<_, _> = mapping.iter().copied().collect();
    ensure!(
        rewards.len() == mapping.len(),
        "duplicate EMD break condition mapping"
    );
    ensure!(
        rewards
            .keys()
            .all(|id| rows.iter().any(|r| r.condition == *id)),
        "break mapping refers to a missing EMD condition"
    );
    rows.iter()
        .map(|row| {
            let &reward = rewards
                .get(&row.condition)
                .with_context(|| format!("unmapped EMD break condition {}", row.condition))?;
            Ok(PartBreak {
                part: row.part,
                count: row.count,
                reward,
            })
        })
        .collect()
}

#[test]
fn break_slots_are_explicit_and_local_to_an_entity() -> Result<()> {
    let rows = [BreakRow {
        part: 5,
        count: 1,
        condition: 0,
    }];
    let slot = (0, BreakReward::Any(1));
    assert!(map_breaks(&rows, &[])?.is_empty());
    assert_eq!(map_breaks(&rows, &[slot])?[0].reward, BreakReward::Any(1));
    assert!(map_breaks(&rows, &[slot, slot]).is_err());
    assert!(map_breaks(&rows, &[(3, BreakReward::Any(1))]).is_err());
    Ok(())
}

fn build_entity_arc(
    inputs: &Inputs,
    entity: &Entity,
    em_arc: &[ArcAsset],
    source: &ResolvedAssets,
    gathering: &Gathering,
    role: &str,
    extra_effects: Vec<GuAsset>,
) -> Result<BuiltEntity> {
    let source_species = source.species;
    let tag_name = entity.target.tag();
    let relative_root = inputs.extensions.relative_root;
    let skin_mrl_tpl = inputs.skin_mrl;
    let sphere_tpl = inputs.sphere_mrl;
    let output_native = &inputs.args.output_native;
    let em_data_arc = inputs.em_data;
    let mut assets: Vec<GuAsset> = Vec::new();

    let mod_file = ModFile::parse(&source.model.data)?;
    let mrl_file = MrlFile::parse(&source.material.data)?;
    ensure!(
        if mod_file.bones.is_empty() {
            source.motions.is_empty()
        } else {
            source.motions.contains_key(&0)
        },
        "model/motion mismatch for {tag_name}"
    );

    let mut logical_to_physical = BTreeMap::new();
    for (phys, bone) in mod_file.bones.iter().enumerate() {
        ensure!(
            logical_to_physical
                .insert(bone.id, u8::try_from(phys)?)
                .is_none(),
            "duplicate logical bone {}",
            bone.id
        );
    }

    if let Some(BodyCarve { joint, .. }) = inputs.extensions.carve_geometry.body {
        ensure!(
            logical_to_physical.contains_key(&joint),
            "missing body carve joint {joint}"
        );
    }
    // Both MRLs reference the same ARC, but a severed tail can have its
    // own normal map even when its base colour is shared (em006).
    let tail_name = format!("{}_tail", source.model.name);
    let tail = em_arc
        .iter()
        .find(|a| a.kind == m4_arc::MODEL && a.name == tail_name);
    ensure!(
        tail.is_some() || !gathering.has_tail(),
        "tail drops without a tail model"
    );
    ensure!(
        !gathering.has_tail() || !inputs.extensions.skip_tail_model,
        "tail drops on a suppressed model"
    );
    let tail = if let Some(model) = tail.filter(|_| !inputs.extensions.skip_tail_model) {
        let mrl = m4_arc::find_asset(em_arc, &tail_name, m4_arc::MATERIAL)?;
        Some((model, MrlFile::parse(&mrl.data)?))
    } else {
        None
    };
    let (tex_assets, gu_mrl_bytes, gu_mod_bytes) = convert_skinned_body(
        &mod_file,
        &mrl_file,
        tail.as_ref().map(|(_, mrl)| mrl),
        em_arc,
        inputs,
        &tag_name,
    )?;
    let body_tex_paths: Vec<String> = tex_assets.iter().map(|a| a.name.clone()).collect();
    let spec_idx = body_tex_paths
        .iter()
        .position(|p| p.ends_with(r"\spec_flat"))
        .context("missing fallback specular")?;
    assets.extend(tex_assets);

    let mod_path = format!(r"enemy\{tag_name}\mod\{tag_name}");
    assets.push(GuAsset {
        name: mod_path.clone(),
        kind: gu_arc::MATERIAL,
        data: gu_mrl_bytes,
    });
    assets.push(GuAsset {
        name: mod_path,
        kind: gu_arc::MODEL,
        data: gu_mod_bytes,
    });

    if let Some((model, tail_mrl)) = tail {
        let tail_mod = ModFile::parse(&model.data)?;
        let (tail_mrl_bytes, tail_mod_bytes) = convert_tail_prop(
            &tail_mod,
            &tail_mrl,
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
            name: tail_path,
            kind: gu_arc::MODEL,
            data: tail_mod_bytes,
        });
    }

    let sound_path = sound::convert(em_arc, source.sound_request, &tag_name, &mut assets)?;

    // Optional converted effects (TEX -> EAN -> MRL -> MOD -> EFL -> PEL).
    assets.extend(extra_effects);

    let parent_joint = relative_root
        .map(|root| companion::parent_joint(&mod_file, root))
        .transpose()?;
    for (&bank, lmt) in &source.motions {
        let suffix = format!("_{bank}");

        if let Some((root, parent)) = relative_root.zip(parent_joint) {
            companion::validate_relative_tracks(&lmt.data, root, parent)?;
        }
        let lmt_path = format!(r"enemy\{tag_name}\mot\{tag_name}{suffix}");
        let mut data = lmt.data.clone();
        if let Some(pose) = &inputs.extensions.joint_pose {
            let reference = source
                .motions
                .get(&((pose.reference >> 8) as u8))
                .context("missing reference motion bank")?;
            for &clip in pose
                .clips
                .iter()
                .filter(|&&clip| clip >> 8 == u16::from(bank))
            {
                companion::copy_static_rotations(
                    &reference.data,
                    pose.reference as u8,
                    &mut data,
                    clip as u8,
                    pose.joints,
                )?;
            }
        }
        assets.push(GuAsset {
            name: lmt_path,
            kind: gu_arc::MOTION,
            data,
        });
    }

    // ETD + EMD combat tables & per-bone dynamic climbable surface SBCs.
    let src_tag = format!("em{source_species:03}");
    let etd_path_4u = format!(r"enemy\{src_tag}\data\{src_tag}");
    // MH4U 6894B8 uses a shared parameter owner for some variants.
    // Never borrow from a shared motion bank when the species has its own data.
    let etd_path_4u = if em_data_arc.iter().any(|a| a.name == etd_path_4u) {
        &etd_path_4u
    } else {
        source
            .commands
            .name
            .strip_suffix("_cmd")
            .context("missing shared parameter owner")?
    };
    let mut etd = EtdFile::parse(
        &m4_arc::find_asset(em_data_arc, etd_path_4u, mh4u_resource::etd::ETD_KIND)
            .with_context(|| format!("missing ETD {etd_path_4u}"))?
            .data,
    )?;
    if let Some(overrides) = &entity.combat {
        etd.base_hp = overrides.base_hp.get();
    }
    // Preserve IDs referenced by 4U callbacks even when the archive contains
    // no matching shapes. Do not let plugin rows occupy these indices.
    let missing = etd
        .attacks
        .iter()
        .enumerate()
        .filter(|(_, a)| usize::from(a.shape_group) >= etd.shape_groups.len())
        .map(|(row, a)| (row, a.shape_group))
        .collect::<Vec<_>>();
    if let Some(last) = missing.iter().map(|(_, group)| *group).max() {
        eprintln!(
            "{src_tag}: no source HTS for (attack, group) {missing:?}; reserving empty groups"
        );
        etd.shape_groups
            .resize_with(usize::from(last) + 1, Vec::new);
    }
    let world_rows = attacks::append(
        &mut etd.attacks,
        &mut etd.shape_groups,
        &inputs.extensions.world_attacks,
        &inputs.extensions.world_capsules,
    )?;
    let source_emd = &m4_arc::find_asset(em_data_arc, etd_path_4u, mh4u_resource::etd::EMD_KIND)
        .with_context(|| format!("missing EMD {etd_path_4u}"))?
        .data;
    let emd = EmdFile::parse(source_emd)?;
    for row in &emd.tracking {
        ensure!(
            logical_to_physical.contains_key(&row.joint),
            "missing tracking joint {}",
            row.joint
        );
    }
    let breaks = map_breaks(&emd.breaks, inputs.extensions.break_rewards)
        .with_context(|| format!("{src_tag}: break rewards"))?;

    // Preserve empty and alternate poses. The plugin decides when to activate each set.
    let mut surface_sets = Vec::new();
    for index in 0..emd.surface_sets.len() {
        let mut set = Vec::new();
        for (bone, data) in emd.encode_bone_surface_sbcs(index)? {
            ensure!(
                logical_to_physical.contains_key(&u8::try_from(bone)?),
                "missing surface joint {bone}"
            );
            let name = format!(r"enemy\{tag_name}\col\surf_{index}_b{bone:03}");
            assets.push(GuAsset {
                name: name.clone(),
                kind: KIND_COLLISION,
                data,
            });
            set.push((bone, name));
        }
        surface_sets.push(set);
    }

    let hde_path = format!(r"enemy\hit_data\{tag_name}_attackdata");
    assets.push(GuAsset {
        name: hde_path,
        kind: KIND_HDE,
        data: etd.encode_gu_hde()?,
    });

    let hts_path = format!(r"enemy\hit_data\{tag_name}_hitsize");
    assets.push(GuAsset {
        name: hts_path,
        kind: KIND_HTS,
        data: etd.encode_gu_hts()?,
    });

    let bdd_path = format!(r"enemy\body_data\{tag_name}_bodydata");
    assets.push(GuAsset {
        name: bdd_path,
        kind: KIND_BDD,
        data: emd.encode_gu_bdd()?,
    });

    if !emd.camera_body.is_empty() {
        let cam_path = format!(r"enemy\cam_body_data\{tag_name}_cambodydata");
        assets.push(GuAsset {
            name: cam_path,
            kind: KIND_BDD,
            data: emd.encode_gu_camera_bdd()?,
        });
    }

    let dtb_path = format!(r"enemy\dt_base\{tag_name}_dtbase");
    assets.push(GuAsset {
        name: dtb_path,
        kind: KIND_DTB,
        data: emd.encode_gu_dtb(gathering.shiny_count()),
    });

    let dtt_path = format!(r"enemy\dt_tune\{tag_name}_dttune");
    assets.push(GuAsset {
        name: dtt_path,
        kind: KIND_DTT,
        data: etd.encode_gu_dtt()?,
    });

    // EMC (fold MH4U 0x46 species checks and repack into GU 21-table EMC).
    let mut emc =
        EmcFile::parse(&source.commands.data).with_context(|| format!("{src_tag}: EMC"))?;
    emc.fold_species_checks(source_species)?;
    if let Some(edit) = inputs.extensions.edit_commands {
        edit(&mut emc).with_context(|| format!("{src_tag}: edit EMC"))?;
    }
    let native = if inputs.extensions.native_handlers.is_empty() {
        BTreeMap::new()
    } else {
        let result = native::extract(
            inputs.args.elf.as_deref(),
            source_species,
            &source.motions,
            &emc,
            Some(inputs.extensions),
        )?;
        let report = inputs
            .args
            .bindings
            .with_file_name(format!("{tag_name}.actions.tsv"));
        if let Some(dir) = report.parent() {
            fs::create_dir_all(dir)?;
        }
        fs::write(&report, result.report)?;
        result.edges
    };
    let follow_ups = commands::expand_chains(
        &mut emc,
        inputs.extensions.action_chains,
        inputs.extensions.action_links,
        &source.motions,
        native,
    )
    .with_context(|| format!("{src_tag}: EMC action chains"))?;
    let extra_events = emc.relocate_extra_events()?;
    let gu_emc = emc.encode_gu()?;
    let emc_path = format!(r"enemy\cmd_tbl\{tag_name}_cmdtbl");
    assets.push(GuAsset {
        name: emc_path,
        kind: gu_arc::COMMAND,
        data: gu_emc.clone(),
    });

    emit_file(
        output_native,
        &format!("enemy/{tag_name}/main.emc"),
        &gu_emc,
    )?;

    assets.extend(monster_port::empty_area_tables(
        &inputs.args.romfs,
        entity.target,
    )?);
    inputs.extensions.carve_geometry.assets_with_look(
        &tag_name,
        gathering,
        &breaks,
        &emd.tracking,
        &mut assets,
    )?;

    let resources = monster_port::resources(
        entity.target,
        &assets,
        &format!("_{}", role.to_ascii_uppercase()),
    )?;
    let arc_bytes = monster_port::encode_arc(&assets)?;
    emit_file(
        output_native,
        &format!("arc/enemy/{tag_name}.arc"),
        &arc_bytes,
    )?;

    Ok(BuiltEntity {
        parent_joint,
        resources,
        world_rows,
        extra_events,
        follow_ups,
        sound_srqr_path: sound_path,
        surface_sets,
        strips: emd.surface_sets,
        logical_to_physical,
    })
}

fn monster_mrl(romfs: &Path, tag: &str) -> Result<Vec<u8>> {
    let raw = fs::read(romfs.join(format!("nativeNX/arc/enemy/{tag}.arc")))?;
    gu_arc::entries(&raw)?
        .into_iter()
        .find(|e| e.kind == gu_arc::MATERIAL && e.name.ends_with(&format!(r"\mod\{tag}")))
        .with_context(|| format!("missing GU monster material {tag}"))?
        .unpack()
}

pub fn run(extensions: Extensions) -> Result<()> {
    let mut primary = Some(extensions);
    run_entities(|_| Ok(primary.take().unwrap_or_default()))
}

pub fn run_entities(mut extensions: impl FnMut(&str) -> Result<Extensions>) -> Result<()> {
    let args = Args::parse();
    let profiles = monster_port::load(&args.profile)?;
    let enemies = args.romfs.join("nativeNX/arc/enemy");
    for (_, entity) in &profiles {
        let target = entity.target;
        let tag = target.tag();
        // Only native families can host subspecies outside the compact block.
        // Never overwrite a resource from the unmodified GU RomFS.
        let variant = target.base <= 88
            && target.variant != 0
            && enemies
                .join(format!("em{:03}_00.arc", target.base))
                .is_file();
        ensure!(
            (90..=99).contains(&target.base) || variant,
            "outside MH4U target range or missing GU base: {tag}"
        );
        ensure!(
            !enemies.join(format!("{tag}.arc")).exists(),
            "occupied GU species: {tag}"
        );
    }
    // Load MH4U source archives.
    let em_data = m4_arc::read_arc(&args.dat.join("data/em_data.arc"))?;
    let core_common = m4_arc::read_arc(&args.dat.join("eng/data/core_common.arc"))?;
    let core_quest = m4_arc::read_arc(&args.dat.join("eng/data/core_quest.arc"))?;

    // em023 provides both normal-mapped and sphere-mapped skin permutations.
    let skin_mrl_tpl = monster_mrl(&args.romfs, "em030_00")?;
    let sphere_tpl = monster_mrl(&args.romfs, "em023_00")?;
    let mut micon = None;
    let load_icons = || {
        tex::decode(
            &m4_arc::find_asset(
                &core_common,
                r"eng\lyt\common\texture\cmn_micon_BM_MQ_NOMIP",
                m4_arc::TEXTURE,
            )
            .context("missing cmn_micon_BM_MQ_NOMIP")?
            .data,
        )
    };
    let weapon = fs::read(args.romfs.join("nativeNX/arc/player/quest/w00.arc"))
        .context("read GU player/quest/w00.arc for particle proof")?;
    let native_pel = gu_arc::entries(&weapon)?
        .into_iter()
        .find(|e| e.kind == effect::GU_PEL_KIND && e.name == r"effect\pel\pl\w00_000")
        .context("missing native particle proof")?
        .unpack()?;
    let proof = effect::proof_template(&native_pel, br"effect\pl\w00\w00_000")?;
    let mut out = String::from(
        "//! Generated by mh4u-monster-port.\nuse core::ffi::CStr;\nuse mhgu_sdk::monster::species::{Resource, ResourceSlot};\n",
    );
    let mut primary_joints = BTreeMap::new();
    let mut battle_track = None;
    for (role, entity) in &profiles {
        let ext = extensions(role)?;
        if let Some(track) = ext.battle_track {
            ensure!(role == "body", "a companion cannot own the battle track");
            battle_track = Some(track);
        }
        ensure!(
            role != "body" || ext.relative_root.is_none(),
            "primary cannot have relative motion"
        );
        let tag = entity.target.tag();
        let gathering = Gathering::load(&args.profile, role, 40000..=42999)?.unwrap_or_default();
        let species = source::species(&entity.source)?;
        let em_arc = m4_arc::read_arc(&args.dat.join(format!("data/{}.arc", entity.source)))?;
        let source = ResolvedAssets::resolve(&em_arc, species)?;
        if let Some([x, y]) = ext.icon_tile {
            let micon = match &micon {
                Some(sheet) => sheet,
                None => micon.insert(load_icons()?),
            };
            let icon = crop_and_upscale_icon(micon.rgba(), micon.width, x, y)?;
            emit_file(
                &args.output_native,
                &format!("GUI/mh4u/species/{tag}.tex"),
                &icon,
            )?;
        }
        let mut effects = convert_effects(
            &source,
            &em_arc,
            &core_common,
            &core_quest,
            &proof,
            &ext,
            &tag,
        )?;
        let inputs = Inputs {
            extensions: &ext,
            args: &args,
            em_data: &em_data,
            skin_mrl: &skin_mrl_tpl,
            sphere_mrl: &sphere_tpl,
        };
        let built = build_entity_arc(
            &inputs,
            entity,
            &em_arc,
            &source,
            &gathering,
            role,
            std::mem::take(&mut effects.assets),
        )
        .with_context(|| format!("converting {role} ({tag})"))?;
        if let Some(build) = ext.scene {
            build(
                &SceneBuilder {
                    inputs: &inputs,
                    common: &core_common,
                    quest: &core_quest,
                    dat: &args.dat,
                    romfs: &args.romfs,
                    output: &args.output_native,
                    proof: &proof,
                },
                &mut out,
            )?;
        }
        if role == "body" {
            primary_joints = built.logical_to_physical.clone();
        }
        bindings::write(&mut out, role, &built, &effects, &primary_joints)?;
    }
    let primary_profile = &profiles[0].1;
    let primary_tag = primary_profile.target.tag();
    let (bgm_dir, music) = if let Some(id) = battle_track {
        let bank = args.dat.join("sound/bgm/battle");
        let stq = fs::read(bank.join("bgm_bat.stq"))?;
        let wave = mh4u_resource::sound::battle_wave(&stq, id)?;
        (bank.join("wav"), wave.to_owned())
    } else {
        (
            args.dat.join("sound/bgm/stage/wav"),
            format!("bgm_{}", primary_profile.source),
        )
    };
    let mut tracks = Vec::new();
    let last = if battle_track.is_some() { 1 } else { u16::MAX };
    for track in 1..=last {
        let suffix = if track == 1 {
            String::new()
        } else {
            format!("_{track}")
        };
        let file = bgm_dir.join(format!("{music}{suffix}.mca"));
        if !file.is_file() {
            ensure!(
                battle_track.is_none(),
                "missing battle wave {}",
                file.display()
            );
            break;
        }
        let path = format!("sound/bgm/em/wav/bgm_{primary_tag}_p{track}");
        let meta = opus::convert_mca_file(&file, &args.output_native.join(format!("{path}.opus")))?;
        tracks.push((track, path.replace('/', "\\"), meta));
    }
    let stqr_path = format!("sound/bgm/em/bgm_{primary_tag}");
    if !tracks.is_empty() {
        let bgm_bt = fs::read(args.romfs.join("nativeNX/sound/bgm/battle/bgm_bt.stqr"))?;
        let refs = tracks
            .iter()
            .map(|(id, p, m)| (*id, p.as_str(), *m))
            .collect::<Vec<_>>();
        let stqr = opus::build_battle_stqr_v8(&bgm_bt, &refs)?;
        emit_file(&args.output_native, &format!("{stqr_path}.stqr"), &stqr)?;
        writeln!(
            out,
            "pub const BGM_STQR: &CStr = c{:?};",
            stqr_path.replace('/', "\\")
        )?;
        for (index, _, _) in &tracks {
            writeln!(out, "pub const BGM_TRACK_PHASE{index}: u32 = {index};")?;
        }
    }

    if let Some(p) = args.bindings.parent() {
        fs::create_dir_all(p)?;
    }
    fs::write(&args.bindings, out)?;
    Ok(())
}
