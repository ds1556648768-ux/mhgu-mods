mod archive;
mod elf;
mod export;
mod profile;

use clap::Parser;
use mhgu_monster_dsl::{em, emcasm};
use mhgu_sdk::monster::MonsterKind;
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::ExitCode,
};

#[derive(Debug, Default, Parser)]
#[command(version, about = "Export and round-trip MHGU rEnemyCmd resources")]
struct Args {
    /// Path to MHGU 1.4 main.elf (default: research/mhgu/main.elf)
    #[arg(long = "elf", value_name = "FILE")]
    elf_path: Option<PathBuf>,
    /// Path to MHGU RomFS root (default: MHGU_ROMFS env var or .env)
    #[arg(long = "romfs", value_name = "DIRECTORY")]
    romfs_dir: Option<PathBuf>,
    /// Output directory for profile export, or file for assembly/disassembly
    #[arg(short = 'o', long = "out", value_name = "PATH")]
    out_dir: Option<PathBuf>,
    /// Include a relocatable .emcasm listing in the export
    #[arg(long, conflicts_with_all=["assemble","disassemble"])]
    emit_asm: bool,
    /// Compile .em or assemble .emcasm to an rEnemyCmd file specified with --out
    #[arg(long,visible_alias="compile", requires = "out_dir", conflicts_with_all = ["all", "kind", "verify_romfs"])]
    assemble: Option<PathBuf>,
    /// Disassemble an enemy ARC or loose EMC, using the supplied monster kind
    #[arg(long,visible_alias="decompile", requires_all = ["out_dir", "kind"], conflicts_with_all = ["assemble", "all", "verify_romfs"])]
    disassemble: Option<PathBuf>,
    /// Verify byte-exact round trips for every enemy ARC command resource in the RomFS
    #[arg(long, conflicts_with_all = ["all", "kind"])]
    verify_romfs: bool,
    /// Overwrite generated files in an existing export directory
    #[arg(long)]
    overwrite: bool,
    /// Export every rEnemyCmd resource in the GU RomFS (including event archives)
    #[arg(long)]
    all: bool,
    /// Monster kind ID (e.g. 1 for uEm001_00); required unless --all is set
    kind: Option<u16>,
}

fn enemy_stem(class_name: &str) -> String {
    class_name
        .strip_prefix('u')
        .unwrap_or(class_name)
        .to_ascii_lowercase()
}

fn export_dir(out_root: &Path, class_name: &str) -> PathBuf {
    out_root.join("enemy").join(enemy_stem(class_name))
}

fn export_one(
    image: &elf::Image,
    root: &Path,
    out_root: &Path,
    def: profile::MonsterDef,
    overwrite: bool,
    emit_asm: bool,
) -> Result<PathBuf, String> {
    let dir = export_dir(out_root, def.class_name);
    let path = root
        .join("nativeNX/arc/enemy")
        .join(format!("{}.arc", enemy_stem(def.class_name)));
    let mut archive = archive::read_enemy_archive(&path)?;
    if archive.commands.len() != 1 {
        return Err(format!(
            "expected one command resource for {}",
            def.class_name
        ));
    }
    let (_, bytes) = archive.commands.pop().unwrap();
    let kind = def.kind;
    let (mut source, asm) = export::sources(kind, &bytes, &enemy_stem(def.class_name))?;
    source.push_str(&format!(
        "// GU 1.4 {} vtable {:#x}, nativeNX/arc/enemy/{}.arc\n",
        def.class_name,
        def.vtable_va,
        enemy_stem(def.class_name)
    ));
    for ov in profile::vtable_overrides(image, def)? {
        source.push_str(&format!(
            "// virtual slot {} = {:#x}\n",
            ov.slot, ov.override_fn
        ));
    }
    for (ty, path) in archive.members {
        source.push_str(&format!("// ARC member {ty:08x} {path}\n"));
    }
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join("main.em");
    export::write(&path, source.as_bytes(), overwrite)?;
    export::write(&dir.join("main.emc"), &bytes, overwrite)?;
    if emit_asm {
        export::write(&dir.join("main.emcasm"), asm.as_bytes(), overwrite)?;
    }
    Ok(path)
}

