//! Big-endian DCX envelopes. Keep the original compressed stream, even for unknown codecs.
use crate::layout::{read, slice};
use binrw::{BinRead, BinWrite};
use std::io::{Cursor, Read, Seek, SeekFrom};
use thiserror::Error;

type Result<T> = std::result::Result<T, DcxError>;

#[derive(Debug, Error)]
pub enum DcxError {
    #[error("cannot read DCX record")]
    Read(#[from] std::io::Error),
    #[error("DCX record is {size} bytes, limit {limit}")]
    RecordLimit { size: u64, limit: usize },
    #[error(transparent)]
    Layout(#[from] crate::LayoutError),
    #[error("cannot write DCX header")]
    HeaderWrite(#[from] binrw::Error),
    #[error("unsupported DCX section offsets or lengths")]
    UnsupportedLayout,
    #[error("unsupported DCX codec {}",String::from_utf8_lossy(.0))]
    UnsupportedCodec([u8; 4]),
    #[error("DCX expands to {size} bytes, limit {limit}")]
    SizeLimit { size: usize, limit: usize },
    #[error("DCX packed length {actual} differs from declared length {expected}")]
    PackedSize { expected: usize, actual: usize },
    #[error("{codec} output length {actual} differs from declared length {expected}")]
    OutputSize {
        codec: &'static str,
        expected: usize,
        actual: usize,
    },
    #[error("KRAK decompression failed")]
    Kraken(#[from] oozextract::OozError),
    #[error("zlib decompression failed")]
    Zlib(#[from] flate2::DecompressError),
    #[error("truncated zlib stream at {offset:#x}")]
    TruncatedZlib { offset: usize },
    #[error("zstd decompression failed: {0}")]
    Zstd(String),
}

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

/// Read one plain DCX envelope at a known byte offset without consuming the
/// next record. The bound covers the header and compressed payload together.
pub fn read_record(source: &mut (impl Read + Seek), offset: u64, limit: usize) -> Result<Vec<u8>> {
    source.seek(SeekFrom::Start(offset))?;
    let mut bytes = vec![0; Dcx::HEADER_SIZE];
    source.read_exact(&mut bytes)?;
    let header: Header = read(&bytes)?;
    let size = Dcx::HEADER_SIZE as u64 + u64::from(header.packed_size);
    if size > limit as u64 {
        return Err(DcxError::RecordLimit { size, limit });
    }
    bytes.resize(size as usize, 0);
    source.read_exact(&mut bytes[Dcx::HEADER_SIZE..])?;
    Ok(bytes)
}

impl<'a> Dcx<'a> {
    pub const HEADER_SIZE: usize = 0x4c;

    pub fn parse(bytes: &'a [u8]) -> Result<Self> {
        let header: Header = read(slice(bytes, 0, Self::HEADER_SIZE as u64)?)?;
        if (
            header.dcs_offset,
            header.dcp_offset,
            header.dca_offset,
            header.payload_offset,
            header.dcp_size,
            header.dca_size,
        ) != (0x18, 0x24, 0x44, 0x4c, 0x20, 8)
        {
            return Err(DcxError::UnsupportedLayout);
        }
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
        if size > max_size {
            return Err(DcxError::SizeLimit {
                size,
                limit: max_size,
            });
        }
        match &self.header.codec {
            b"KRAK" => {
                let mut out = vec![0; size];
                let n = oozextract::Extractor::new().read_from_slice(self.packed, &mut out)?;
                if n != size {
                    return Err(DcxError::OutputSize {
                        codec: "KRAK",
                        expected: size,
                        actual: n,
                    });
                }
                Ok(out)
            }
            b"DFLT" => inflate(self.packed, size),
            b"ZSTD" => decompress_zstd(self.packed, size),
            codec => Err(DcxError::UnsupportedCodec(*codec)),
        }
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let expected = self.header.packed_size as usize;
        if self.packed.len() != expected {
            return Err(DcxError::PackedSize {
                expected,
                actual: self.packed.len(),
            });
        }
        let mut out = Cursor::new(Vec::new());
        self.header.write_be(&mut out)?;
        let mut bytes = out.into_inner();
        bytes.extend_from_slice(self.packed);
        bytes.extend_from_slice(self.trailing);
        Ok(bytes)
    }
}

fn decompress_zstd(bytes: &[u8], size: usize) -> Result<Vec<u8>> {
    let mut decoder = ruzstd::decoding::StreamingDecoder::new(bytes)
        .map_err(|e| DcxError::Zstd(e.to_string()))?;
    let mut out = Vec::with_capacity(size.min(1 << 20));
    (&mut decoder)
        .take((size as u64).saturating_add(1))
        .read_to_end(&mut out)
        .map_err(|e| DcxError::Zstd(e.to_string()))?;
    if out.len() != size {
        return Err(DcxError::OutputSize {
            codec: "ZSTD",
            expected: size,
            actual: out.len(),
        });
    }
    Ok(out)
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
        if end > size || (status == flate2::Status::StreamEnd && end != size) {
            return Err(DcxError::OutputSize {
                codec: "zlib",
                expected: size,
                actual: end,
            });
        }
        let produced = end - out.len();
        out.extend_from_slice(&chunk[..produced]);
        if status == flate2::Status::StreamEnd {
            return Ok(out);
        }
        if produced == 0 && decoder.total_in() as usize == start {
            return Err(DcxError::TruncatedZlib { offset: start });
        }
    }
}
