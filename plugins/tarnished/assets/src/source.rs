//! EquipParamWeapon 4050000 (Starscourge Greatsword) and 4080000 (Ruins Greatsword).
//! Reads player motion binders, weapon parts, and retail common FXR archives.
use crate::motion::motion_files;
use anyhow::{Context, Result};
use eldenring_resource::{
    bhd5::Bhd5Error,
    hkx::{Compendium, Hkx},
    tae::Tae,
    vfs::{self, FileError, OverlayFS, VfsPath},
};
use std::collections::BTreeMap;

const LIMIT: usize = 512 << 20;
const STARSCOURGE_PART: &str = "parts/wp_a_0454.partsbnd.dcx";
const RUINS_PART: &str = "parts/wp_a_0623.partsbnd.dcx";
const COMMON_SFX: &str = "sfx/sfxbnd_commoneffects.ffxbnd.dcx";

const DATA0_PATHS: &[&str] = &[STARSCOURGE_PART, RUINS_PART, COMMON_SFX];

// Data3 stores path IDs. Select the actual clips by their names inside each
// binder, independently of how this release grouped the animation classes.
const ANIBNDS: &[&str] = &[
    "chr/c0000.anibnd.dcx",
    "chr/c0000_a00_hi.anibnd.dcx",
    "chr/c0000_a00_lo.anibnd.dcx",
    "chr/c0000_a00_md.anibnd.dcx",
    "chr/c0000_a0x.anibnd.dcx",
    "chr/c0000_a1x.anibnd.dcx",
    "chr/c0000_a2x.anibnd.dcx",
    "chr/c0000_a3x.anibnd.dcx",
    "chr/c0000_a4x.anibnd.dcx",
    "chr/c0000_a5x.anibnd.dcx",
    "chr/c0000_a6x.anibnd.dcx",
    "chr/c0000_a9x.anibnd.dcx",
];

const REQUIRED_TAES: &[&str] = &[
    "a026.tae",
    "a138.tae",
    "a600.tae",
    "a832.tae",
    "a833.tae",
];

const SFX_MEMBERS: &[&str] = &[
    // Starscourge Greatsword FXRs
    "f000450550.fxr",
    "f000450551.fxr",
    "f000450552.fxr",
    "f000450553.fxr",
    // Ruins Greatsword FXRs
    "f000450111.fxr",
    "f000450115.fxr",
    "f000450116.fxr",
    // Retail textures referenced by selected configs
    "s10011_a.tpf",
    "s10020_a.tpf",
    "s10030_a.tpf",
    "s10041_a.tpf",
    "s10101_a.tpf",
    "s21021_a.tpf",
    "s31251_a.tpf",
    "s31261_a.tpf",
    "s31271_a.tpf",
    "s31431_a.tpf",
    "s33015_a.tpf",
    "s33025_a.tpf",
    "s43011_a.tpf",
    // Retail 3D effect model for Starcaller Cry shockwave
    "s83041.flver",
];

pub fn game_files(root: VfsPath) -> Result<VfsPath> {
    let mut layers = vec![root.clone()];
    let sources = [
        ("Data3", &["chr"][..], "chr/c0000*.anibnd.dcx", ANIBNDS),
        ("Data0", DATA0_PATHS, "parts & common SFX", DATA0_PATHS),
    ];
    for (name, loose, pattern, paths) in sources {
        let index = root.join(format!("{name}.bhd"))?;
        if !index.exists()? {
            continue;
        }
        let data = root.join(format!("{name}.bdt"))?;
        match vfs::readable_archive(&index, &data, paths, LIMIT) {
            Ok(tree) => layers.push(tree),
            Err(FileError::Index(Bhd5Error::NotPlain | Bhd5Error::Protected(_)))
                if loose.iter().all(|p| root.join(p).is_ok_and(|f| f.exists().unwrap_or(false))) =>
            {
                continue;
            }
            Err(error) => {
                return Err(error).with_context(|| format!("reading {name}.bhd for {pattern}"));
            }
        }
    }
    Ok(if layers.len() == 1 {
        root
    } else {
        OverlayFS::new(&layers).into()
    })
}

