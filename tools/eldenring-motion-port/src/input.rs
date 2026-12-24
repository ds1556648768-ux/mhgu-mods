use anyhow::{Context, Result, bail, ensure};
use binrw::BinRead;
use clap::Args;
use eldenring_motion_port::{Clip, Hunter, pack};
use eldenring_resource::{
    asset_name,
    dcx::read_record,
    hkx::{
        Compendium, Hkx,
        animation::{Binding, Container, SplineAnimation},
    },
    regulation,
    sound::Riff,
    vfs,
};
use mhgu_resource::{arc, particle};
use std::{
    collections::BTreeMap,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};

const LIMIT: usize = 512 << 20;

#[derive(Args)]
#[command(group(clap::ArgGroup::new("bdt_selector").multiple(true)))]
pub struct Inputs {
    /// BND4[.DCX] archives or individual resources.
    #[arg(required_unless_present = "bdt", value_name = "INPUT")]
    files: Vec<PathBuf>,
    /// Read members by game path (via companion .bhd) or plain DCX records by byte offset.
    #[arg(long, requires = "bdt_selector")]
    bdt: Option<PathBuf>,
    #[arg(
        long = "offset",
        group = "bdt_selector",
        requires = "bdt",
        value_name = "DECIMAL"
    )]
    offsets: Vec<u64>,
    /// Game-relative archive paths to read from --bdt using its companion .bhd index.
    #[arg(
        long = "path",
        group = "bdt_selector",
        requires = "bdt",
        value_name = "GAME_PATH"
    )]
    paths: Vec<String>,
}

fn read(path: &Path) -> Result<Vec<u8>> {
    Ok(vfs::read(&vfs::physical_file(path)?, LIMIT)?)
}

pub fn body(path: &Path) -> Result<Hunter> {
    let bytes = read(path)?;
    if !bytes.starts_with(b"ARC\0") {
        return Ok(Hunter::from_mod(&bytes)?);
    }
    let mut models = arc::entries(&bytes)?
        .into_iter()
        .filter(|e| e.kind == arc::MODEL);
    let model = models.next().context("missing MOD in ARC")?;
    ensure!(models.next().is_none(), "provide one hunter body MOD");
    Ok(Hunter::from_mod(&model.unpack()?)?)
}

pub struct Tag {
    pub name: String,
    pub bytes: Vec<u8>,
}

pub fn templates(plan: &pack::Plan, romfs: Option<PathBuf>) -> Result<pack::Templates> {
    let mut templates = pack::Templates::default();
    let geometry = plan.model.as_ref().is_some_and(|m| !m.sockets_only);
    if !geometry && plan.effects.is_empty() {
        return Ok(templates);
    }
    let root = romfs
        .or_else(|| std::env::var_os("MHGU_ROMFS").map(PathBuf::from))
        .context("model and effect export needs --romfs or MHGU_ROMFS")?
        .join("nativeNX/arc");
    let archive =
        |path: &str| read(&root.join(path)).with_context(|| root.join(path).display().to_string());
    let get = |data: &[u8], kind: u32, name: &str| {
        arc::entries(data)?
            .into_iter()
            .find(|e| e.name == name && e.kind == kind)
            .with_context(|| format!("missing GU template {name}"))?
            .unpack()
    };
    if geometry {
        templates.skin = get(
            &archive("weapon/w00/005.arc")?,
            arc::MATERIAL,
            r"weapon\w00\two005\two005",
        )?;
        templates.normal = get(
            &archive("enemy/em023_00.arc")?,
            arc::MATERIAL,
            r"enemy\em023\em023_00\mod\em023_00",
        )?;
    }
    if !plan.effects.is_empty() {
        let data = archive("player/quest/w00.arc")?;
        let name = r"effect\pl\w00\w00_000";
        let pel = get(&data, particle::PEL, r"effect\pel\pl\w00_000")?;
        let efl = get(&data, particle::EFL, name)?;
        templates.particles = Some(particle::Template::read(&pel, name, &efl)?);
    }
    Ok(templates)
}

impl Inputs {
    pub fn check_output(&self, body: Option<&Path>, config: &Path, output: &Path) -> Result<()> {
        if output.try_exists()? {
            let dest = output.canonicalize()?;
            let bhd = self
                .bdt
                .as_ref()
                .filter(|_| !self.paths.is_empty())
                .map(|p| p.with_extension("bhd"));
            for path in self
                .files
                .iter()
                .chain(&self.bdt)
                .chain(&bhd)
                .map(PathBuf::as_path)
                .chain(body)
                .chain([config])
            {
                ensure!(
                    path.canonicalize()? != dest,
                    "output would overwrite input {}",
                    path.display()
                );
            }
        }
        Ok(())
    }

