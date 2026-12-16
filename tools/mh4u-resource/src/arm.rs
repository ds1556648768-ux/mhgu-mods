//! File-backed addresses and ARM-state instructions in the 3DS main ELF.
use crate::{u16_le, u32_le};
use anyhow::{Context, Result, ensure};

pub struct Image<'a> {
    segments: Vec<(u32, &'a [u8])>,
}

impl<'a> Image<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self> {
        ensure!(
            bytes.starts_with(b"\x7fELF\x01\x01\x01") && u16_le(bytes, 18)? == 40,
            "expected a little-endian ARM ELF32 image"
        );
        let offset = u32_le(bytes, 28)? as usize;
        let stride = usize::from(u16_le(bytes, 42)?);
        let count = usize::from(u16_le(bytes, 44)?);
        ensure!(
            stride >= 32 && offset + count * stride <= bytes.len(),
            "invalid ELF program headers"
        );
        let mut segments = Vec::new();
        for i in 0..count {
            let p = offset + i * stride;
            if u32_le(bytes, p)? != 1 {
                continue;
            }
            let start = u32_le(bytes, p + 4)? as usize;
            let address = u32_le(bytes, p + 8)?;
            let len = u32_le(bytes, p + 16)?;
            ensure!(
                address.checked_add(len).is_some() && len <= u32_le(bytes, p + 20)?,
                "invalid ELF segment at {address:#x}"
            );
            let data = bytes
                .get(start..start + len as usize)
                .context("truncated ELF segment")?;
            if len != 0 {
                segments.push((address, data));
            }
        }
        segments.sort_by_key(|&(addr, _)| addr);
        ensure!(
            !segments.is_empty()
                && segments
                    .windows(2)
                    .all(|p| p[0].0 + p[0].1.len() as u32 <= p[1].0),
            "missing or overlapping ELF load segments"
        );
        Ok(Self { segments })
    }

    pub fn word(&self, address: u32) -> Option<u32> {
        if address & 3 != 0 {
            return None;
        }
        let &(start, bytes) = self
            .segments
            .iter()
            .rev()
            .find(|&&(addr, _)| addr <= address)?;
        let offset = (address - start) as usize;
        Some(u32::from_le_bytes(
            bytes.get(offset..offset + 4)?.try_into().ok()?,
        ))
    }

    /// LDR / VLDR literal with the ARM PC bias. Only file-backed operands are valid.
    pub fn literal(&self, pc: u32) -> Option<u32> {
        let op = self.word(pc)?;
        let delta = match op & 0x0f7f_0000 {
            0x051f_0000 => op & 0xfff,
            0x0d1f_0000 | 0x0d5f_0000 if op & 0xf00 == 0xa00 => (op & 255) * 4,
            _ => return None,
        };
        let base = pc.checked_add(8)?;
        self.word(if op & (1 << 23) != 0 {
            base.checked_add(delta)?
        } else {
            base.checked_sub(delta)?
        })
    }

    /// CMP Rn,#count / LDRLO PC,[PC,Rn,LSL#2] / default / table.
    pub fn case(&self, pc: u32, index: u8) -> Option<u32> {
        let op = self.word(pc)?;
        let mut cmp = self.word(pc.checked_sub(4)?)?;
        // A VSTR scheduled between the comparison and the jump changes
        // neither the index nor the condition flags.
        if cmp & 0xff30_0f00 == 0xed00_0a00 {
            cmp = self.word(pc.checked_sub(8)?)?;
        }
        if op & !15 != 0x379f_f100
            || cmp & 0xffff_f000 != 0xe350_0000 | (op & 15) << 16
            || u32::from(index) >= immediate(cmp)
        {
            return None;
        }
        let target = self.word(pc.checked_add(8 + 4 * u32::from(index))?)?;
        self.word(target)?;
        Some(target)
    }
}

pub fn immediate(op: u32) -> u32 {
    (op & 255).rotate_right(2 * ((op >> 8) & 15))
}

pub fn branch(pc: u32, op: u32) -> Option<u32> {
    if (op >> 25) & 7 != 5 || op >> 28 == 15 {
        return None;
    }
    let rel = ((op << 8) as i32) >> 6;
    pc.checked_add(8)?.checked_add_signed(rel)
}