fn read_binder(
    path: &VfsPath,
    select: impl Fn(&str) -> bool,
    mut collect: impl FnMut(&str, Vec<u8>),
) -> Result<()> {
    let root = vfs::binder(path, LIMIT)?;
    for child in root.walk_dir()? {
        let child = child?;
        let name = child.filename();
        let name = name.strip_suffix(".dcx").unwrap_or(&name);
        if select(name) && child.is_file()? {
            collect(name, vfs::read_asset(&child, LIMIT)?);
        }
    }
    Ok(())
}

#[derive(Default)]
pub struct Player {
    pub starscourge_parts: BTreeMap<String, Vec<u8>>,
    pub ruins_parts: BTreeMap<String, Vec<u8>>,
    pub sfx: BTreeMap<String, Vec<u8>>,
    files: BTreeMap<String, Vec<u8>>,
    tables: Vec<Vec<u8>>,
}

fn selected(name: &str) -> bool {
    name == "skeleton.hkx"
        || name.ends_with(".compendium")
        || name == "a26.tae"
        || REQUIRED_TAES.contains(&name)
        || motion_files().any(|file| file == name)
}

impl Player {
    pub fn read(dat: &VfsPath) -> Result<Self> {
        let mut player = Player::default();
        let chr = dat.join("chr")?;
        let entries = chr
            .read_dir()
            .context("expected chr/c0000*.anibnd.dcx or readable Data3 entries")?;
        let mut paths = entries
            .filter(|file| {
                let name = file.filename().to_ascii_lowercase();
                let base = name.strip_suffix(".dcx").unwrap_or(&name);
                base.starts_with("c0000") && base.ends_with(".anibnd") && !base.contains("_dlc")
            })
            .collect::<Vec<_>>();
        paths.sort_by(|a, b| a.as_str().cmp(b.as_str()));
        for path in paths {
            read_binder(&path, selected, |name, data| {
                if name.ends_with(".compendium") {
                    player.tables.push(data);
                } else {
                    let name = if name == "a26.tae" { "a026.tae" } else { name };
                    player.files.insert(name.to_owned(), data);
                }
            })
            .with_context(|| path.as_str().to_owned())?;
            if player.files.contains_key("skeleton.hkx")
                && REQUIRED_TAES.iter().all(|s| player.files.contains_key(*s))
                && motion_files().all(|file| player.files.contains_key(file))
            {
                break;
            }
        }
        for (part_path, target) in [
            (STARSCOURGE_PART, &mut player.starscourge_parts),
            (RUINS_PART, &mut player.ruins_parts),
        ] {
            let part = dat.join(part_path)?;
            read_binder(
                &part,
                |name| name.ends_with(".flver") || name.ends_with(".tpf"),
                |name, data| {
                    target.insert(name.to_owned(), data);
                },
            )
            .with_context(|| format!("player weapon part from Data0: {}", part.as_str()))?;
        }
        let sfx = dat.join(COMMON_SFX)?;
        read_binder(
            &sfx,
            |name| SFX_MEMBERS.contains(&name),
            |name, data| {
                player.sfx.insert(name.to_owned(), data);
            },
        )
        .with_context(|| format!("common SFX binder from Data0: {}", sfx.as_str()))?;
        Ok(player)
    }

