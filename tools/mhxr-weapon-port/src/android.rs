//! Select the Accel Axe archives and shell records used by the weapon port.
use crate::fx_gen::{EAN_KIND, EFL_KIND};
use anyhow::{Context, Result};
use mhgu_resource::arc;
use mhxr_resource::arcc;
use std::path::Path;

pub fn extract(root: &Path, out: &Path) -> Result<()> {
    let load = |name: &str| -> Result<()> {
        let path = root.join(name);
        arcc::extract(&path, out, extension).with_context(|| format!("decode {}", path.display()))
    };
    if root.join("arc_cmn/shell/shell.arc").is_file() {
        load("arc_cmn/shell/shell.arc")?;
    }
    for id in crate::MODELS {
        load(&format!("arc_cmn/weapon/mod/w15/w15_{id:02}.arc"))?;
    }
    for name in [
        "arc_cmn/player/mot/w15/mot_w15.arc",
        "arc_cmn/player/mot/w15/mot_wg15.arc",
        "arc_cmn/eft/we/we_015.arc",
        "arc_adrd/sound/se/pl/wp/acaxe/001/snd_wp_acaxe001.arc",
        "arc_adrd/sound/se/pl/wp/acaxe/com/snd_wp_acaxe_com.arc",
    ] {
        load(name)?;
    }
    Ok(())
}

fn extension(kind: u32, name: &str) -> Option<&'static str> {
    let ext = match kind {
        arc::MODEL => "mod",
        arc::MATERIAL => "mrl",
        arc::TEXTURE => "tex",
        arc::MOTION => "lmt",
        EFL_KIND => "efl",
        EAN_KIND => "ean",
        mhgu_resource::sound::WAVE => "fwse",
        mhgu_resource::sound::BANK => "sbkr",
        mhgu_resource::sound::REQUEST => "srqr",
        0x6e171a6e if name == "sound/call/pl/pl_wp15" => "mss",
        crate::hts_gen::HTS_KIND => "hts",
        0x0c6016b9 => "htd",
        _ => return None,
    };
    if matches!(ext, "hts" | "htd")
        && !matches!(
            name,
            "shell/118/shl_hitsize"
                | "shell/118/shl_hitdata"
                | "shell/008/shl_hitsize"
                | "shell/008/shl_hitdata"
        )
    {
        return None;
    }
    Some(ext)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires MHXR_DAT (Android 09.03.06)"]
    fn all_local_w15_sound_banks() -> Result<()> {
        use mhgu_resource::sound::{Command, PRIVATE_BASE, REQUEST, WAVE};
        use std::{env, fs, path::PathBuf};

        let root = PathBuf::from(env::var("MHXR_DAT")?).join("arc_adrd");
        // The source skips 023, 024, 026 and 027. Only 001 and com ship.
        let models = (1..=22).chain([25, 28, 29]).map(|i| format!("{i:03}"));
        let mut totals = [0; 3];
        for model in models.chain(["com".into()]) {
            let common = model == "com";
            let suffix = if common { "_com" } else { &model };
            let source = format!("sound/se/pl/wp/acaxe/{model}/snd_wp_acaxe{suffix}");
            let temp = tempfile::tempdir()?;
            arcc::extract(
                &root.join(&source).with_extension("arc"),
                temp.path(),
                extension,
            )?;
            let raw = fs::read(temp.path().join(&source).with_extension("srqr"))?;
            let bank = mhxr_resource::sound::build_bank(
                temp.path(),
                &source,
                "test",
                crate::sound::mixer_route,
            )
            .with_context(|| source.clone())?;
            let output = bank.assets.last().unwrap();
            assert_eq!(output.kind, REQUEST);
            let count = if common { 31 } else { 7 };
            assert_eq!(bank.commands.len(), count);
            assert_eq!(
                bank.commands[&0],
                if common { Command::Stop } else { Command::Noop }
            );
            for i in 0..count {
                let src = &raw[24 + 112 * i..][..112];
                let dst = &output.data[52 + 132 * i..][..132];
                let id = |r: &[u8]| u16::from_le_bytes([r[0], r[1]]);
                assert_eq!(id(dst), PRIVATE_BASE + id(src), "{source} row {i}");
                assert_eq!(&dst[2..34], &src[2..34], "{source} row {i}");
                assert_eq!(&dst[36..56], &src[40..60], "{source} row {i}");
                assert_eq!(&dst[64..84], &src[68..88], "{source} row {i}");
            }
            totals[0] += count;
            totals[1] += bank
                .commands
                .values()
                .filter(|c| matches!(c, Command::Play { .. }))
                .count();
            totals[2] += bank.assets.iter().filter(|a| a.kind == WAVE).count();
        }
        assert_eq!(totals, [206, 180, 145]);
        Ok(())
    }

    #[test]
    fn keeps_both_sound_tables_and_only_the_w15_sequence() {
        for (kind, extension_name) in [
            (mhgu_resource::sound::WAVE, "fwse"),
            (mhgu_resource::sound::BANK, "sbkr"),
            (mhgu_resource::sound::REQUEST, "srqr"),
        ] {
            assert_eq!(
                extension(kind, "sound/se/pl/wp/acaxe/test"),
                Some(extension_name)
            );
        }
        assert_eq!(extension(0x6e171a6e, "sound/call/pl/pl_wp15"), Some("mss"));
        assert_eq!(extension(0x6e171a6e, "sound/call/pl/pl_wp14"), None);
    }

    #[test]
    fn selects_only_required_shell_records() {
        let kind = crate::hts_gen::HTS_KIND;
        assert_eq!(extension(kind, "shell/118/shl_hitsize"), Some("hts"));
        assert_eq!(extension(kind, "shell/008/shl_hitsize"), Some("hts"));
        assert_eq!(extension(kind, "shell/009/shl_hitsize"), None);
        assert_eq!(extension(arc::MODEL, "part"), Some("mod"));
    }
}
