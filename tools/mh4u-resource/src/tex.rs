//! MH4U 3DS `TEX\0` (`0xA5` PICA200 tiled RGBA/RGB/LA/L/A/ETC1/ETC1A4) decoder.
use crate::u32_le;
use anyhow::{Result, bail, ensure};

pub const FMT_RGBA4444: u8 = 0x01;
pub const FMT_RGBA5551: u8 = 0x02;
pub const FMT_RGBA8888: u8 = 0x03;
pub const FMT_RGB565: u8 = 0x04;
pub const FMT_A8: u8 = 0x05;
pub const FMT_L8: u8 = 0x06;
pub const FMT_LA8: u8 = 0x07;
pub const FMT_ETC1: u8 = 0x0b;
pub const FMT_ETC1A4: u8 = 0x0c;
pub const FMT_A4: u8 = 0x0e;
pub const FMT_L4: u8 = 0x0f;
pub const FMT_LA4: u8 = 0x10;
pub const FMT_RGB888: u8 = 0x11;

const PICA_MORTON_8X8: [usize; 64] = [
    0, 1, 4, 5, 16, 17, 20, 21,
    2, 3, 6, 7, 18, 19, 22, 23,
    8, 9, 12, 13, 24, 25, 28, 29,
    10, 11, 14, 15, 26, 27, 30, 31,
    32, 33, 36, 37, 48, 49, 52, 53,
    34, 35, 38, 39, 50, 51, 54, 55,
    40, 41, 44, 45, 56, 57, 60, 61,
    42, 43, 46, 47, 58, 59, 62, 63,
];

const ETC1_MODIFIERS: [[i32; 4]; 8] = [
    [2, 8, -2, -8],
    [5, 17, -5, -17],
    [9, 29, -9, -29],
    [13, 42, -13, -42],
    [18, 60, -18, -60],
    [24, 80, -24, -80],
    [33, 106, -33, -106],
    [47, 183, -47, -183],
];

#[derive(Clone, Debug)]
pub struct DecodedTexture {
    pub width: u32,
    pub height: u32,
    pub format: u8,
    pub faces: u8,
    pub mip_count: u8,
    /// Decoded base mip (mip 0) RGBA8 for each face (`faces.len() == faces`).
    pub face_rgba: Vec<Vec<u8>>,
}

impl DecodedTexture {
    pub fn rgba(&self) -> &[u8] {
        &self.face_rgba[0]
    }
}

fn clamp_u8(v: i32) -> u8 {
    v.clamp(0, 255) as u8
}

fn expand_4to8(v: i32) -> i32 {
    (v << 4) | v
}

fn expand_5to8(v: i32) -> i32 {
    (v << 3) | (v >> 2)
}

fn decode_etc1_block_le(block: &[u8], out_rgb: &mut [[u8; 3]; 16]) {
    // 3DS stores ETC1 64-bit color words in little-endian byte order;
    // reading as LE u64 directly places the high 32-bit header in bits 63..32
    // and the low 32-bit pixel index tables in bits 31..0 (standard ETC1 bit layout).
    let raw = u64::from_le_bytes(block[..8].try_into().unwrap());
    let hi = (raw >> 32) as u32;
    let lo = raw as u32;

    let flip = (hi & 1) != 0;
    let diff = (hi & 2) != 0;
    let table1 = ((hi >> 5) & 7) as usize;
    let table2 = ((hi >> 2) & 7) as usize;

    let (r1, g1, b1, r2, g2, b2) = if diff {
        let r1_5 = ((hi >> 27) & 31) as i32;
        let g1_5 = ((hi >> 19) & 31) as i32;
        let b1_5 = ((hi >> 11) & 31) as i32;
        let dr = (((hi >> 24) & 7) as i32) - if ((hi >> 26) & 1) != 0 { 8 } else { 0 };
        let dg = (((hi >> 16) & 7) as i32) - if ((hi >> 18) & 1) != 0 { 8 } else { 0 };
        let db = (((hi >> 8) & 7) as i32) - if ((hi >> 10) & 1) != 0 { 8 } else { 0 };
        (
            expand_5to8(r1_5),
            expand_5to8(g1_5),
            expand_5to8(b1_5),
            expand_5to8((r1_5 + dr).clamp(0, 31)),
            expand_5to8((g1_5 + dg).clamp(0, 31)),
            expand_5to8((b1_5 + db).clamp(0, 31)),
        )
    } else {
        (
            expand_4to8(((hi >> 28) & 15) as i32),
            expand_4to8(((hi >> 20) & 15) as i32),
            expand_4to8(((hi >> 12) & 15) as i32),
            expand_4to8(((hi >> 24) & 15) as i32),
            expand_4to8(((hi >> 16) & 15) as i32),
            expand_4to8(((hi >> 8) & 15) as i32),
        )
    };

    // Pixel index inside 4x4 block is column-major: p = x * 4 + y.
    for y in 0..4usize {
        for x in 0..4usize {
            let p = x * 4 + y;
            let lsb = (lo >> p) & 1;
            let msb = (lo >> (p + 16)) & 1;
            let mod_idx = ((msb << 1) | lsb) as usize;
            let sub2 = if flip { y >= 2 } else { x >= 2 };
            let (br, bg, bb, tab) = if sub2 {
                (r2, g2, b2, table2)
            } else {
                (r1, g1, b1, table1)
            };
            let delta = ETC1_MODIFIERS[tab][mod_idx];
            out_rgb[y * 4 + x] = [
                clamp_u8(br + delta),
                clamp_u8(bg + delta),
                clamp_u8(bb + delta),
            ];
        }
    }
}

