//! MH4U 3DS `ARC\0` v19 reader.
use anyhow::{Context, Result, ensure};
use flate2::read::ZlibDecoder;
use std::{fs, io::Read, path::Path};

pub const TEXTURE: u32 = 0x241f_5deb;
pub const MATERIAL: u32 = 0x2749_c8a8;
pub const MODEL: u32 = 0x58a1_5856;
pub const MOTION_LIST: u32 = 0x7682_0d81;
pub const CAMERA_LIST: u32 = 0x39c5_2040;
pub const COLLISION: u32 = 0x51fc_779f;
pub const SCHEDULER: u32 = 0x4c0d_b839;
pub const STAGE_INFO_SET: u32 = 0x0653_75d5;
pub const ITEM_POP_SET: u32 = 0x5277_6ab1;
pub const ITEM_POP_LIST: u32 = 0x25fd_693f;
pub const ENEMY_CMD: u32 = 0x3aab_ba02;
pub const EFFECT_LIST: u32 = 0x6d5a_e854;
pub const MOTION_EFFECT: u32 = 0x148b_6f89;
pub const LAYOUT: u32 = 0x1530_2ef4;
pub const LMD: u32 = 0x6244_0501;
pub const SOUND_WAVE: u32 = 0x6719_5a2e;
pub const SOUND_BANK: u32 = 0x14b5_c8e6;
pub const SOUND_REQUEST: u32 = 0x2618_de3f;
pub const SOUND_CALL: u32 = 0x6e17_1a6e;
pub const SOUND_STREAM_REQ: u32 = 0x3a6a_5a4d;
pub const SOUND_SES: u32 = 0x68cd_2933;
pub const SOUND_REVERB: u32 = 0x4a4b_677c;
pub const SOUND_CFL: u32 = 0x7bea_3086;

#[derive(Clone, Debug)]
pub struct Asset {
    pub name: String,
    pub kind: u32,
    pub flags: u32,
    pub data: Vec<u8>,
}

pub struct Entry<'a> {
    pub name: &'a str,
    pub kind: u32,
    pub flags: u32,
    pub unpacked_size: usize,
    packed: &'a [u8],
}

impl Entry<'_> {
    pub fn unpack(&self) -> Result<Vec<u8>> {
        if self.packed.len() == self.unpacked_size && !self.packed.starts_with(&[0x78]) {
            return Ok(self.packed.to_vec());
        }
        let mut out = Vec::with_capacity(self.unpacked_size);
        ZlibDecoder::new(self.packed)
            .read_to_end(&mut out)
            .with_context(|| format!("zlib decompress {}", self.name))?;
        ensure!(
            out.len() == self.unpacked_size,
            "unpacked size mismatch for {}: got {}, expected {}",
            self.name,
            out.len(),
            self.unpacked_size
        );
        Ok(out)
    }
}

pub fn entries(raw: &[u8]) -> Result<Vec<Entry<'_>>> {
    ensure!(
        raw.len() >= 12 && &raw[..4] == b"ARC\0",
        "expected MH4U ARC\\0 header"
    );
    let version = u16::from_le_bytes(raw[4..6].try_into()?);
    ensure!(
        version == 19,
        "expected MH4U ARC version 19, got {version}"
    );
    let count = usize::from(u16::from_le_bytes(raw[6..8].try_into()?));
    let dir_start = 12usize;
    ensure!(
        dir_start + 80 * count <= raw.len(),
        "truncated MH4U ARC directory"
    );
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let row = &raw[dir_start + 80 * i..dir_start + 80 * (i + 1)];
        let name_end = row[..64].iter().position(|&b| b == 0).unwrap_or(64);
        let name = std::str::from_utf8(&row[..name_end])
            .with_context(|| format!("non-UTF8 ARC entry name at {i}"))?;
        let kind = u32::from_le_bytes(row[64..68].try_into()?);
        let zsize = u32::from_le_bytes(row[68..72].try_into()?) as usize;
        let flags = u32::from_le_bytes(row[72..76].try_into()?);
        let offset = u32::from_le_bytes(row[76..80].try_into()?) as usize;
        let unpacked_size = (flags & 0x1fff_ffff) as usize;
        let packed = raw
            .get(offset..offset + zsize)
            .with_context(|| format!("ARC entry {name} out of bounds"))?;
        out.push(Entry {
            name,
            kind,
            flags,
            unpacked_size,
            packed,
        });
    }
    Ok(out)
}

pub fn read_arc(path: &Path) -> Result<Vec<Asset>> {
    let raw = fs::read(path).with_context(|| format!("read {}", path.display()))?;
    entries(&raw)?
        .into_iter()
        .map(|e| {
            Ok(Asset {
                name: e.name.to_owned(),
                kind: e.kind,
                flags: e.flags,
                data: e.unpack()?,
            })
        })
        .collect()
}

pub fn find_asset<'a>(assets: &'a [Asset], name: &str, kind: u32) -> Result<&'a Asset> {
    assets
        .iter()
        .find(|a| a.kind == kind && a.name.eq_ignore_ascii_case(name))
        .with_context(|| format!("missing MH4U asset {name} (0x{kind:08x})"))
}
