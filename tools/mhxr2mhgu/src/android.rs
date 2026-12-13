//! Read the weapon's ARCC v7 members from the Android client, using the
//! little-endian block format documented by knivesphere. Only the required
//! resource types are materialized, in a new temporary directory.
use crate::fx_gen::{EAN_KIND, EFL_KIND};
use anyhow::{Context, Result, ensure};
use blowfish::{
    BlowfishLE,
    cipher::{BlockDecrypt, KeyInit},
};
use flate2::read::ZlibDecoder;
use mhgu_resource::arc;
use std::{
    fs,
    io::Read,
    path::{Component, Path},
};

pub fn extract(root: &Path, out: &Path) -> Result<()> {
    let cipher = BlowfishLE::new_from_slice(b"kaseoa nkaeka;eawf3").unwrap();
    let load = |name: &str| -> Result<()> {
        let path = root.join(name);
        let mut raw = fs::read(&path).with_context(|| format!("read {}", path.display()))?;
        unpack(&mut raw, &cipher, out).with_context(|| format!("decode {}", path.display()))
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

fn unpack(raw: &mut [u8], cipher: &BlowfishLE, out: &Path) -> Result<()> {
    ensure!(
        raw.len() >= 8 && &raw[..6] == b"ARCC\x07\0" && raw.len().is_multiple_of(8),
        "expected ARCC v7"
    );
    let count = u16::from_le_bytes(raw[6..8].try_into()?) as usize;
    let start = 8 + count * 80;
    ensure!(start <= raw.len(), "truncated ARCC directory");
    for block in raw[8..].chunks_exact_mut(8) {
        cipher.decrypt_block(block.into());
    }
    for row in raw[8..start].chunks_exact(80) {
        let field = |i: usize| u32::from_le_bytes(row[i..i + 4].try_into().unwrap());
        let ext = match field(64) {
            arc::MODEL => "mod",
            arc::MATERIAL => "mrl",
            arc::TEXTURE => "tex",
            arc::MOTION => "lmt",
            EFL_KIND => "efl",
            EAN_KIND => "ean",
            0x79c47b59 => "fwse",
            crate::hts_gen::HTS_KIND => "hts",
            0x0c6016b9 => "htd",
            _ => continue,
        };
        let name =
            std::str::from_utf8(row[..64].split(|&c| c == 0).next().unwrap())?.replace('\\', "/");
        if matches!(ext, "hts" | "htd")
            && !matches!(
                name.as_str(),
                "shell/118/shl_hitsize"
                    | "shell/118/shl_hitdata"
                    | "shell/008/shl_hitsize"
                    | "shell/008/shl_hitdata"
            )
        {
            continue;
        }
        ensure!(
            !name.is_empty()
                && Path::new(&name)
                    .components()
                    .all(|c| matches!(c, Component::Normal(_))),
            "unsafe resource path {name}"
        );
        let offset = field(76) as usize;
        let size = (field(72) & 0x1fff_ffff) as usize;
        ensure!(
            offset >= start && size <= 32 << 20,
            "invalid ARCC member {name}"
        );
        let packed = raw
            .get(offset..)
            .and_then(|d| d.get(..field(68) as usize))
            .context("truncated ARCC member")?;
        let mut data = Vec::with_capacity(size);
        ZlibDecoder::new(packed)
            .take(size as u64 + 1)
            .read_to_end(&mut data)?;
        ensure!(data.len() == size, "wrong decompressed size for {name}");
        let target = out.join(format!("{name}.{ext}"));
        fs::create_dir_all(target.parent().unwrap())?;
        fs::write(target, data)?;
    }
    Ok(())
}