fn decode_pica_etc1_plane(src: &[u8], width: usize, height: usize, has_alpha: bool) -> Result<Vec<u8>> {
    let block_bytes = if has_alpha { 16 } else { 8 };
    let tiles_x = width.div_ceil(8);
    let tiles_y = height.div_ceil(8);
    let total_blocks = tiles_x * tiles_y * 4;
    ensure!(
        src.len() >= total_blocks * block_bytes,
        "truncated ETC1 plane: need {} bytes for {}x{} (alpha={has_alpha}), got {}",
        total_blocks * block_bytes,
        width,
        height,
        src.len()
    );

    let mut rgba = vec![0u8; width * height * 4];
    let mut rgb_block = [[0u8; 3]; 16];

    for ty in 0..tiles_y {
        for tx in 0..tiles_x {
            let tile_base = (ty * tiles_x + tx) * 4;
            for sub in 0..4usize {
                let bx = tx * 8 + (sub & 1) * 4;
                let by = ty * 8 + ((sub >> 1) & 1) * 4;
                let off = (tile_base + sub) * block_bytes;
                let (alpha64, color_slice) = if has_alpha {
                    (
                        u64::from_le_bytes(src[off..off + 8].try_into().unwrap()),
                        &src[off + 8..off + 16],
                    )
                } else {
                    (u64::MAX, &src[off..off + 8])
                };
                decode_etc1_block_le(color_slice, &mut rgb_block);

                for py in 0..4usize {
                    let y = by + py;
                    if y >= height {
                        continue;
                    }
                    for px in 0..4usize {
                        let x = bx + px;
                        if x >= width {
                            continue;
                        }
                        let rgb = rgb_block[py * 4 + px];
                        let a = if has_alpha {
                            let a_idx = px * 4 + py;
                            (((alpha64 >> (a_idx * 4)) & 0xf) as u8) * 17
                        } else {
                            255
                        };
                        let dst = (y * width + x) * 4;
                        rgba[dst] = rgb[0];
                        rgba[dst + 1] = rgb[1];
                        rgba[dst + 2] = rgb[2];
                        rgba[dst + 3] = a;
                    }
                }
            }
        }
    }
    Ok(rgba)
}

fn decode_pica_tiled_plane(
    src: &[u8],
    width: usize,
    height: usize,
    format: u8,
) -> Result<Vec<u8>> {
    let tiles_x = width.div_ceil(8);
    let tiles_y = height.div_ceil(8);
    let total_px = tiles_x * tiles_y * 64;
    let needed = match format {
        FMT_A4 | FMT_L4 => total_px / 2,
        FMT_A8 | FMT_L8 | FMT_LA4 => total_px,
        FMT_RGBA4444 | FMT_RGBA5551 | FMT_RGB565 | FMT_LA8 => total_px * 2,
        FMT_RGB888 => total_px * 3,
        FMT_RGBA8888 => total_px * 4,
        other => bail!("unsupported PICA tiled format 0x{other:02x}"),
    };
    ensure!(
        src.len() >= needed,
        "truncated PICA plane (fmt 0x{format:02x}): need {needed} bytes for {width}x{height}, got {}",
        src.len()
    );
    let mut rgba = vec![0u8; width * height * 4];
    for ty in 0..tiles_y {
        for tx in 0..tiles_x {
            let tile_base = (ty * tiles_x + tx) * 64;
            for py in 0..8usize {
                let y = ty * 8 + py;
                if y >= height {
                    continue;
                }
                for px in 0..8usize {
                    let x = tx * 8 + px;
                    if x >= width {
                        continue;
                    }
                    let idx = tile_base + PICA_MORTON_8X8[py * 8 + px];
                    let [r, g, b, a] = match format {
                        FMT_RGBA4444 => {
                            let val = u16::from_le_bytes([src[idx * 2], src[idx * 2 + 1]]);
                            [
                                (((val >> 12) & 0xf) as u8) * 17,
                                (((val >> 8) & 0xf) as u8) * 17,
                                (((val >> 4) & 0xf) as u8) * 17,
                                ((val & 0xf) as u8) * 17,
                            ]
                        }
                        FMT_RGBA5551 => {
                            let val = u16::from_le_bytes([src[idx * 2], src[idx * 2 + 1]]);
                            [
                                expand_5to8(((val >> 11) & 31) as i32) as u8,
                                expand_5to8(((val >> 6) & 31) as i32) as u8,
                                expand_5to8(((val >> 1) & 31) as i32) as u8,
                                if (val & 1) != 0 { 255 } else { 0 },
                            ]
                        }
                        FMT_RGB565 => {
                            let val = u16::from_le_bytes([src[idx * 2], src[idx * 2 + 1]]);
                            let g6 = ((val >> 5) & 63) as u8;
                            [
                                expand_5to8(((val >> 11) & 31) as i32) as u8,
                                (g6 << 2) | (g6 >> 4),
                                expand_5to8((val & 31) as i32) as u8,
                                255,
                            ]
                        }
                        FMT_RGB888 => [src[idx * 3 + 2], src[idx * 3 + 1], src[idx * 3], 255],
                        FMT_RGBA8888 => [
                            src[idx * 4 + 3],
                            src[idx * 4 + 2],
                            src[idx * 4 + 1],
                            src[idx * 4],
                        ],
                        FMT_A8 => [255, 255, 255, src[idx]],
                        FMT_L8 => {
                            let l = src[idx];
                            [l, l, l, 255]
                        }
                        FMT_LA8 => {
                            let a = src[idx * 2];
                            let l = src[idx * 2 + 1];
                            [l, l, l, a]
                        }
                        FMT_A4 => {
                            let nib = if (idx & 1) == 0 {
                                src[idx / 2] & 0xf
                            } else {
                                src[idx / 2] >> 4
                            };
                            [255, 255, 255, nib * 17]
                        }
                        FMT_L4 => {
                            let nib = if (idx & 1) == 0 {
                                src[idx / 2] & 0xf
                            } else {
                                src[idx / 2] >> 4
                            };
                            let l = nib * 17;
                            [l, l, l, 255]
                        }
                        FMT_LA4 => {
                            let b = src[idx];
                            let a = (b & 0xf) * 17;
                            let l = (b >> 4) * 17;
                            [l, l, l, a]
                        }
                        _ => unreachable!(),
                    };
                    let dst = (y * width + x) * 4;
                    rgba[dst] = r;
                    rgba[dst + 1] = g;
                    rgba[dst + 2] = b;
                    rgba[dst + 3] = a;
                }
            }
        }
    }
    Ok(rgba)
}

