//! MHF-Z stage collision mesh (`HITS`, 40-byte header + 2D spatial grid + 56-byte triangles).
//!
//! Verified against `st460.pac` / `st461.pac` and `research/mhfz/out/decompiled.c` (`sub_81700EE8`, `1770166`):
//! - `+0x00..+0x04`: magic `b"HITS"`
//! - `+0x04..+0x08`: `file_size: u32` (`== bytes.len()`)
//! - `+0x08..+0x10`: `cell_width: u32`, `cell_depth: u32` (typically `501 x 501` world units)
//! - `+0x10..+0x18`: `nx: u32`, `nz: u32` (typically `40 x 40` cells covering `0..20040`)
//! - `+0x18..+0x20`: `origin_x: i32`, `origin_z: i32`
//! - `+0x20..+0x24`: `grid_offset_minus8: u32` (`actual_offset = val + 8`, typically `40`)
//! - `+0x24..+0x28`: `tris_offset_minus8: u32` (`actual_offset = val + 8`)
//! - `grid_offset..grid_offset + nx*nz*4`: `nx * nz` cell list offsets (`actual = val + 8`)
//! - `tris_offset..file_size`: 56-byte `HitsTriangle` records:
//!   - `+0x00..+0x04`: `attr: u32` (`b0` = conditional group, `b1` = surface kind, `u16_hi` = flags)
//!   - `+0x04..+0x28`: `vertices: [[f32; 3]; 3]`
//!   - `+0x28..+0x34`: `normal: [f32; 3]`
//!   - `+0x34..+0x38`: `plane_d: f32` (`n · x + plane_d = 0`)

use crate::{Error, Result, read_u32};