    pub fn load(&self, clips: &[Clip], plan: Option<&pack::Plan>) -> Result<Vec<Tag>> {
        let mut files = Vec::new();
        let mut remaining = LIMIT;
        for path in &self.files {
            let input = vfs::physical_file(path)?;
            let name = input.filename();
            let streams: BTreeMap<_, _> = plan
                .into_iter()
                .flat_map(|p| &p.sounds)
                .filter(|s| s.file.eq_ignore_ascii_case(&name))
                .filter_map(|s| Some((s.offset?, s.input_name())))
                .collect();
            if !streams.is_empty() {
                let mut source = input
                    .open_file()
                    .with_context(|| path.display().to_string())?;
                for (offset, name) in streams {
                    let bytes = read_wem(&mut source, offset, &mut remaining)
                        .with_context(|| format!("{} at {offset}", path.display()))?;
                    files.push(Tag { name, bytes });
                }
                continue;
            }
            let data = vfs::read(&input, LIMIT).with_context(|| path.display().to_string())?;
            collect(&mut files, &mut remaining, &name, data, clips, plan)
                .with_context(|| path.display().to_string())?;
        }
        if let Some(path) = &self.bdt {
            let data = vfs::physical_file(path)?;
            if !self.paths.is_empty() {
                let bhd_path = path.with_extension("bhd");
                let index = vfs::physical_file(&bhd_path)?;
                let refs: Vec<&str> = self.paths.iter().map(String::as_str).collect();
                let tree = vfs::archive(&index, &data, &refs, LIMIT)
                    .with_context(|| bhd_path.display().to_string())?;
                for game_path in &self.paths {
                    let context = || format!("{} :: {game_path}", path.display());
                    let member = tree.join(game_path.trim_start_matches(['/', '\\']))?;
                    ensure!(member.exists()?, "missing BHD5 path {game_path}");
                    let bytes = vfs::read(&member, LIMIT).with_context(context)?;
                    collect(&mut files, &mut remaining, game_path, bytes, clips, plan)
                        .with_context(context)?;
                }
            }
            if !self.offsets.is_empty() {
                let mut file = data
                    .open_file()
                    .with_context(|| path.display().to_string())?;
                for &offset in &self.offsets {
                    let context = || format!("{} at {offset}", path.display());
                    let bytes = read_record(&mut file, offset, LIMIT).with_context(context)?;
                    collect(
                        &mut files,
                        &mut remaining,
                        &offset.to_string(),
                        bytes,
                        clips,
                        plan,
                    )
                    .with_context(context)?;
                }
            }
        }
        ensure!(!files.is_empty(), "no matching resources found");
        Ok(files)
    }
}

fn read_wem(file: &mut (impl Read + Seek), offset: u64, remaining: &mut usize) -> Result<Vec<u8>> {
    file.seek(SeekFrom::Start(offset))?;
    let riff = Riff::read(file)?;
    let size = riff.size as usize + 8;
    *remaining = remaining
        .checked_sub(size)
        .context("selected data exceeds 512 MiB")?;
    let mut bytes = vec![0; size];
    file.seek(SeekFrom::Start(offset))?;
    file.read_exact(&mut bytes)?;
    Ok(bytes)
}

// Large binders may contain thousands of unrelated cues or parameter tables.
// Material and texture references only become available after parsing FLVER/FXR.
fn selected(plan: &pack::Plan, name: &str) -> bool {
    let named = |other: &str| other.eq_ignore_ascii_case(name);
    let surfaces = plan.model.as_ref().is_some_and(|m| !m.sockets_only);
    match name.rsplit('.').next() {
        Some("dds" | "tpf") => surfaces || !plan.effects.is_empty(),
        Some("matbin") => surfaces,
        Some("flver") => plan.model.as_ref().is_some_and(|m| named(&m.file)),
        Some("fxr") => plan.effects.iter().any(|e| named(&e.file)),
        Some("tae") => plan.timelines.iter().any(|t| named(&t.file)),
        Some("param") => plan
            .combat
            .as_ref()
            .is_some_and(|c| named(&c.attacks) || c.behavior.as_deref().is_some_and(named)),
        Some("wem" | "bnk") => plan.sounds.iter().any(|s| named(&s.file)),
        Some("moaei") => plan
            .sounds
            .iter()
            .any(|s| s.event.as_ref().is_some_and(|e| named(&e.file))),
        _ => false,
    }
}