fn run(args: &Args) -> Result<Vec<PathBuf>, String> {
    let cwd = env::current_dir().map_err(|e| e.to_string())?;
    let elf_path = args
        .elf_path
        .as_ref()
        .map(|p| cwd.join(p))
        .unwrap_or_else(|| cwd.join("research/mhgu/main.elf"));
    let out_root = args
        .out_dir
        .as_ref()
        .map(|p| cwd.join(p))
        .unwrap_or_else(|| cwd.join("monster-export"));
    let romfs = archive::resolve_romfs(args.romfs_dir.as_deref(), &cwd);

    if args.assemble.is_some() || args.disassemble.is_some() {
        let bytes = if let Some(path) = &args.assemble {
            let source = fs::read_to_string(path).map_err(|e| e.to_string())?;
            match path.extension().and_then(|e| e.to_str()) {
                Some("emcasm") => emcasm::assemble(&source).map_err(|e| e.to_string())?.1,
                Some("em") => em::compile(&source).map_err(|e| e.to_string())?.image,
                _ => return Err("expected a .em or .emcasm input file".into()),
            }
        } else {
            let path = args.disassemble.as_ref().expect("disassembly input");
            let is_arc = path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("arc"));
            let image = if is_arc {
                let mut resources = archive::read_enemy_archive(path)?.commands;
                if resources.len() != 1 {
                    return Err("expected one rEnemyCmd in archive".into());
                }
                resources.pop().unwrap().1
            } else {
                fs::read(path).map_err(|e| e.to_string())?
            };
            let kind = args.kind.expect("required monster ID");
            match out_root.extension().and_then(|e| e.to_str()) {
                Some("em") if is_arc => em::decompile_class(
                    kind,
                    &image,
                    path.file_stem().and_then(|s| s.to_str()).unwrap_or(""),
                ),
                Some("em") => em::decompile(kind, &image),
                Some("emcasm") => emcasm::disassemble(kind, &image),
                _ => return Err("choose .em or .emcasm as the output extension".into()),
            }
            .map_err(|e| e.to_string())?
            .into_bytes()
        };
        export::write(&out_root, &bytes, args.overwrite)?;
        return Ok(vec![out_root]);
    }
    if args.verify_romfs || args.all {
        let root = romfs.as_deref().ok_or("expected a GU RomFS")?;
        return export::all(
            root,
            (!args.verify_romfs).then_some(out_root.as_path()),
            args.emit_asm,
            args.overwrite,
        );
    }
    let kind = args.kind.ok_or("specify a monster kind ID or pass --all")?;
    let def = profile::lookup(MonsterKind::new(kind))?;
    let root = romfs.as_deref().ok_or("expected a GU RomFS")?;
    let bytes = fs::read(&elf_path).map_err(|e| format!("{}: {e}", elf_path.display()))?;
    let image = elf::Image::parse(bytes)?;
    Ok(vec![export_one(
        &image,
        root,
        &out_root,
        def,
        args.overwrite,
        args.emit_asm,
    )?])
}

fn main() -> ExitCode {
    let args = Args::parse();
    match run(&args) {
        Ok(paths) => {
            if args.verify_romfs {
                println!(
                    "Verified {} native EMC resources byte-for-byte",
                    paths.len()
                );
            } else if paths.len() == 1 {
                println!("Exported {}", paths[0].display());
            } else {
                println!("Exported {} monster behavior profiles", paths.len());
            }
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("mhgu-monster-extract: {err}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_dir_scopes_enemy_class_paths() {
        let root = Path::new("monster-export");
        assert_eq!(export_dir(root, "uEm001_00"), root.join("enemy/em001_00"));
        assert_eq!(export_dir(root, "uEms001_00"), root.join("enemy/ems001_00"));
    }

    #[test]
    fn sha256_matches_known_vector() {
        assert_eq!(
            elf::sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