    pub fn tae(&self, name: &str) -> Result<Tae<'_>> {
        Tae::parse(self.file(name)?).with_context(|| name.to_owned())
    }

    pub fn compendia(&self) -> Result<Vec<Compendium<'_>>> {
        self.tables
            .iter()
            .map(|data| Ok(Compendium::parse(data)?))
            .collect()
    }

    pub fn hkx(&self, name: &str, tables: &[Compendium<'_>]) -> Result<Hkx<'_>> {
        Hkx::parse(self.file(name)?, tables).with_context(|| name.to_owned())
    }

    fn file(&self, name: &str) -> Result<&[u8]> {
        self.files
            .get(name)
            .map(Vec::as_slice)
            .with_context(|| format!("missing player resource {name} in chr/c0000*.anibnd.dcx"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eldenring_resource::vfs::MemoryFS;
    use std::io::Write;

    #[test]
    #[ignore = "requires the retail Data3.bhd and Data3.bdt under ELDENRING_DAT"]
    fn retail_data3_player_paths() -> Result<()> {
        let dir = std::env::var_os("ELDENRING_DAT").context("set ELDENRING_DAT")?;
        let dat: VfsPath = vfs::PhysicalFS::new(dir).into();
        let root: VfsPath = MemoryFS::new().into();
        let index = root.join("Data3.bhd")?;
        index
            .create_file()?
            .write_all(&vfs::read(&dat.join("Data3.bhd")?, LIMIT)?)?;
        let tree = vfs::archive(&index, &root.join("Data3.bdt")?, ANIBNDS, LIMIT)?;
        for path in ANIBNDS {
            assert!(tree.join(path)?.metadata()?.len > 0, "{path}");
        }
        let mut game = game_files(root.clone())?;
        assert_eq!(game.join("chr")?.read_dir()?.count(), ANIBNDS.len());
        root.join("chr")?.create_dir()?;
        root.join(ANIBNDS[0])?.create_file()?.write_all(b"player")?;
        game = game_files(root)?;
        assert_eq!(game.join(ANIBNDS[0])?.read_to_string()?, "player");
        let bdt = dat.join("Data3.bdt")?;
        if bdt.exists()? {
            let live = vfs::readable_archive(&dat.join("Data3.bhd")?, &bdt, ANIBNDS, LIMIT)?;
            let mut found = std::collections::BTreeSet::new();
            for path in ANIBNDS {
                read_binder(&live.join(path)?, selected, |name, _| {
                    let name = if name == "a26.tae" { "a026.tae" } else { name };
                    found.insert(name.to_owned());
                })?;
            }
            for required in REQUIRED_TAES.iter().chain(&["skeleton.hkx"]) {
                assert!(
                    found.contains(*required),
                    "missing {required} from Data3.bdt"
                );
            }
            for file in motion_files() {
                assert!(found.contains(file), "missing {file} from Data3.bdt");
            }
        }
        if bdt.exists()? && dat.join("Data0.bhd")?.exists()? && dat.join("Data0.bdt")?.exists()? {
            let game = game_files(dat)?;
            let player = Player::read(&game)?;
            assert!(player.starscourge_parts.keys().any(|k| k.ends_with(".flver")));
            assert!(player.ruins_parts.keys().any(|k| k.ends_with(".flver")));
            assert!(player.sfx.contains_key("f000450550.fxr"));
            assert!(player.sfx.contains_key("f000450116.fxr"));
        }
        Ok(())
    }

    #[test]
    fn unreadable_index_requires_loose_player_files() -> Result<()> {
        let root: VfsPath = MemoryFS::new().into();
        for name in ["Data3.bhd", "Data0.bhd"] {
            root.join(name)?.create_file()?.write_all(b"other")?;
        }
        let error = game_files(root.clone()).unwrap_err();
        assert!(matches!(
            error.downcast_ref::<FileError>(),
            Some(FileError::Index(Bhd5Error::NotPlain))
        ));
        root.join("chr")?.create_dir()?;
        root.join(ANIBNDS[0])?.create_file()?.write_all(b"player")?;
        assert!(
            game_files(root.clone())
                .unwrap_err()
                .to_string()
                .contains("Data0.bhd")
        );
        root.join("parts")?.create_dir()?;
        root.join("sfx")?.create_dir()?;
        for p in DATA0_PATHS {
            root.join(p)?.create_file()?.write_all(b"asset")?;
        }
        let game = game_files(root)?;
        assert_eq!(game.join(ANIBNDS[0])?.read_to_string()?, "player");
        assert_eq!(game.join(STARSCOURGE_PART)?.read_to_string()?, "asset");
        assert_eq!(game.join(RUINS_PART)?.read_to_string()?, "asset");
        assert_eq!(game.join(COMMON_SFX)?.read_to_string()?, "asset");
        Ok(())
    }

    #[test]
    fn player_selection_includes_both_weapons_and_skills() {
        for file in [
            "skeleton.hkx",
            "a26.tae",
            "a138.tae",
            "a600.tae",
            "a832.tae",
            "a833.tae",
            "a002_020100.hkx",
            "a003_000000.hkx",
            "a003_020100.hkx",
            "a003_029106.hkx",
            "a026_032000.hkx",
            "a026_032300.hkx",
            "a026_032500.hkx",
            "a026_032505.hkx",
            "a026_034000.hkx",
            "a600_040000.hkx",
            "a668_040000.hkx",
            "a832_040000.hkx",
            "a832_040010.hkx",
        ] {
            assert!(selected(file), "{file}");
        }
        assert!(!selected("a000_003012.hkx"));
    }
}
