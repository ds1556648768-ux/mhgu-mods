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
        0x79c47b59 => "fwse",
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
    fn selects_only_required_shell_records() {
        let kind = crate::hts_gen::HTS_KIND;
        assert_eq!(extension(kind, "shell/118/shl_hitsize"), Some("hts"));
        assert_eq!(extension(kind, "shell/008/shl_hitsize"), Some("hts"));
        assert_eq!(extension(kind, "shell/009/shl_hitsize"), None);
        assert_eq!(extension(arc::MODEL, "part"), Some("mod"));
    }
}
