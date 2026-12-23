//! Convert a profile-selected standard-detail Frontier monster to GU 1.4.
pub mod appearance;
pub mod behavior;
mod bindings;
mod carve;
mod combat;
mod effects;
mod motion;
mod sound;
mod tail;
mod vita;

pub use combat::{ActionRow, Attack, Combat, LegacyStrikes, MonsterTables, ShellRow};
pub use effects::ParticleBank;
pub use mhfz_resource::effects::native::{Blend, Compiler as ParticleCompiler, ModelParticle};
pub use mhfz_resource::rig::Rig;
pub use vita::Vita;

use anyhow::{Context, Result, ensure};
use clap::Parser;
use glam::{Vec2, Vec3};
use mhfz_resource::{
    fmod::{Component, Fmod, Object},
    image, pac,
};
use mhgu_resource::{
    arc::{self, Asset},
    model::{self, Bone, MeshGroup, Vertex},
    mrl, tex,
};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

/// Bind native material switches and texture selection to the FMOD body.
pub type PrepareAppearance = fn(&appearance::Source<'_>) -> Result<appearance::Plan>;

/// Load native selectors and produce the GU command table for a content plugin.
pub type PrepareBehavior = fn(&behavior::Source<'_>) -> Result<behavior::Program>;

/// Register a species' native attack calls and emit its callback-specific bindings.
pub type PrepareCombat = fn(&Vita<'_>, &mut String) -> Result<Combat>;

/// Bind native callback tables to the automatically discovered PAC emitters.
pub type PrepareParticles = fn(&mut [ParticleBank], &Vita<'_>, &MonsterTables) -> Result<String>;

/// Append plugin-owned model particles and return their Rust bindings before the PEL is sealed.
pub type ExtraParticles = fn(&mut ParticleCompiler, &Rig, Option<&Vita<'_>>) -> Result<String>;

#[derive(Default)]
pub struct Extensions {
    pub appearance: Option<PrepareAppearance>,
    /// Select source scripts and build the monster's GU command states.
    pub behavior: Option<PrepareBehavior>,
    /// Bind native attack calls, hitzone selection and GU area priority.
    pub combat: Option<PrepareCombat>,
    /// Optional additional BDD gate controlled by the actor, e.g. underground.
    pub body_gate: u16,
    pub prepare_particles: Option<PrepareParticles>,
    pub particles: Option<ExtraParticles>,
    /// Primary MOT clips whose type-2 particle events the plugin consumes.
    pub motion_effect_clips: &'static [u16],
    /// Native variant selected by the species' sound loader, empty for standard banks.
    pub sound_bank_suffix: &'static str,
    /// Descriptor index in the alternate mhfdat motion-sound directory (81D93642).
    pub motion_sound_table: Option<u16>,
    /// Known unreachable (clip, frame, cue) rows beyond the final sample.
    pub unreachable_sounds: &'static [(usize, u16, u16)],
}

#[derive(Parser)]
#[command(
    about = "Convert standard-detail Frontier monster resources to a GU ARC and SDK bindings"
)]
struct Args {
    #[arg(long)]
    profile: PathBuf,
    #[arg(long)]
    dat: PathBuf,
    #[arg(long)]
    romfs: PathBuf,
    #[arg(long)]
    output: PathBuf,
    #[arg(long)]
    vita: Option<PathBuf>,
}

type Entity = monster_port::Entity<combat::Parameters>;

#[test]
fn combat_is_local_to_each_port_entity() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("port.toml");
    fs::write(
        &path,
        r#"
        source = "em146_b"
        target = 57
        target_variant = 11
        [combat]
        rank = 7
        base_hp = 7200

        [entities.core]
        source = "em095_c"
        target = 110
        [entities.core.combat]
        rank = 3

        [entities.wing]
        source = "em143"
        target = 109
    "#,
    )?;
    let mut profiles: BTreeMap<_, _> = monster_port::load::<combat::Parameters>(&path)?
        .into_iter()
        .collect();
    let body = profiles.remove("body").unwrap();
    assert_eq!(body.target.tag(), "em057_11");
    let params = body.combat.unwrap();
    assert_eq!((params.rank, params.base_hp), (7, Some(7200)));
    let core = profiles.remove("core").unwrap().combat.unwrap();
    assert_eq!((core.rank, core.base_hp), (3, None));
    let wing = profiles.remove("wing").unwrap();
    assert!(wing.combat.is_none());
    Ok(())
}

#[test]
fn rejects_legacy_fields_and_incomplete_combat_settings() {
    for invalid in [
        "pac='emmodel/em158.pac'",
        "motion_groups=[0]",
        "root_motion=true",
        "empty_area_tables=true",
        "[tail]\nobject=1",
        "rank = 7",
        "[combat]\nbase_hp = 7200",
        "[combat]\nrank=3\nhp_rank=80",
        "[quest]\nrank=7",
    ] {
        let text = format!("source='em158'\ntarget=111\n{invalid}");
        assert!(toml::from_str::<Entity>(&text).is_err(), "{invalid}");
    }
    let old = "pac='emmodel/em158.pac'\ntarget=111\n[quest]\nrank=7";
    assert!(toml::from_str::<Entity>(old).is_err());
}

/// Resolve the standard-detail Frontier PAC stem, including variants such as em146_b.
pub fn pac_path(source: &str) -> Result<String> {
    Ok(resolve_source(source)?.0)
}

fn resolve_source(source: &str) -> Result<(String, u8)> {
    let (base, variant) = source
        .split_once('_')
        .map_or((source, None), |(base, v)| (base, Some(v)));
    let digits = base
        .strip_prefix("em")
        .context("expected Frontier emNNN or emNNN_variant")?;
    ensure!(
        digits.len() == 3
            && digits.bytes().all(|c| c.is_ascii_digit())
            && variant.is_none_or(|v| v.split('_').all(|part| !part.is_empty()
                && part
                    .bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()))),
        "invalid Frontier PAC stem {source}"
    );
    let species = digits.parse().context("invalid Frontier species number")?;
    Ok((format!("emmodel/{source}.pac"), species))
}

#[test]
fn pac_names_are_frontier_specific() {
    assert_eq!(pac_path("em146_b").unwrap(), "emmodel/em146_b.pac");
    assert_eq!(pac_path("em158").unwrap(), "emmodel/em158.pac");
    for bad in ["em158_", "em146_b.pac", "em001/other", "em999", "1", ""] {
        assert!(pac_path(bad).is_err());
    }
}

// 8168ED54's standard 40-byte body row and the independent ten-word
// directory used for selection distances and the sever rule.
fn body_descriptor(species: u8) -> u32 {
    0x8257ddf4 + 40 * u32::from(species)
}
fn species_tables(species: u8) -> u32 {
    0x8257f99c + 40 * u32::from(species)
}

fn mesh(object: &Object<'_>, rig: &Rig) -> Result<MeshGroup> {
    object.validate_geometry()?;
    let positions = &object.positions().context("missing positions")?.values;
    let normals = &object.normals().context("missing normals")?.values;
    let uvs = &object.uvs().context("missing UVs")?.values;
    let weights = &object.weights().context("missing weights")?.vertices;
    let mut palette = None;
    let mut materials = None;
    let mut assignment = None;
    for component in &object.components {
        match component {
            Component::BoneMap(v) => palette = Some(&v.values),
            Component::MaterialList(v) => materials = Some(&v.values),
            Component::MaterialMap(v) => assignment = Some(&v.values),
            _ => {}
        }
    }
    let materials = materials.context("missing material palette")?;
    let assignment = assignment.context("missing strip materials")?;
    let mut vertices = Vec::with_capacity(positions.len());
    for (i, &point) in positions.iter().enumerate() {
        let influences = &weights[i].influences;
        ensure!(
            (1..=4).contains(&influences.len()),
            "unrepresentable skin influences"
        );
        let mut bones = [0; 4];
        let mut normalized = [0.; 4];
        for (slot, w) in influences.iter().enumerate() {
            let id = match palette {
                Some(table) => *table
                    .get(w.bone_index as usize)
                    .context("invalid bone palette index")?,
                None => w.bone_index,
            };
            bones[slot] =
                (*rig.by_id.get(&u16::try_from(id)?).context("missing bone")?).try_into()?;
            ensure!(
                w.weight.is_finite() && w.weight >= 0.,
                "invalid skin weight"
            );
            normalized[slot] = w.weight / 100.;
        }
        // GU encodes the first weight as UNORM15, two as half floats and
        // infers the fourth. Keep sub-quantum noise out of the conversion.
        let sum = normalized.iter().sum::<f32>();
        let error = (sum - 1.).abs();
        ensure!(
            error <= 1. / 1024.,
            "invalid weight sum {sum} at vertex {i}"
        );
        if error > 0.5 / 32767. {
            normalized = normalized.map(|w| w / sum);
        }
        vertices.push(Vertex {
            position: Vec3::from_array(point),
            normal: Vec3::from_array(normals[i]).normalize_or_zero(),
            uv: Vec2::from_array(uvs[i]),
            bones,
            weights: normalized,
            tangent: Vec3::ZERO,
            bitangent: Vec3::ZERO,
        });
    }
    let faces = object.faces().context("missing geometry")?;
    let mut strips: BTreeMap<u32, Vec<u16>> = BTreeMap::new();
    ensure!(
        assignment.len() == faces.strips().count(),
        "strip assignment count"
    );
    for ((_, strip), &index) in faces.strips().zip(assignment) {
        let material = materials
            .get(index as usize)
            .context("invalid local material")?;
        let out = strips.entry(*material).or_default();
        if !out.is_empty() {
            out.push(u16::MAX);
        }
        if strip.reversed() {
            out.push(u16::try_from(
                *strip.indices.first().context("empty strip")?,
            )?);
        }
        for &idx in &strip.indices {
            out.push(u16::try_from(idx)?);
        }
    }
    Ok(MeshGroup { vertices, strips })
}

fn publish(path: &Path, arc: &[u8], bindings: &str) -> Result<()> {
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let companion = path.with_extension("bindings.rs");
    ensure!(
        path != companion,
        "ARC and bindings would overwrite the same file"
    );
    fs::create_dir_all(dir)?;
    let stage = tempfile::tempdir_in(dir)?;
    let new_arc = stage.path().join("enemy.arc");
    let new_bindings = stage.path().join("bindings.rs");
    fs::write(&new_arc, arc)?;
    fs::write(&new_bindings, bindings)?;
    // Serialize cooperating writers in this directory during the two renames.
    #[cfg(unix)]
    let directory = fs::File::open(dir)?;
    #[cfg(unix)]
    directory.lock()?;
    let previous = stage.path().join("previous.rs");
    let replaced = companion.try_exists()?;
    if replaced {
        fs::copy(&companion, &previous)?;
    }
    fs::rename(new_bindings, &companion)?;
    if let Err(e) = fs::rename(new_arc, path) {
        if replaced {
            fs::rename(previous, &companion)?;
        } else {
            fs::remove_file(&companion)?;
        }
        return Err(e.into());
    }
    Ok(())
}

/// Shared identity and skeleton for resources emitted into the same enemy ARC.
struct Monster<'a> {
    tag: &'a str,
    rig: &'a Rig,
    source: &'a str,
    species: u8,
}

