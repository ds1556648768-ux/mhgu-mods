//! Big-endian DCX envelopes. Keep the original compressed stream, even for unknown codecs.
use crate::layout::{read, slice};
use anyhow::{Context, Result, bail, ensure};
use binrw::{BinRead, BinWrite};
use std::io::Cursor;

#[derive(Debug, Clone, BinRead, BinWrite)]
#[brw(big, magic = b"DCX\0")]
pub struct Header {
    pub version: u32,
    pub dcs_offset: u32,
    pub dcp_offset: u32,
    pub dca_offset: u32,
    pub payload_offset: u32,
    #[brw(magic = b"DCS\0")]
    pub unpacked_size: u32,
    pub packed_size: u32,
    #[brw(magic = b"DCP\0")]
    pub codec: [u8; 4],
    pub dcp_size: u32,
    pub level: u8,
    pub unknown_31: [u8; 3],
    pub unknown_34: u32,
    pub unknown_38: u32,
    pub unknown_3c: u32,
    pub flags: u32,
    #[brw(magic = b"DCA\0")]
    pub dca_size: u32,
}

#[derive(Debug)]
pub struct Dcx<'a> {
    pub header: Header,
    pub packed: &'a [u8],
    pub trailing: &'a [u8],
}

impl<'a> Dcx<'a> {
    pub const HEADER_SIZE: usize = 0x4c;

    pub fn parse(bytes: &'a [u8]) -> Result<Self> {
        let header: Header = read(slice(bytes, 0, Self::HEADER_SIZE as u64)?)?;
        ensure!(
            (
                header.dcs_offset,
                header.dcp_offset,
                header.dca_offset,
                header.payload_offset,
                header.dcp_size,
                header.dca_size
            ) == (0x18, 0x24, 0x44, 0x4c, 0x20, 8),
            "unsupported DCX layout"
        );
        let packed = slice(
            bytes,
            header.payload_offset.into(),
            header.packed_size.into(),
        )?;
        Ok(Self {
            header,
            packed,
            trailing: &bytes[Self::HEADER_SIZE + packed.len()..],
        })
    }

    pub fn unpack(&self, max_size: usize) -> Result<Vec<u8>> {
        let size = self.header.unpacked_size as usize;
        ensure!(
            size <= max_size,
            "DCX expands to {size} bytes, limit {max_size}"
        );
        match &self.header.codec {
            b"KRAK" => {
                let mut out = vec![0; size];
                let n = oozextract::Extractor::new()
                    .read_from_slice(self.packed, &mut out)
                    .context("DCX KRAK")?;
                ensure!(n == size, "unexpected KRAK output length {n}");
                Ok(out)
            }
            b"DFLT" => inflate(self.packed, size),
            codec => bail!("unsupported DCX codec {codec:?}"),
        }
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        ensure!(
            self.packed.len() == self.header.packed_size as usize,
            "DCX packed size changed"
        );
        let mut out = Cursor::new(Vec::new());
        self.header.write_be(&mut out)?;
        let mut bytes = out.into_inner();
        bytes.extend_from_slice(self.packed);
        bytes.extend_from_slice(self.trailing);
        Ok(bytes)
    }
}

pub(crate) fn inflate(bytes: &[u8], size: usize) -> Result<Vec<u8>> {
    // A short stream can produce every expected output byte yet lack the final checksum.
    let mut decoder = flate2::Decompress::new(true);
    let mut out = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        let start = decoder.total_in() as usize;
        let status =
            decoder.decompress(&bytes[start..], &mut chunk, flate2::FlushDecompress::None)?;
        let end = decoder.total_out() as usize;
        ensure!(end <= size, "zlib output exceeds declared size");
        let produced = end - out.len();
        out.extend_from_slice(&chunk[..produced]);
        if status == flate2::Status::StreamEnd {
            ensure!(end == size, "zlib output length {end} != {size}");
            return Ok(out);
        }
        ensure!(
            produced > 0 || decoder.total_in() as usize > start,
            "truncated zlib stream"
        );
    }
}
