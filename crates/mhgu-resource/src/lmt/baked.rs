//! Read the constant and dense (one sample per frame) subset emitted by Writer.
//! Retail clips can also contain sparse curves and other codecs.
use super::Usage;
use binrw::{BinRead, BinWrite};
use glam::Vec4;
use std::io::Cursor;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum Error {
    #[error(transparent)]
    Record(#[from] binrw::Error),
    #[error("LMT range at {offset:#x} ({count} records of {stride} bytes) outside file")]
    Range {
        offset: u32,
        count: u32,
        stride: usize,
    },
    #[error("invalid LMT frame count {frames} or loop point {restart}")]
    Timing { frames: u32, restart: u32 },
    #[error("unsupported baked LMT track type {kind} for usage {usage} on bone {bone}")]
    Format { kind: u8, usage: u8, bone: u8 },
    #[error("expected dense LMT samples on bone {bone}, usage {usage}")]
    Samples { bone: u8, usage: u8 },
}

type Result<T> = std::result::Result<T, Error>;

fn region(bytes: &[u8], offset: u32, count: u32, stride: usize) -> Result<&[u8]> {
    let range = Error::Range {
        offset,
        count,
        stride,
    };
    let start = offset as usize;
    (count as usize)
        .checked_mul(stride)
        .and_then(|n| start.checked_add(n))
        .and_then(|end| bytes.get(start..end))
        .ok_or(range)
}

#[derive(Debug, BinRead, BinWrite)]
#[brw(little, magic = b"LMT\0\x43\0")]
pub struct Directory {
    pub slot_count: u16,
    #[br(count = slot_count)]
    pub offsets: Vec<u32>,
}

#[derive(Debug, BinRead, BinWrite)]
#[brw(little)]
pub struct ClipHeader {
    pub tracks_offset: u32,
    pub track_count: u32,
    pub frames: u32,
    pub loop_frame: u32,
    pub end_translation: [f32; 4],
    pub end_rotation: [f32; 4],
    pub flags: u32,
    pub events_offset: u32,
    pub unknown_38: [u32; 2],
}

#[derive(Debug, BinRead, BinWrite)]
#[brw(little)]
pub struct TrackHeader {
    pub kind: u8,
    pub usage: u8,
    pub unknown_02: u8,
    pub bone: u8,
    pub weight: f32,
    pub data_size: u32,
    pub data_offset: u32,
    pub reference: [f32; 4],
    pub bounds_offset: u32,
}

#[derive(Debug, BinRead, BinWrite)]
#[brw(little)]
pub struct Bounds {
    pub range: [f32; 4],
    pub minimum: [f32; 4],
}

#[derive(Debug, BinRead, BinWrite)]
#[brw(little)]
pub struct EventGroup {
    pub kinds: [u16; 32],
    pub run_count: u32,
    pub runs_offset: u32,
}

#[derive(Debug, BinRead, BinWrite)]
#[brw(little)]
pub struct Run {
    pub mask: u32,
    pub frames: u32,
}

pub struct Clip {
    pub header: ClipHeader,
    pub tracks: Vec<TrackHeader>,
    pub events: [EventGroup; 4],
}

impl Clip {
    /// Read a nonzero slot offset from the directory.
    pub fn at(bytes: &[u8], offset: u32) -> Result<Self> {
        let header = ClipHeader::read(&mut Cursor::new(region(bytes, offset, 1, 64)?))?;
        if header.frames == 0 || header.loop_frame != u32::MAX && header.loop_frame >= header.frames
        {
            return Err(Error::Timing {
                frames: header.frames,
                restart: header.loop_frame,
            });
        }
        let table = region(bytes, header.tracks_offset, header.track_count, 36)?;
        let tracks = table
            .as_chunks::<36>()
            .0
            .iter()
            .map(|row| TrackHeader::read(&mut Cursor::new(row)))
            .collect::<binrw::BinResult<_>>()?;
        let groups = region(bytes, header.events_offset, 4, 72)?;
        let events = <[EventGroup; 4]>::read_le(&mut Cursor::new(groups))?;
        Ok(Self {
            header,
            tracks,
            events,
        })
    }
}

impl EventGroup {
    pub fn runs(&self, bytes: &[u8]) -> Result<Vec<Run>> {
        region(bytes, self.runs_offset, self.run_count, 8)?
            .as_chunks::<8>()
            .0
            .iter()
            .map(|row| Ok(Run::read(&mut Cursor::new(row))?))
            .collect()
    }
}

impl TrackHeader {
    /// Return one value for a constant track. Quantized rotations retain the
    /// stored component magnitudes so callers can check them before normalizing.
    pub fn samples(&self, bytes: &[u8], frames: u32) -> Result<Vec<Vec4>> {
        let invalid = || Error::Samples {
            bone: self.bone,
            usage: self.usage,
        };
        let rotation = self.usage == Usage::Rotation as u8;
        let vector = matches!(self.usage, 1 | 2 | 4);
        let reference = Vec4::from_array(self.reference);
        if self.kind == 1 && vector || self.kind == 2 && rotation {
            if self.data_size != 0 {
                return Err(invalid());
            }
            return Ok(vec![reference]);
        }
        if !(self.kind == 4 && vector || self.kind == 6 && rotation) {
            return Err(Error::Format {
                kind: self.kind,
                usage: self.usage,
                bone: self.bone,
            });
        }
        if frames == 0 || frames.checked_mul(8) != Some(self.data_size) {
            return Err(invalid());
        }
        let data = region(bytes, self.data_offset, frames, 8)?;
        let bounds = if vector {
            let row = region(bytes, self.bounds_offset, 1, 32)?;
            Some(Bounds::read(&mut Cursor::new(row))?)
        } else {
            None
        };
        data.as_chunks::<8>()
            .0
            .iter()
            .enumerate()
            .map(|(i, key)| {
                let word = u64::from_le_bytes(*key);
                let (sample, delta) = if let Some(b) = &bounds {
                    let mut value = reference;
                    for axis in 0..3 {
                        let code = ((word >> (axis * 16)) & 0xffff) as f32;
                        value[axis] = b.minimum[axis] + b.range[axis] * (code / 65535.);
                    }
                    (value, word >> 48)
                } else {
                    let components = [42, 28, 14, 0].map(|shift| {
                        let code = ((word >> shift) & 0x3fffu64) as i32;
                        let signed = if code & 0x2000 != 0 {
                            code - 0x3fff
                        } else {
                            code
                        };
                        signed as f32 / 4095.75
                    });
                    (Vec4::from_array(components), word >> 56)
                };
                if delta != u64::from(i + 1 < frames as usize) {
                    return Err(invalid());
                }
                Ok(sample)
            })
            .collect()
    }
}