/// Convert a monster with the standard CLI arguments and explicit content build extensions.
pub fn run(extensions: Extensions) -> Result<()> {
    let mut primary = Some(extensions);
    run_entities(|_| Ok(primary.take().unwrap_or_default()))
}

/// Each actor has its own source, native callbacks and generated bindings.
pub fn run_entities(mut extensions: impl FnMut(&str) -> Result<Extensions>) -> Result<()> {
    let args = Args::parse();
    for (role, entity) in monster_port::load(&args.profile)? {
        let output = if role == "body" {
            args.output.clone()
        } else {
            args.output
                .with_file_name(format!("{}.arc", entity.target.tag()))
        };
        ensure!(
            role == "body" || output != args.output,
            "entity overwrites primary output"
        );
        build(&args, entity, &role, &output, extensions(&role)?)
            .with_context(|| format!("convert {role}"))?;
    }
    Ok(())
}

fn build(
    args: &Args,
    entity: Entity,
    role: &str,
    output_path: &Path,
    extensions: Extensions,
) -> Result<()> {
    ensure!(
        extensions.combat.is_none() || entity.combat.is_some(),
        "native attacks require [combat] with an EMD rank"
    );
    let gathering = monster_port::gathering::Gathering::load(&args.profile, role, 20000..=39999)?;
    let has_tail = gathering.as_ref().is_some_and(|g| g.has_tail());
    let (pac_path, species) = resolve_source(&entity.source)?;
    let elf = args.vita.as_deref().map(fs::read).transpose()?;
    let image = elf.as_deref().map(Vita::new).transpose()?;
    let vita = image.as_ref();
    let em = format!("em{:03}", entity.target.base);
    let em_var = entity.target.tag();
    let dir = format!(r"enemy\{em}\{em_var}");
    let pac = pac::decode(fs::read(args.dat.join(&pac_path)).with_context(|| pac_path)?)?;
    let pair = pac::member(&pac, 0)?;
    let geometry = pac::member(&pair, 0)?;
    let f = Fmod::parse(&geometry)?;
    let rig = Rig::parse(&pac::member(&pair, 1)?)?;
    let mut groups = f
        .objects()
        .enumerate()
        .map(|(i, o)| mesh(o, &rig).with_context(|| format!("model object {i}")))
        .collect::<Result<Vec<_>>>()?;
    let tail_object = has_tail
        .then(|| tail::detached_object(&rig, &groups))
        .transpose()?;
    let detached = tail_object.as_slice();
    let detached_mesh = tail_object.map(|index| groups.remove(index));
    ensure!(!groups.is_empty(), "no body objects remain");
    let bones = rig
        .joints
        .iter()
        .map(|b| {
            Ok(Bone {
                parent: b.parent.map(u8::try_from).transpose()?,
                local: b.local,
                world: b.world,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let textures = pac::member(&pac, 1)?;
    let images = f.textures().collect::<Vec<_>>();
    let image_count = u32::from_le_bytes(
        textures
            .get(..4)
            .context("truncated image directory")?
            .try_into()?,
    ) as usize;
    let mut materials = Vec::new();
    for (i, mat) in f.materials().enumerate() {
        let &[idx] = mat.texture_indices.as_slice() else {
            anyhow::bail!("expected one texture for material {i}")
        };
        let image = images
            .get(idx as usize)
            .context("invalid texture reference")?
            .image_id as usize;
        ensure!(image < image_count, "missing material texture");
        materials.push(mrl::Material {
            name: format!("{em_var}_{i:02}"),
            albedo: image,
            cutout: false,
        });
    }
    let motion = motion::convert(&pac::member(&pac, 2)?, &rig, entity.combat.is_some())?;
    // A PAC-only export may have no sound installation. A playable plugin
    // requires its source banks and must not silently lose them.
    let audio = motion.is_some()
        && (extensions.needs_sound() || args.dat.join("sound/em999.snd").try_exists()?);
    let mut attack_bindings = String::new();
    let native = extensions
        .combat
        .map(|load| {
            load(
                vita.context("native combat requires --vita")?,
                &mut attack_bindings,
            )
        })
        .transpose()?;
    let tables = MonsterTables::load(
        entity.combat.map(|_| species),
        &args.dat,
        native.as_ref(),
        audio,
    )?;
    let plan = extensions
        .appearance
        .map(|build| {
            build(&appearance::Source::new(
                vita.context("native appearance requires --vita")?,
                &tables,
                species,
                &f,
            )?)
        })
        .transpose()?;
    let layout = appearance::build(plan, &f, detached, &mut groups, &mut materials, image_count)?;
    let mut assets = Vec::new();
    let mut paths = Vec::new();
    let mut min_alpha = Vec::new();
    for i in 0..image_count {
        let mut img = image::decode(&pac::member(&textures, i)?)?;
        if layout.inverse_images.contains(&i) {
            for pixel in img.rgba.as_chunks_mut::<4>().0 {
                for channel in &mut pixel[..3] {
                    *channel = 255 - *channel;
                }
                pixel[3] = 255;
            }
        }
        let name = format!(r"{dir}\tex\{em_var}_{i:02}");
        let alpha = img.rgba.chunks_exact(4).map(|pixel| pixel[3]);
        min_alpha.push(alpha.min().unwrap_or(255));
        paths.push(name.clone());
        assets.push(Asset {
            name,
            kind: arc::TEXTURE,
            data: tex::rgba8(img.width, img.height, &img.rgba)?,
        });
    }
    let specular = paths.len();
    let black = format!(r"{dir}\tex\black");
    paths.push(black.clone());
    assets.push(Asset {
        name: black,
        kind: arc::TEXTURE,
        data: tex::rgba8(4, 4, &[0, 0, 0, 255].repeat(16))?,
    });
    for (index, mat) in materials.iter_mut().enumerate() {
        let uses_alpha = layout
            .blends
            .get(&(index as u32))
            .is_some_and(|mode| mode.uses_source_alpha());
        mat.cutout = min_alpha[mat.albedo] < if uses_alpha { 255 } else { 128 };
    }
    // Extract the two GU static-albedo shader layouts. Paths, texture references
    // and material rows are rebuilt for each Frontier mesh.
    let template = |archive: &str, path: &str| -> Result<Vec<u8>> {
        let data = fs::read(args.romfs.join("nativeNX/arc").join(archive))?;
        arc::entries(&data)?
            .into_iter()
            .find(|e| e.kind == arc::MATERIAL && e.name == path)
            .with_context(|| format!("missing GU material template {path}"))?
            .unpack()
    };
    let diffuse = template("weapon/w00/005.arc", r"weapon\w00\two005\two005")?;
    let name = format!(r"{dir}\mod\{em_var}");
    let unlit = (!layout.inverse_images.is_empty())
        .then(|| template("stage/m02d/a00.arc", r"stage\m02d\m02a00d\m02a00d"))
        .transpose()?;
    let mut maps = mrl::SkinMaps::new(&diffuse);
    maps.diffuse = layout.diffuse;
    let mut material = mrl::encode_skin_with_maps(
        &diffuse,
        &paths,
        &materials,
        specular,
        &layout.blends,
        unlit.as_deref(),
        (!maps.diffuse.is_empty()).then_some(&maps),
    )?;
    for (&index, &keys) in &layout.opacity {
        mrl::animate_opacity(&mut material, index, keys)?;
    }
    let names = materials.iter().map(|m| m.name.clone()).collect::<Vec<_>>();
    assets.push(Asset {
        name: name.clone(),
        kind: arc::MATERIAL,
        data: material.clone(),
    });
    let ids = (0..bones.len())
        .map(u8::try_from)
        .collect::<Result<Vec<_>, _>>()?;
    let body =
        model::encode_layered_skin(&bones, &groups, &names, &ids, &layout.draws, &layout.layers)?;
    assets.push(Asset {
        name: name.clone(),
        kind: arc::MODEL,
        data: body,
    });
    let monster = Monster {
        tag: &em_var,
        rig: &rig,
        source: &entity.source,
        species,
    };
    // Both gathering and motion audio use the same file and pointer space.
    let mhfdat = if gathering.is_some() || audio {
        pac::decode(fs::read(args.dat.join("mhfdat.bin")).context("read mhfdat.bin")?)?
    } else {
        Vec::new()
    };
    let tail_offset = if let Some(gathering) = &gathering {
        carve::assets(&monster, gathering, &layout.breaks, &mhfdat, &mut assets)?
    } else {
        if !layout.breaks.is_empty() {
            monster_port::carve::CarveGeometry::default().assets(
                &em_var,
                &Default::default(),
                &layout.breaks,
                &mut assets,
            )?;
        }
        None
    };
    let mut tail_bindings = String::new();
    if let Some(detached) = detached_mesh {
        let offset = tail_offset.context("missing tail carve offset")?;
        let vita = vita.context("tail joint requires --vita")?;
        let joint = u16::from_le_bytes(
            *vita
                .at(body_descriptor(species) + 34)?
                .first_chunk()
                .context("short sever joint")?,
        );
        // 81F9189E uses the standard sever joint when the descriptor is zero.
        let joint = if joint == 0 { 43 } else { joint };
        let joint = *rig.by_id.get(&joint).context("missing tail joint")?;
        ensure!(joint < 255, "unrepresentable tail joint");
        tail_bindings.push_str(&format!(
            "pub const TAIL_JOINT: u8 = {joint};\npub const TAIL_CARVE_OFFSET: [i16; 3] = {offset:?};\n"
        ));
        tail::model_assets(&name, detached, &names, material, offset, &mut assets)?;
    }
    let clips = if let Some((lmt, clips)) = motion {
        assets.push(Asset {
            name: format!(r"{dir}\mot\fz_pose"),
            kind: arc::MOTION,
            data: lmt,
        });
        clips
    } else {
        ensure!(
            !extensions.needs_sound() && entity.combat.is_none() && !has_tail,
            "empty MOT directory cannot supply monster actions"
        );
        eprintln!("MOT directory contains no motions, exporting model without a body LMT");
        motion::Clips::new()
    };
    if has_tail {
        assets.push(tail::motion(&em_var)?);
    }
    let motion_end = assets.len();
    if let Some(params) = &entity.combat {
        attack_bindings.push_str(&combat::convert(
            &monster,
            params,
            native,
            has_tail,
            extensions.body_gate,
            vita.context("combat conversion requires --vita")?,
            &tables,
            &mut assets,
        )?);
    }
    let particle_bindings = effects::convert(
        &extensions,
        &tables,
        &pac,
        args,
        vita,
        &monster,
        &mut assets,
    )?;
    let mut program = behavior::Program::default();
    if let Some(build) = extensions.behavior {
        program = build(&behavior::Source {
            vita: vita.context("behavior requires --vita")?,
            elf: args.vita.as_deref().context("behavior requires --vita")?,
            emd: &tables.emd,
            species,
            rank: entity.combat.as_ref().map(|params| params.rank),
        })?;
        program.validate_motions(&clips)?;
        // Keep motion-bound commands next to the LMT and standalone scripts last.
        let index = if program.motions.is_empty() {
            assets.len()
        } else {
            motion_end
        };
        assets.insert(
            index,
            Asset {
                name: format!(r"enemy\cmd_tbl\{em_var}_cmdtbl"),
                kind: arc::COMMAND,
                data: program.encode()?,
            },
        );
    }
    if entity.combat.is_some() {
        assets.extend(monster_port::empty_area_tables(&args.romfs, entity.target)?);
    }
    let mut bindings = bindings::encode(entity.target, &assets, &program.motions)?;
    bindings.push_str(&program.bindings);
    bindings.push_str(&layout.bindings);
    bindings.push_str(&tail_bindings);
    bindings.push_str(&attack_bindings);
    bindings.push_str(&particle_bindings);
    if audio {
        bindings.push_str(&sound::convert(
            &monster,
            &args.dat,
            &tables.emd,
            &mhfdat,
            &clips,
            &extensions,
            &mut assets,
        )?);
    }
    let output = monster_port::encode_arc(&assets)?;
    publish(output_path, &output, &bindings)
        .with_context(|| format!("publish {}", output_path.display()))?;
    println!(
        "{} objects, {} bones, {} materials, {image_count} images, {} populated motion slots",
        groups.len(),
        bones.len(),
        names.len(),
        clips.len()
    );
    Ok(())
}