pub const HEADER_LEN: usize = 40;
pub const TRIANGLE_LEN: usize = 56;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HitsHeader {
    pub file_size: u32,
    pub cell_width: u32,
    pub cell_depth: u32,
    pub nx: u32,
    pub nz: u32,
    pub origin_x: i32,
    pub origin_z: i32,
    pub grid_offset: usize,
    pub tris_offset: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HitsTriangle {
    pub attr: u32,
    pub vertices: [[f32; 3]; 3],
    pub normal: [f32; 3],
    pub plane_d: f32,
}

impl HitsTriangle {
    /// Conditional collision table slot (`attr & 0xff`, indexed mod 10 via `0x8259C2C0[+0x14]`).
    pub const fn cond_group(&self) -> u8 {
        (self.attr & 0xff) as u8
    }

    /// Surface material kind (`1` = stone, `2` = dirt, `4` = grass, etc.).
    pub const fn surface_kind(&self) -> u8 {
        ((self.attr >> 8) & 0xff) as u8
    }

    /// Upper 16-bit collision flags (`0x0001` = standard active polygon).
    pub const fn flags(&self) -> u16 {
        (self.attr >> 16) as u16
    }

    /// True when this triangle is part of MHF-Z's `y = -5000` world-bounds safety catch plane.
    pub fn is_abyss_catch(&self) -> bool {
        self.attr == 0 && self.vertices.iter().all(|v| v[1] <= -4000.0)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hits {
    pub header: HitsHeader,
    pub cell_offsets: Vec<u32>,
    pub triangles: Vec<HitsTriangle>,
}

fn read_f32(bytes: &[u8], pos: usize) -> Result<f32> {
    Ok(f32::from_bits(read_u32(bytes, pos)?))
}

impl Hits {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        if bytes.len() < HEADER_LEN {
            return Err(Error::new(0, "truncated HITS header"));
        }
        if &bytes[..4] != b"HITS" {
            return Err(Error::new(0, "expected HITS magic"));
        }
        let file_size = read_u32(bytes, 0x04)?;
        if file_size as usize != bytes.len() {
            return Err(Error::new(
                0x04,
                format!("HITS declared size {file_size} != actual {}", bytes.len()),
            ));
        }
        let cell_width = read_u32(bytes, 0x08)?;
        let cell_depth = read_u32(bytes, 0x0c)?;
        let nx = read_u32(bytes, 0x10)?;
        let nz = read_u32(bytes, 0x14)?;
        let origin_x = read_u32(bytes, 0x18)? as i32;
        let origin_z = read_u32(bytes, 0x1c)? as i32;
        let grid_offset = read_u32(bytes, 0x20)?
            .checked_add(8)
            .ok_or_else(|| Error::new(0x20, "HITS grid offset overflow"))?
            as usize;
        let tris_offset = read_u32(bytes, 0x24)?
            .checked_add(8)
            .ok_or_else(|| Error::new(0x24, "HITS triangle offset overflow"))?
            as usize;

        let cell_count = (nx as usize)
            .checked_mul(nz as usize)
            .ok_or_else(|| Error::new(0x10, "HITS grid dimension overflow"))?;
        let cells_end = grid_offset
            .checked_add(
                cell_count
                    .checked_mul(4)
                    .ok_or_else(|| Error::new(0x10, "HITS cell table overflow"))?,
            )
            .ok_or_else(|| Error::new(0x10, "HITS cell table end overflow"))?;
        if grid_offset < HEADER_LEN || cells_end > tris_offset || tris_offset > bytes.len() {
            return Err(Error::new(0x20, "HITS section offsets out of bounds"));
        }
        let rem = bytes.len() - tris_offset;
        if !rem.is_multiple_of(TRIANGLE_LEN) {
            return Err(Error::new(
                tris_offset,
                format!("HITS triangle table ({rem} bytes) is not a multiple of {TRIANGLE_LEN}"),
            ));
        }

        let mut cell_offsets = Vec::with_capacity(cell_count);
        for i in 0..cell_count {
            cell_offsets.push(read_u32(bytes, grid_offset + i * 4)?);
        }

        let tri_count = rem / TRIANGLE_LEN;
        let mut triangles = Vec::with_capacity(tri_count);
        for i in 0..tri_count {
            let base = tris_offset + i * TRIANGLE_LEN;
            let attr = read_u32(bytes, base)?;
            let vertices = [
                [
                    read_f32(bytes, base + 4)?,
                    read_f32(bytes, base + 8)?,
                    read_f32(bytes, base + 12)?,
                ],
                [
                    read_f32(bytes, base + 16)?,
                    read_f32(bytes, base + 20)?,
                    read_f32(bytes, base + 24)?,
                ],
                [
                    read_f32(bytes, base + 28)?,
                    read_f32(bytes, base + 32)?,
                    read_f32(bytes, base + 36)?,
                ],
            ];
            let normal = [
                read_f32(bytes, base + 40)?,
                read_f32(bytes, base + 44)?,
                read_f32(bytes, base + 48)?,
            ];
            let plane_d = read_f32(bytes, base + 52)?;
            triangles.push(HitsTriangle {
                attr,
                vertices,
                normal,
                plane_d,
            });
        }

        Ok(Self {
            header: HitsHeader {
                file_size,
                cell_width,
                cell_depth,
                nx,
                nz,
                origin_x,
                origin_z,
                grid_offset,
                tris_offset,
            },
            cell_offsets,
            triangles,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hits_header_and_56_byte_triangles() {
        let grid_off: u32 = 40;
        let tris_off: u32 = grid_off + 4 * 4 + 8;
        let total_size: u32 = tris_off + 2 * TRIANGLE_LEN as u32;
        let mut buf = Vec::with_capacity(total_size as usize);
        buf.extend_from_slice(b"HITS");
        buf.extend_from_slice(&total_size.to_le_bytes());
        buf.extend_from_slice(&501u32.to_le_bytes());
        buf.extend_from_slice(&501u32.to_le_bytes());
        buf.extend_from_slice(&2u32.to_le_bytes()); // nx
        buf.extend_from_slice(&2u32.to_le_bytes()); // nz
        buf.extend_from_slice(&0i32.to_le_bytes());
        buf.extend_from_slice(&0i32.to_le_bytes());
        buf.extend_from_slice(&(grid_off - 8).to_le_bytes());
        buf.extend_from_slice(&(tris_off - 8).to_le_bytes());
        for _ in 0..4 {
            buf.extend_from_slice(&(grid_off + 16 - 8).to_le_bytes());
        }
        buf.extend_from_slice(&[0xffu8; 8]);

        // Triangle 0: stone floor at y = 12.5 -> plane_d = -12.5
        buf.extend_from_slice(&0x0001_0100u32.to_le_bytes());
        for v in [[0.0f32, 12.5, 0.0], [100.0, 12.5, 0.0], [0.0, 12.5, 100.0]] {
            for c in v {
                buf.extend_from_slice(&c.to_le_bytes());
            }
        }
        for c in [0.0f32, 1.0, 0.0, -12.5] {
            buf.extend_from_slice(&c.to_le_bytes());
        }

        // Triangle 1: y = -5000 abyss catch plane
        buf.extend_from_slice(&0u32.to_le_bytes());
        for v in [
            [0.0f32, -5000.0, 0.0],
            [100.0, -5000.0, 0.0],
            [0.0, -5000.0, 100.0],
        ] {
            for c in v {
                buf.extend_from_slice(&c.to_le_bytes());
            }
        }
        for c in [0.0f32, 1.0, 0.0, 5000.0] {
            buf.extend_from_slice(&c.to_le_bytes());
        }

        let hits = Hits::parse(&buf).unwrap();
        assert_eq!(hits.header.cell_width, 501);
        assert_eq!(hits.header.nx, 2);
        assert_eq!(hits.triangles.len(), 2);
        assert_eq!(hits.triangles[0].surface_kind(), 1);
        assert_eq!(hits.triangles[0].flags(), 1);
        assert_eq!(hits.triangles[0].plane_d, -12.5);
        assert!(!hits.triangles[0].is_abyss_catch());
        assert!(hits.triangles[1].is_abyss_catch());
    }

    #[test]
    fn rejects_bad_magic_or_unaligned_tail() {
        assert!(Hits::parse(b"NOPE").is_err());
        let mut bad = vec![0u8; HEADER_LEN + 3];
        bad[..4].copy_from_slice(b"HITS");
        let len = bad.len() as u32;
        bad[0x04..0x08].copy_from_slice(&len.to_le_bytes());
        bad[0x20..0x24].copy_from_slice(&32u32.to_le_bytes());
        bad[0x24..0x28].copy_from_slice(&32u32.to_le_bytes());
        assert!(Hits::parse(&bad).is_err());
    }
}