fn collect(
    files: &mut Vec<Tag>,
    remaining: &mut usize,
    name: &str,
    mut data: Vec<u8>,
    clips: &[Clip],
    plan: Option<&pack::Plan>,
) -> Result<()> {
    if name.eq_ignore_ascii_case("regulation.bin")
        && !data.starts_with(b"DCX\0")
        && !data.starts_with(b"BND4")
    {
        data = regulation::decrypt(&data)?;
    }
    let bytes = vfs::unpack(data, LIMIT)?;
    if bytes.starts_with(b"BND4") {
        let root = vfs::mount_binder(bytes, *remaining)?;
        for member in root.walk_dir()? {
            let member = member?;
            let name = member.filename();
            let lower = name.strip_suffix(".dcx").unwrap_or(&name);
            let motion = (plan.is_none() || !clips.is_empty())
                && (lower.ends_with(".compendium")
                    || lower == "skeleton.hkx"
                    || lower.ends_with(".hkx")
                        && (clips.is_empty()
                            || clips
                                .iter()
                                .any(|clip| clip.hkx.eq_ignore_ascii_case(lower))));
            if (motion || plan.is_some_and(|p| selected(p, lower))) && member.is_file()? {
                let bytes = vfs::read_asset(&member, *remaining)
                    .with_context(|| member.as_str().to_owned())?;
                *remaining -= bytes.len();
                files.push(Tag {
                    name: lower.to_owned(),
                    bytes,
                });
            }
        }
    } else {
        *remaining = remaining
            .checked_sub(bytes.len())
            .context("selected data exceeds 512 MiB")?;
        let base = name
            .rsplit_once('.')
            .filter(|(_, ext)| ext.eq_ignore_ascii_case("dcx"))
            .map_or(name, |p| p.0);
        // A loose DCX selected by offset has no directory or filename.
        let mut name = base.to_owned();
        if plan.is_some() && !base.contains('.') {
            name.push_str(match bytes.get(..4) {
                Some(b"FLVE") => ".flver",
                Some(b"TPF\0") => ".tpf",
                Some(b"DDS ") => ".dds",
                Some(b"MAB\0") => ".matbin",
                Some(b"TAE ") => ".tae",
                Some(b"FXR\0") => ".fxr",
                Some(b"RIFF") => ".wem",
                Some(b"BKHD") => ".bnk",
                Some(b"AEI\0") => ".moaei",
                _ => "",
            });
        }
        files.push(Tag { name, bytes });
    }
    Ok(())
}

pub struct Resource<'a> {
    pub name: &'a str,
    pub container: Container<'a>,
}

impl<'a> Resource<'a> {
    pub fn parse(files: &'a [Tag]) -> Result<Vec<Self>> {
        let mut tables = vec![];
        let mut hkx = vec![];
        for file in files {
            match file.bytes.get(4..8) {
                Some(b"TCM0") => {
                    tables.push(Compendium::parse(&file.bytes).with_context(|| file.name.clone())?)
                }
                Some(b"TAG0") => hkx.push(file),
                _ if asset_name(&file.name).is_some() => continue,
                _ => bail!("{} is not a TAG0 or TCM0 file", file.name),
            }
        }
        ensure!(!hkx.is_empty(), "missing HKX files");
        hkx.into_iter()
            .map(|file| {
                let container = Hkx::parse(&file.bytes, &tables)
                    .and_then(|h| h.animation_container())
                    .with_context(|| file.name.clone())?;
                Ok(Self {
                    name: &file.name,
                    container,
                })
            })
            .collect()
    }

    pub fn binding(&self, item: u64) -> Result<&Binding<'a>> {
        let mut matches = self
            .container
            .bindings
            .iter()
            .filter(|b| b.header.animation == item);
        let result = matches
            .next()
            .with_context(|| format!("{} item {item} has no binding", self.name))?;
        ensure!(
            matches.next().is_none(),
            "{} item {item} has multiple bindings",
            self.name
        );
        Ok(result)
    }
}

pub fn select<'a>(
    resources: &'a [Resource<'a>],
    clip: &Clip,
) -> Result<(&'a SplineAnimation<'a>, &'a Binding<'a>)> {
    let mut matches = resources
        .iter()
        .filter(|r| r.name.eq_ignore_ascii_case(&clip.hkx))
        .flat_map(|r| r.container.animations.iter().map(move |a| (r, a)))
        .filter(|(_, a)| clip.item.is_none_or(|id| id == a.item));
    let (resource, animation) = matches
        .next()
        .with_context(|| format!("missing animation {} item {:?}", clip.hkx, clip.item))?;
    ensure!(
        matches.next().is_none(),
        "ambiguous animation {} item {:?}",
        clip.hkx,
        clip.item
    );
    Ok((animation, resource.binding(animation.item)?))
}
