//! Read selected ARCC v7 members from an Android client archive.
//! Archive format documented by knivesphere (Bilibili).
use anyhow::{Context, Result, ensure};
use blowfish::{
    BlowfishLE,
    cipher::{BlockDecrypt, KeyInit},
};
use flate2::read::ZlibDecoder;
use std::{
    fs,
    io::Read,
    path::{Component, Path},
};

/// Materialize selected members. The caller supplies their extension and any content filter.
pub fn extract(
    path: &Path,
    out: &Path,
    select: impl Fn(u32, &str) -> Option<&'static str>,
) -> Result<()> {
    let cipher = BlowfishLE::new_from_slice(b"kaseoa nkaeka;eawf3").unwrap();
    let mut raw = fs::read(path).with_context(|| format!("read {}", path.display()))?;
    ensure!(
        raw.len() >= 8 && &raw[..6] == b"ARCC\x07\0" && raw.len().is_multiple_of(8),
        "expected ARCC v7"
    );
    let count = u16::from_le_bytes(raw[6..8].try_into()?) as usize;
    let start = 8 + count * 80;
    ensure!(start <= raw.len(), "truncated ARCC directory");
    for block in raw[8..].as_chunks_mut::<8>().0 {
        cipher.decrypt_block(block.into());
    }
    for row in raw[8..start].as_chunks::<80>().0 {
        let field = |i: usize| u32::from_le_bytes(row[i..i + 4].try_into().unwrap());
        let name =
            std::str::from_utf8(row[..64].split(|&c| c == 0).next().unwrap())?.replace('\\', "/");

        let Some(ext) = select(field(64), &name) else {
            continue;
        };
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
