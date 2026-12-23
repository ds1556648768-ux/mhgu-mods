//! Packed transform tracks. Keep quantized points, alignment and mask bits intact.
//! Positions and scales store one scalar per spline axis, interleaved by control point.
use super::animation::SplineAnimation;
use crate::layout::{read, records};
use anyhow::{Context, Result, bail, ensure};
use binrw::{BinRead, BinWrite};
use std::io::Cursor;

#[derive(Clone, Debug, BinRead, BinWrite)]
pub struct Mask {
    pub quantization: u8,
    pub translation: u8,
    pub rotation: u8,
    pub scale: u8,
}

#[derive(Clone, Debug, BinRead, BinWrite)]
#[brw(little)]
pub struct Knots {
    pub last_control_point: u16,
    pub degree: u8,
    #[br(count=usize::from(last_control_point)+usize::from(degree)+2)]
    pub values: Vec<u8>,
}

impl Knots {
    pub fn point_count(&self) -> usize {
        usize::from(self.last_control_point) + 1
    }
}

#[derive(Debug)]
pub enum Axis {
    Default,
    Static(f32),
    Spline { min: f32, max: f32 },
}

#[derive(Debug)]
pub enum Scalars<'a> {
    Bits8(&'a [u8]),
    Bits16(Vec<u16>),
}

#[derive(Debug)]
pub struct Vector<'a> {
    pub knots: Option<Knots>,
    pub knot_padding: &'a [u8],
    pub axes: [Axis; 3],
    pub points: Scalars<'a>,
    pub padding: &'a [u8],
}

#[derive(Debug)]
pub enum Quaternions<'a> {
    Polar32(Vec<u32>),
    ThreeComp40(&'a [[u8; 5]]),
    ThreeComp48(Vec<[u16; 3]>),
    Uncompressed(Vec<[f32; 4]>),
}

#[derive(Debug)]
pub struct Rotation<'a> {
    pub knots: Option<Knots>,
    pub knot_padding: &'a [u8],
    /// Zero, one or multiple values for identity, constant or spline rotation.
    pub points: Quaternions<'a>,
    pub padding: &'a [u8],
}

#[derive(Debug)]
pub struct Track<'a> {
    pub mask: Mask,
    pub translation: Vector<'a>,
    pub rotation: Rotation<'a>,
    pub scale: Vector<'a>,
}

#[derive(Debug)]
pub struct Block<'a> {
    pub offset: u32,
    pub mask_tail: &'a [u8],
    pub tracks: Vec<Track<'a>>,
    pub transform_tail: &'a [u8],
    pub float_data_and_padding: &'a [u8],
}

struct Stream<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Stream<'a> {
    fn take(&mut self, len: usize) -> Result<&'a [u8]> {
        let end = self
            .pos
            .checked_add(len)
            .context("spline length overflow")?;
        let bytes = self
            .data
            .get(self.pos..end)
            .context("truncated spline block")?;
        self.pos = end;
        Ok(bytes)
    }

    fn align(&mut self, n: usize) -> Result<&'a [u8]> {
        self.take((n - self.pos % n) % n)
    }

    fn knots(&mut self, flags: u8, alignment: usize) -> Result<(Option<Knots>, &'a [u8])> {
        if flags & 0xf0 == 0 {
            return Ok((None, &[]));
        }
        let mut cursor = Cursor::new(&self.data[self.pos..]);
        let knots = Knots::read_le(&mut cursor)?;
        self.pos += cursor.position() as usize;
        ensure!(knots.values.is_sorted(), "unordered spline knots");
        Ok((Some(knots), self.align(alignment)?))
    }

    fn vector(&mut self, flags: u8, quantization: u8) -> Result<Vector<'a>> {
        ensure!(flags & 0x88 == 0, "unexpected vector W channel");
        let (knots, knot_padding) = self.knots(flags, 4)?;
        let mut axes = [Axis::Default, Axis::Default, Axis::Default];
        for (i, axis) in axes.iter_mut().enumerate() {
            if flags & (0x10 << i) != 0 {
                let [min, max] = read(self.take(8)?)?;
                *axis = Axis::Spline { min, max };
            } else if flags & (1 << i) != 0 {
                *axis = Axis::Static(read(self.take(4)?)?);
            }
        }
        let n = knots.as_ref().map_or(0, Knots::point_count) * (flags >> 4).count_ones() as usize;
        let points = match quantization {
            0 => Scalars::Bits8(self.take(n)?),
            1 => Scalars::Bits16(records(self.take(n * 2)?, 2)?),
            v => bail!("unsupported scalar quantization {v}"),
        };
        Ok(Vector {
            knots,
            knot_padding,
            axes,
            points,
            padding: self.align(4)?,
        })
    }

    fn rotation(&mut self, flags: u8, quantization: u8) -> Result<Rotation<'a>> {
        let alignment = match quantization {
            0 | 5 => 4,
            1 => 1,
            2 => 2,
            v => bail!("unsupported rotation quantization {v}"),
        };
        let (knots, knot_padding) = self.knots(flags, alignment)?;
        let n = knots
            .as_ref()
            .map_or(usize::from(flags != 0), Knots::point_count);
        let points = match quantization {
            0 => Quaternions::Polar32(records(self.take(n * 4)?, 4)?),
            1 => Quaternions::ThreeComp40(self.take(n * 5)?.as_chunks::<5>().0),
            2 => Quaternions::ThreeComp48(records(self.take(n * 6)?, 6)?),
            5 => Quaternions::Uncompressed(records(self.take(n * 16)?, 16)?),
            _ => unreachable!(),
        };
        Ok(Rotation {
            knots,
            knot_padding,
            points,
            padding: self.align(4)?,
        })
    }
}

