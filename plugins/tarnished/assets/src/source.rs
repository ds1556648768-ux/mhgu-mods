//! EquipParamWeapon 4050000. Only the player's motion binders and weapon part
//! participate in this build. The grouping of c0000 clips varies by binder.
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
const PART: &str = "parts/wp_a_0454.partsbnd.dcx";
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

pub fn game_files(root: VfsPath) -> Result<VfsPath> {
    let mut layers = vec![root.clone()];
    let sources = [
        ("Data3", "chr", "chr/c0000*.anibnd.dcx", ANIBNDS),
        ("Data0", PART, PART, &[PART][..]),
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
                if root.join(loose)?.exists()? =>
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
    pub parts: BTreeMap<String, Vec<u8>>,
    files: BTreeMap<String, Vec<u8>>,
    tables: Vec<Vec<u8>>,
}

fn selected(name: &str) -> bool {
    name == "skeleton.hkx"
        || name.ends_with(".compendium")
        || matches!(name, "a26.tae" | "a026.tae" | "a600.tae" | "a832.tae")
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
            if ["skeleton.hkx", "a026.tae", "a600.tae", "a832.tae"]
                .iter()
                .all(|s| player.files.contains_key(*s))
                && motion_files().all(|file| player.files.contains_key(file))
            {
                break;
            }
        }
        let part = dat.join(PART)?;
        read_binder(
            &part,
            |name| name.ends_with(".flver") || name.ends_with(".tpf"),
            |name, data| {
                player.parts.insert(name.to_owned(), data);
            },
        )
        .with_context(|| format!("player weapon part from Data0: {}", part.as_str()))?;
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
        // Query every candidate without requiring a BDT or an expanded game.
        let tree = vfs::archive(&index, &root.join("Data3.bdt")?, ANIBNDS, LIMIT)?;
        for path in ANIBNDS {
            assert!(tree.join(path)?.metadata()?.len > 0, "{path}");
        }
        // Loose files override the archive layer.
        let mut game = game_files(root.clone())?;
        assert_eq!(game.join("chr")?.read_dir()?.count(), ANIBNDS.len());
        root.join("chr")?.create_dir()?;
        root.join(ANIBNDS[0])?.create_file()?.write_all(b"player")?;
        game = game_files(root)?;
        assert_eq!(game.join(ANIBNDS[0])?.read_to_string()?, "player");
        // When Data3.bdt is present, decrypt and unpack the retail player binders directly.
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
            for required in ["skeleton.hkx", "a026.tae", "a600.tae", "a832.tae"] {
                assert!(
                    found.contains(required),
                    "missing {required} from Data3.bdt"
                );
            }
            for file in motion_files() {
                assert!(found.contains(file), "missing {file} from Data3.bdt");
            }
        }
        // When both Data3 and Data0 are present, Player::read succeeds directly from retail archives.
        if bdt.exists()? && dat.join("Data0.bhd")?.exists()? && dat.join("Data0.bdt")?.exists()? {
            let game = game_files(dat)?;
            let player = Player::read(&game)?;
            assert!(player.parts.keys().any(|k| k.ends_with(".flver")));
            assert!(player.parts.keys().any(|k| k.ends_with(".tpf")));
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
                .contains(PART)
        );
        root.join("parts")?.create_dir()?;
        root.join(PART)?.create_file()?.write_all(b"weapon")?;
        let game = game_files(root)?;
        assert_eq!(game.join(ANIBNDS[0])?.read_to_string()?, "player");
        assert_eq!(game.join(PART)?.read_to_string()?, "weapon");
        Ok(())
    }

    #[test]
    fn player_selection_includes_shared_moves_and_both_skill_stages() {
        for file in [
            "skeleton.hkx",
            "a26.tae",
            "a600.tae",
            "a832.tae",
            "a002_020100.hkx",
            "a002_029106.hkx",
            "a002_029102.hkx",
            "a026_030500.hkx",
            "a026_030505.hkx",
            "a026_034000.hkx",
            "a600_040000.hkx",
            "a832_040000.hkx",
            "a832_040010.hkx",
        ] {
            assert!(selected(file), "{file}");
        }
        assert!(!selected("a000_003012.hkx"));
        assert!(!selected("a000_003016.hkx"));
        assert!(!selected("a000_027102.hkx"));
        assert!(!selected("a000_027103.hkx"));
        assert!(!selected("a026_032505.hkx"));
    }
}
