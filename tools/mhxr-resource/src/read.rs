//! Little-endian fields shared by mobile assets with 64-bit offsets.
use anyhow::{Context, Result};

fn field<const N: usize>(bytes: &[u8], at: usize) -> Result<[u8; N]> {
    bytes
        .get(at..)
        .and_then(|tail| tail.first_chunk())
        .copied()
        .with_context(|| format!("short {N}-byte field at {at:#x}"))
}

pub fn u16_le(bytes: &[u8], at: usize) -> Result<u16> {
    Ok(u16::from_le_bytes(field(bytes, at)?))
}

pub fn i16_le(bytes: &[u8], at: usize) -> Result<i16> {
    Ok(i16::from_le_bytes(field(bytes, at)?))
}

pub fn u32_le(bytes: &[u8], at: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(field(bytes, at)?))
}

pub fn u64_le(bytes: &[u8], at: usize) -> Result<usize> {
    Ok(usize::try_from(u64::from_le_bytes(field(bytes, at)?))?)
}

pub fn f32_le(bytes: &[u8], at: usize) -> Result<f32> {
    Ok(f32::from_le_bytes(field(bytes, at)?))
}
