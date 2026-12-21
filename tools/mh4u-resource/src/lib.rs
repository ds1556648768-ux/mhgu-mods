//! Typed read/decode codecs for MH4U 3DS MT Framework resources.
//!
//! Covers ARC v19, TEX (0xA5 3DS PICA200 ETC1/ETC1A4 + cubemap), MOD v0xE6
//! (static & skinned), MRL v0x20, SBC v2010091000, SDL v21 -> GU v22,
//! EMC 23-table -> GU 21-table, MADP v5 & MCA DSP ADPCM audio, and LMD UTF-16LE tables.

pub mod arc;
pub mod arm;
pub mod audio;
pub mod camera;
pub mod effect;
pub mod emc;
pub mod etd;
pub mod lmd;
pub mod model;
pub mod mrl;
pub mod opus;
pub mod sbc;
pub mod scene;
pub mod sdl;
pub mod sound;
pub mod tex;

pub(crate) fn u16_le(b: &[u8], off: usize) -> anyhow::Result<u16> {
    Ok(u16::from_le_bytes(
        b.get(off..off + 2)
            .ok_or_else(|| anyhow::anyhow!("truncated u16 at 0x{off:x}"))?
            .try_into()?,
    ))
}

pub(crate) fn i16_le(b: &[u8], off: usize) -> anyhow::Result<i16> {
    Ok(u16_le(b, off)? as i16)
}

pub(crate) fn u32_le(b: &[u8], off: usize) -> anyhow::Result<u32> {
    Ok(u32::from_le_bytes(
        b.get(off..off + 4)
            .ok_or_else(|| anyhow::anyhow!("truncated u32 at 0x{off:x}"))?
            .try_into()?,
    ))
}

pub(crate) fn f32_le(b: &[u8], off: usize) -> anyhow::Result<f32> {
    Ok(f32::from_bits(u32_le(b, off)?))
}

pub(crate) fn cstr_at(b: &[u8], off: usize) -> anyhow::Result<String> {
    let slice = b
        .get(off..)
        .ok_or_else(|| anyhow::anyhow!("string offset 0x{off:x} out of bounds"))?;
    let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
    Ok(String::from_utf8_lossy(&slice[..end]).into_owned())
}