impl<'a> SplineAnimation<'a> {
    /// Read one block on demand. Float offsets are relative to the start of their own block.
    pub fn block(&self, index: usize) -> Result<Block<'a>> {
        ensure!(self.header.endian == 0, "unsupported spline byte order");
        let offset = *self.block_offsets.get(index).context("missing block")?;
        let end = self
            .block_offsets
            .get(index + 1)
            .map_or(self.data.len(), |&v| v as usize);
        let bytes = self
            .data
            .get(offset as usize..end)
            .context("invalid block range")?;
        let split = *self
            .float_block_offsets
            .get(index)
            .context("missing float offset")? as usize;
        let (data, float_data_and_padding) = bytes
            .split_at_checked(split)
            .context("float offset outside block")?;
        let mut stream = Stream { data, pos: 0 };
        let masks = stream.take(self.header.mask_and_quantization_size as usize)?;
        let count = self.header.animation.transform_tracks as usize;
        let (masks, mask_tail) = masks
            .split_at_checked(count.checked_mul(4).context("mask size overflow")?)
            .context("truncated track masks")?;
        let mut tracks = Vec::new();
        for bytes in masks.as_chunks::<4>().0 {
            let mask: Mask = read(bytes)?;
            let q = mask.quantization;
            let translation = stream.vector(mask.translation, q & 3)?;
            let rotation = stream.rotation(mask.rotation, (q >> 2) & 15)?;
            let scale = stream.vector(mask.scale, q >> 6)?;
            tracks.push(Track {
                mask,
                translation,
                rotation,
                scale,
            });
        }
        Ok(Block {
            offset,
            mask_tail,
            tracks,
            transform_tail: &data[stream.pos..],
            float_data_and_padding,
        })
    }
}

impl Block<'_> {
    /// Reassemble every channel from its parsed values, including the original alignment bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut out = Cursor::new(Vec::new());
        for t in &self.tracks {
            t.mask.write_le(&mut out)?;
        }
        self.mask_tail.write_le(&mut out)?;
        for t in &self.tracks {
            t.translation.write(&mut out)?;
            let r = &t.rotation;
            r.knots.write_le(&mut out)?;
            r.knot_padding.write_le(&mut out)?;
            match &r.points {
                Quaternions::Polar32(v) => v.write_le(&mut out)?,
                Quaternions::ThreeComp40(v) => v.as_flattened().write_le(&mut out)?,
                Quaternions::ThreeComp48(v) => v.write_le(&mut out)?,
                Quaternions::Uncompressed(v) => v.write_le(&mut out)?,
            }
            r.padding.write_le(&mut out)?;
            t.scale.write(&mut out)?;
        }
        self.transform_tail.write_le(&mut out)?;
        self.float_data_and_padding.write_le(&mut out)?;
        Ok(out.into_inner())
    }
}

impl Vector<'_> {
    fn write(&self, out: &mut Cursor<Vec<u8>>) -> Result<()> {
        self.knots.write_le(out)?;
        self.knot_padding.write_le(out)?;
        for axis in &self.axes {
            match axis {
                Axis::Default => (),
                Axis::Static(v) => v.write_le(out)?,
                Axis::Spline { min, max } => [*min, *max].write_le(out)?,
            }
        }
        match &self.points {
            Scalars::Bits8(v) => v.write_le(out)?,
            Scalars::Bits16(v) => v.write_le(out)?,
        }
        self.padding.write_le(out)?;
        Ok(())
    }
}
