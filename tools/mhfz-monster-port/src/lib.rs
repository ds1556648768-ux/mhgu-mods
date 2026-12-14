//! Convert a profile-selected standard-detail Frontier monster to GU 1.4.
pub mod appearance;
pub mod behavior;
mod bindings;
mod combat;
mod effects;
mod gathering;
mod motion;
mod sound;
mod tail;
mod vita;

pub use combat::{ActionRow, Attack, Combat, LegacyStrikes, MonsterTables, ShellRow};
pub use effects::ParticleBank;
pub use mhf_resource::rig::Rig;
pub use mhfz2mhgu::effects::native::{Blend, Compiler as ParticleCompiler, ModelParticle};
pub use vita::Vita;

use anyhow::{Context, Result, ensure};
use clap::Parser;
use glam::{Vec2, Vec3};
use mhf_resource::{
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
    pub prepare_particles: Option<PrepareParticles>,
    pub particles: Option<ExtraParticles>,
    /// Primary MOT clips whose type-2 particle events the plugin consumes.
    pub motion_effect_clips: &'static [u16],
    /// Native variant selected by the species' sound loader, empty for standard banks.
    pub sound_bank_suffix: &'static str,
    /// Descriptor index in the alternate mhfdat motion-sound directory (81D93642).
    pub motion_sound_table: Option<u16>,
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
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Profile {
    target: u8,
    #[serde(default)]
    target_variant: u8,
    pac: String,
    tail: Option<tail::Profile>,
    motion_groups: Option<Vec<usize>>,
    #[serde(default)]
    root_motion: bool,
    #[serde(default)]
    empty_area_tables: bool,
    quest: Option<combat::Quest>,
}

// 8168ED54's standard 40-byte body row and the independent ten-word
// directory used for selection distances and the sever rule.
fn body_descriptor(species: u8) -> u32 {
    0x8257ddf4 + 40 * u32::from(species)
}
fn species_tables(species: u8) -> u32 {
    0x8257f99c + 40 * u32::from(species)
}

impl Profile {
    fn source_species(&self) -> Result<u8> {
        let stem = Path::new(&self.pac).file_stem().and_then(|s| s.to_str());
        let digits = stem
            .and_then(|s| s.strip_prefix("em"))
            .filter(|s| s.as_bytes().get(3).is_none_or(|c| !c.is_ascii_digit()))
            .and_then(|s| s.get(..3))
            .filter(|s| s.bytes().all(|c| c.is_ascii_digit()))
            .context("source tables require a standard Frontier emNNN monster PAC name")?;
        Ok(digits.parse()?)
    }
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
    profile: &'a Profile,
}

/// Convert a monster with the standard CLI arguments and explicit content build extensions.
pub fn run(extensions: Extensions) -> Result<()> {
    let args = Args::parse();
    let profile: Profile = toml::from_str(
        &fs::read_to_string(&args.profile)
            .with_context(|| format!("read profile {}", args.profile.display()))?,
    )
    .with_context(|| format!("parse profile {}", args.profile.display()))?;
    ensure!(
        extensions.combat.is_none() || profile.quest.is_some(),
        "native attacks require [quest]"
    );
    ensure!(profile.target != 0, "invalid target species ID");
    ensure!(profile.target_variant <= 15, "invalid target variant ID");
    let gathering = gathering::load(&args.profile, profile.tail.is_some())?;
    let elf = args.vita.as_deref().map(fs::read).transpose()?;
    let image = elf.as_deref().map(Vita::new).transpose()?;
    let vita = image.as_ref();
    let em = format!("em{:03}", profile.target);
    let em_var = format!("{em}_{:02}", profile.target_variant);
    let dir = format!(r"enemy\{em}\{em_var}");
    let pac =
        pac::decode(fs::read(args.dat.join(&profile.pac)).with_context(|| profile.pac.clone())?)?;
    let pair = pac::member(&pac, 0)?;
    let geometry = pac::member(&pair, 0)?;
    let f = Fmod::parse(&geometry)?;
    let rig = Rig::parse(&pac::member(&pair, 1)?)?;
    let object_count = f.objects().count();
    let tail_object = profile.tail.as_ref().map(|tail| tail.object);
    let detached = tail_object.as_slice();
    ensure!(
        tail_object.is_none_or(|index| index < object_count),
        "invalid detached tail object"
    );
    ensure!(object_count > detached.len(), "no body objects remain");
    let mut groups = f
        .objects()
        .enumerate()
        .filter(|(i, _)| !detached.contains(i))
        .map(|(i, o)| mesh(o, &rig).with_context(|| format!("model object {i}")))
        .collect::<Result<Vec<_>>>()?;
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
    let plan = extensions
        .appearance
        .map(|build| {
            build(&appearance::Source::new(
                vita.context("native appearance requires --vita")?,
                profile.source_species()?,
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
    let mut material = mrl::encode_skin(
        &diffuse,
        &paths,
        &materials,
        specular,
        &layout.blends,
        unlit.as_deref(),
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
        profile: &profile,
    };
    let motion = motion::convert(&pac::member(&pac, 2)?, &rig, &profile)?;
    // A PAC-only export may have no sound installation. A playable plugin
    // requires its source banks and must not silently lose them.
    let audio = motion.is_some()
        && (extensions.needs_sound() || args.dat.join("sound/em999.snd").try_exists()?);
    // Both gathering and motion audio use the same file and pointer space.
    let mhfdat = if gathering.is_some() || audio {
        pac::decode(fs::read(args.dat.join("mhfdat.bin")).context("read mhfdat.bin")?)?
    } else {
        Vec::new()
    };
    let tail_offset = if let Some(gathering) = &gathering {
        gathering::assets(&monster, gathering, &mhfdat, &mut assets)?
    } else {
        None
    };
    let mut tail_bindings = String::new();
    if let Some(tail) = &profile.tail {
        let offset = tail_offset.context("missing tail carve offset")?;
        let vita = vita.context("tail joint requires --vita")?;
        let joint = u16::from_le_bytes(
            *vita
                .at(body_descriptor(profile.source_species()?) + 34)?
                .first_chunk()
                .context("short sever joint")?,
        );
        let joint = *rig.by_id.get(&joint).context("missing tail joint")?;
        ensure!(joint < 255, "unrepresentable tail joint");
        tail_bindings.push_str(&format!(
            "pub const TAIL_JOINT: u8 = {joint};\npub const TAIL_CARVE_OFFSET: [i16; 3] = {offset:?};\n"
        ));
        let detached = f
            .objects()
            .nth(tail.object)
            .context("missing detached tail")?;
        tail::model_assets(
            &name,
            mesh(detached, &rig)?,
            &names,
            material,
            offset,
            &mut assets,
        )?;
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
            !extensions.needs_sound() && profile.quest.is_none() && profile.tail.is_none(),
            "empty MOT directory cannot supply monster actions"
        );
        eprintln!("MOT directory contains no motions, exporting model without a body LMT");
        motion::Clips::new()
    };
    if profile.tail.is_some() {
        assets.push(tail::motion(&em_var)?);
    }
    let motion_end = assets.len();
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
    let tables = MonsterTables::load(&profile, &args.dat, native.as_ref(), audio)?;
    if profile.quest.is_some() {
        attack_bindings.push_str(&combat::convert(
            &profile,
            native,
            &em_var,
            &rig,
            vita.context("quest combat requires --vita")?,
            &tables,
            &mut assets,
        )?);
    }
    let particle_bindings = effects::convert(
        &extensions,
        &tables,
        &pac,
        &args,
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
            species: profile.source_species()?,
            rank: profile.quest.as_ref().map(|quest| quest.rank),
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
    if profile.empty_area_tables {
        // GU 4BEFC binds slots 40..44 only as a complete set. On maps with
        // patrol data 5B508 queries the species table even for stationary hunts.
        let source = fs::read(args.romfs.join("nativeNX/arc/enemy/em013_00.arc"))?;
        let entries = arc::entries(&source)?;
        for &(dir, kind, _) in bindings::AREA_TABLES {
            let path = format!(r"enemy\{dir}\em013_00");
            let entry = entries
                .iter()
                .find(|e| e.kind == kind && e.name == path)
                .with_context(|| format!("missing GU area template {path}"))?;
            assets.push(Asset {
                name: format!(r"enemy\{dir}\{em_var}"),
                kind,
                data: entry.unpack()?,
            });
        }
    }
    let mut bindings = bindings::encode(
        profile.target,
        profile.target_variant,
        &assets,
        &program.motions,
    )?;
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
    let output = arc::encode(&assets)?;
    for (entry, source) in arc::entries(&output)?.into_iter().zip(&assets) {
        ensure!(
            entry.name == source.name
                && entry.kind == source.kind
                && entry.unpack()? == source.data,
            "ARC round trip failed"
        );
    }
    publish(&args.output, &output, &bindings)
        .with_context(|| format!("publish {}", args.output.display()))?;
    println!(
        "{} objects, {} bones, {} materials, {image_count} images, {} populated motion slots",
        groups.len(),
        bones.len(),
        names.len(),
        clips.len()
    );
    Ok(())
}