/// Decode MH4U 3DS `TEX\0` (version byte `0xA5`, 2D or 6-face cubemap).
pub fn decode(data: &[u8]) -> Result<DecodedTexture> {
    ensure!(
        data.len() >= 16 && &data[..4] == b"TEX\0",
        "expected MH4U TEX\\0 header"
    );
    let version_word = u32_le(data, 4)?;
    ensure!(
        (version_word & 0xff) == 0xa5,
        "expected MH4U 3DS TEX version 0xA5, got 0x{version_word:08x}"
    );
    let dims = u32_le(data, 8)?;
    let mip_count = (dims & 0x3f) as u8;
    let width = (dims >> 6) & 0x1fff;
    let height = (dims >> 19) & 0x1fff;
    let faces = data[12];
    let format = data[13];
    ensure!(
        width > 0 && height > 0 && mip_count > 0 && matches!(faces, 1 | 6),
        "invalid MH4U TEX metadata: {width}x{height}, mips={mip_count}, faces={faces}"
    );
    let tiles = (width as usize).div_ceil(8) * (height as usize).div_ceil(8);
    let plane_bytes = match format {
        FMT_A4 | FMT_L4 | FMT_ETC1 => tiles * 32,
        FMT_A8 | FMT_L8 | FMT_LA4 | FMT_ETC1A4 => tiles * 64,
        FMT_RGBA4444 | FMT_RGBA5551 | FMT_RGB565 | FMT_LA8 => tiles * 128,
        FMT_RGB888 => tiles * 192,
        FMT_RGBA8888 => tiles * 256,
        other => bail!("unsupported MH4U TEX format 0x{other:02x}"),
    };

    let offset_table_pos = if faces == 6 { 0x7cusize } else { 0x10usize };
    let total_mips = usize::from(faces) * usize::from(mip_count);
    let data_base = offset_table_pos + total_mips * 4;
    ensure!(data_base <= data.len(), "truncated MH4U TEX mip table");

    let mut face_rgba = Vec::with_capacity(usize::from(faces));
    for f in 0..usize::from(faces) {
        let mip0_idx = f * usize::from(mip_count);
        let rel = u32_le(data, offset_table_pos + mip0_idx * 4)? as usize;
        let abs = if rel == 0 || rel < offset_table_pos {
            data_base + rel
        } else if rel + plane_bytes <= data.len() {
            rel
        } else {
            data_base + rel
        };
        let slice = data
            .get(abs..)
            .ok_or_else(|| anyhow::anyhow!("MH4U TEX face {f} offset 0x{abs:x} out of bounds"))?;
        let rgba = match format {
            FMT_ETC1 => decode_pica_etc1_plane(slice, width as usize, height as usize, false)?,
            FMT_ETC1A4 => decode_pica_etc1_plane(slice, width as usize, height as usize, true)?,
            _ => decode_pica_tiled_plane(slice, width as usize, height as usize, format)?,
        };
        face_rgba.push(rgba);
    }

    Ok(DecodedTexture {
        width,
        height,
        format,
        faces,
        mip_count,
        face_rgba,
    })
}
