//! Decode MHXR mobile TEX v9 (PVRTC4 0x0B/0x0D, ETC1 0x0A, RGBA4 0x07) into RGBA8.
//! Author / Credit: knivesphere (Bilibili / B站ID: knivesphere)
use anyhow::{Context, Result, bail, ensure};

pub struct DecodedImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

fn u32_le(b: &[u8], at: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(
        b.get(at..at + 4)
            .context("short TEX v9 field")?
            .try_into()?,
    ))
}

/// Decode MHXR iOS/Android TEX v9 (base mip level 0) to linear RGBA8.
pub fn decode(data: &[u8]) -> Result<DecodedImage> {
    ensure!(
        data.len() >= 16 && &data[..4] == b"TEX " && data[4..6] == [9, 0],
        "expected MHXR TEX v9"
    );
    let fmt = data[6];
    let dims = u32_le(data, 12)?;
    let width = dims & 8191;
    let height = (dims >> 13) & 8191;
    ensure!(width > 0 && height > 0, "empty TEX v9 dimensions");
    let w = width as usize;
    let h = height as usize;

    let rgba = match fmt {
        // Linear RGBA8 (32bpp) — used by high-quality MHXR effect textures (*_HQ_NOMIP.tex)
        0x01 => {
            let expected = w * h * 4;
            let payload_off = if data.len() == 16 + expected {
                16
            } else if data.len() >= 40 + expected {
                40
            } else {
                bail!("unexpected RGBA8 TEX v9 size {}", data.len());
            };
            data[payload_off..payload_off + expected].to_vec()
        }
        // RGBA4444 (16bpp) — used by UI weapon icons (acaxe001_00_LP4_NOMIP.tex)
        0x07 => {
            let expected = w * h * 2;
            let payload_off = if data.len() == 16 + expected {
                16
            } else if data.len() >= 40 + expected {
                40
            } else {
                bail!("unexpected RGBA4 TEX v9 size {}", data.len());
            };
            let src = &data[payload_off..payload_off + expected];
            let mut out = Vec::with_capacity(w * h * 4);
            for pair in src.as_chunks::<2>().0 {
                let px = u16::from_le_bytes([pair[0], pair[1]]);
                // OpenGL ES GL_UNSIGNED_SHORT_4_4_4_4 (RGBA4444): high nibble R -> low nibble A
                let r = ((px >> 12) & 0xF) as u8;
                let g = ((px >> 8) & 0xF) as u8;
                let b = ((px >> 4) & 0xF) as u8;
                let a = (px & 0xF) as u8;
                out.extend_from_slice(&[r * 17, g * 17, b * 17, a * 17]);
            }
            out
        }
        // ETC1 (Android)
        0x0a => {
            let expected = (w.div_ceil(4) * h.div_ceil(4)) * 8;
            let payload_off = if data.len() >= 40 + expected { 40 } else { 16 };
            let src = data
                .get(payload_off..payload_off + expected)
                .context("short ETC1 TEX v9")?;
            let mut bgra = vec![0u32; w * h];
            texture2ddecoder::decode_etc1(src, w, h, &mut bgra)
                .map_err(|e| anyhow::anyhow!("ETC1 decode error: {e}"))?;
            bgra_u32_to_rgba(&bgra)
        }
        // PVRTC 4bpp RGB (0x0B) or RGBA (0x0D) — native iOS payload starts at offset 16
        0x0b | 0x0d => {
            let expected = (w.max(8) * h.max(8)) / 2;
            let payload_off = if data.len() >= 40 && u32_le(data, 16)? == 40 {
                // Android multi-variant container: pvr_offset is at +20
                u32_le(data, 20)? as usize
            } else {
                16
            };
            let src = data
                .get(payload_off..payload_off + expected)
                .context("short PVRTC4 TEX v9")?;
            let mut bgra = vec![0u32; w * h];
            texture2ddecoder::decode_pvrtc_4bpp(src, w, h, &mut bgra)
                .map_err(|e| anyhow::anyhow!("PVRTC4 decode error: {e}"))?;
            let mut out = bgra_u32_to_rgba(&bgra);
            if fmt == 0x0b {
                for px in out.as_chunks_mut::<4>().0 {
                    px[3] = 255;
                }
            }
            out
        }
        other => bail!("unsupported MHXR TEX v9 format 0x{other:02x}"),
    };

    Ok(DecodedImage {
        width,
        height,
        rgba,
    })
}

fn bgra_u32_to_rgba(bgra: &[u32]) -> Vec<u8> {
    // texture2ddecoder outputs 0xAARRGGBB (little-endian [B, G, R, A])
    let mut out = Vec::with_capacity(bgra.len() * 4);
    for &p in bgra {
        let a = ((p >> 24) & 0xFF) as u8;
        let r = ((p >> 16) & 0xFF) as u8;
        let g = ((p >> 8) & 0xFF) as u8;
        let b = (p & 0xFF) as u8;
        out.extend_from_slice(&[r, g, b, a]);
    }
    out
}
