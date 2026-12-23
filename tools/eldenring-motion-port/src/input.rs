use anyhow::{Context, Result, bail, ensure};
use binrw::BinRead;
use clap::Args;
use eldenring_motion_port::{Clip, Hunter};
use eldenring_resource::{
    bnd4::Binder,
    dcx::{Dcx, Header},
    hkx::{
        Compendium, Hkx,
        animation::{Binding, Container, SplineAnimation},
    },
};
use mhgu_resource::arc;
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};

const LIMIT: usize = 512 << 20;

#[derive(Args)]
pub struct Inputs {
    /// Main and split ANIBND[.DCX] or loose HKX and compendium files.
    #[arg(required_unless_present = "bdt", value_name = "INPUT")]
    files: Vec<PathBuf>,
    /// Read unencrypted DCX records at known byte offsets.
    #[arg(long, requires = "offsets")]
    bdt: Option<PathBuf>,
    #[arg(long = "offset", requires = "bdt", value_name = "DECIMAL")]
    offsets: Vec<u64>,
}

fn read(path: &Path) -> Result<Vec<u8>> {
    let mut bytes = vec![];
    File::open(path)?
        .take(LIMIT as u64 + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= LIMIT, "input exceeds 512 MiB");
    Ok(bytes)
}

fn record(file: &mut File, offset: u64) -> Result<Vec<u8>> {
    file.seek(SeekFrom::Start(offset))?;
    let header = Header::read(file)?;
    let size = Dcx::HEADER_SIZE + header.packed_size as usize;
    ensure!(size <= LIMIT, "DCX record exceeds 512 MiB");
    file.seek(SeekFrom::Start(offset))?;
    let mut bytes = Vec::new();
    file.take(size as u64).read_to_end(&mut bytes)?;
    ensure!(bytes.len() == size, "truncated DCX record");
    Ok(bytes)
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
    name: String,
    bytes: Vec<u8>,
}

impl Inputs {
    pub fn check_output(&self, body: &Path, config: &Path, output: &Path) -> Result<()> {
        if output.try_exists()? {
            let dest = output.canonicalize()?;
            for path in self
                .files
                .iter()
                .chain(&self.bdt)
                .map(PathBuf::as_path)
                .chain([body, config])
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

    pub fn load(&self, clips: &[Clip]) -> Result<Vec<Tag>> {
        let mut files = Vec::new();
        let mut remaining = LIMIT;
        for path in &self.files {
            let name = path
                .file_name()
                .and_then(|p| p.to_str())
                .context("invalid file name")?;
            let data = read(path).with_context(|| path.display().to_string())?;
            collect(&mut files, &mut remaining, name, data, clips)
                .with_context(|| path.display().to_string())?;
        }
        if let Some(path) = &self.bdt {
            let mut file = File::open(path).with_context(|| path.display().to_string())?;
            for &offset in &self.offsets {
                record(&mut file, offset)
                    .and_then(|bytes| collect(&mut files, &mut remaining, "DCX", bytes, clips))
                    .with_context(|| format!("{} at {offset}", path.display()))?;
            }
        }
        ensure!(!files.is_empty(), "no HKX resources found");
        Ok(files)
    }
}

fn collect(
    files: &mut Vec<Tag>,
    remaining: &mut usize,
    name: &str,
    data: Vec<u8>,
    clips: &[Clip],
) -> Result<()> {
    let bytes = if data.starts_with(b"DCX\0") {
        Dcx::parse(&data)?.unpack(LIMIT)?
    } else {
        data
    };
    if bytes.starts_with(b"BND4") {
        for member in Binder::parse(&bytes)?.members {
            let path = member.path();
            let name = path.rsplit(['/', '\\']).next().unwrap_or(&path);
            let lower = name.to_ascii_lowercase();
            if lower.ends_with(".compendium")
                || lower == "skeleton.hkx"
                || lower.ends_with(".hkx")
                    && (clips.is_empty()
                        || clips.iter().any(|clip| clip.hkx.eq_ignore_ascii_case(name)))
            {
                let bytes = member
                    .unpack(*remaining)
                    .with_context(|| path.clone())?
                    .into_owned();
                *remaining -= bytes.len();
                files.push(Tag {
                    name: name.to_owned(),
                    bytes,
                });
            }
        }
    } else {
        *remaining = remaining
            .checked_sub(bytes.len())
            .context("selected data exceeds 512 MiB")?;
        files.push(Tag {
            name: name.into(),
            bytes,
        });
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
