use binrw::{BinRead, BinWrite};
use std::any::type_name;
use std::{collections::BTreeMap, io::Cursor};
use thiserror::Error;

type Result<T> = std::result::Result<T, LayoutError>;

/// Byte ranges are relative to the enclosing resource or HKX section.
#[derive(Debug, Error)]
pub enum LayoutError {
    #[error("range at {offset:#x} of size {size:#x} exceeds {len:#x} bytes")]
    OutOfBounds { offset: u64, size: u64, len: usize },
    #[error("table at {offset:#x} has invalid dimensions {count} × {stride}")]
    TableSize {
        offset: u64,
        count: u64,
        stride: u64,
    },
    #[error("record {offset:#x}..{end:#x} overlaps {start:#x}..{previous_end:#x}")]
    Overlap {
        offset: u64,
        end: u64,
        start: u64,
        previous_end: u64,
    },
    #[error("cannot read {record} at {offset:#x}")]
    Read {
        record: &'static str,
        offset: u64,
        #[source]
        source: binrw::Error,
    },
    #[error("cannot write {record} at {offset:#x}")]
    Write {
        record: &'static str,
        offset: u64,
        #[source]
        source: binrw::Error,
    },
    #[error("{record} at {offset:#x} consumed {actual} bytes, expected {expected}")]
    RecordSize {
        record: &'static str,
        offset: u64,
        expected: usize,
        actual: u64,
    },
    #[error("partial {record} table at {offset:#x}: {len} bytes, stride {stride}")]
    PartialTable {
        record: &'static str,
        offset: u64,
        len: usize,
        stride: usize,
    },
    #[error("UTF-16 name at {offset:#x} starts beyond string area ending at {limit:#x}")]
    NameOffset { offset: u64, limit: u64 },
    #[error("unterminated UTF-16 name at {offset:#x}")]
    UnterminatedName { offset: u64 },
}

/// Bytes whose meaning or internal layout has not been established, including alignment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Raw<'a> {
    pub offset: u64,
    pub bytes: &'a [u8],
}

pub(crate) fn slice(data: &[u8], offset: u64, size: u64) -> Result<&[u8]> {
    let end = offset
        .checked_add(size)
        .filter(|&end| end <= data.len() as u64)
        .ok_or(LayoutError::OutOfBounds {
            offset,
            size,
            len: data.len(),
        })?;
    Ok(&data[offset as usize..end as usize])
}

pub(crate) fn read<T: for<'b> BinRead<Args<'b> = ()>>(bytes: &[u8]) -> Result<T> {
    read_at(bytes, 0)
}

fn read_at<T: for<'b> BinRead<Args<'b> = ()>>(bytes: &[u8], offset: u64) -> Result<T> {
    let mut cursor = Cursor::new(bytes);
    let record = type_name::<T>();
    let value = T::read_le(&mut cursor).map_err(|source| LayoutError::Read {
        record,
        offset,
        source,
    })?;
    if cursor.position() != bytes.len() as u64 {
        return Err(LayoutError::RecordSize {
            record,
            offset,
            expected: bytes.len(),
            actual: cursor.position(),
        });
    }
    Ok(value)
}

pub(crate) fn table<T: for<'b> BinRead<Args<'b> = ()>>(
    data: &[u8],
    offset: u64,
    count: u32,
    stride: u32,
) -> Result<Vec<T>> {
    let bytes = slice(data, offset, u64::from(count) * u64::from(stride))?;
    records_at(bytes, stride as usize, offset)
}

pub(crate) fn records<T: for<'b> BinRead<Args<'b> = ()>>(
    bytes: &[u8],
    stride: usize,
) -> Result<Vec<T>> {
    records_at(bytes, stride, 0)
}

fn records_at<T: for<'b> BinRead<Args<'b> = ()>>(
    bytes: &[u8],
    stride: usize,
    offset: u64,
) -> Result<Vec<T>> {
    if stride == 0 || !bytes.len().is_multiple_of(stride) {
        return Err(LayoutError::PartialTable {
            record: type_name::<T>(),
            offset,
            len: bytes.len(),
            stride,
        });
    }
    bytes
        .chunks_exact(stride)
        .enumerate()
        .map(|(i, row)| read_at(row, offset + (i * stride) as u64))
        .collect()
}

/// Track disjoint records in offset-based formats. The complement belongs to the file too.
pub(crate) struct Layout<'a> {
    data: &'a [u8],
    ends: BTreeMap<u64, u64>,
}

impl<'a> Layout<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            ends: BTreeMap::new(),
        }
    }

    pub fn take(&mut self, offset: u64, size: u64) -> Result<&'a [u8]> {
        let bytes = slice(self.data, offset, size)?;
        if size != 0 {
            let end = offset + size;
            if let Some((&start, &previous_end)) = self.ends.range(..end).next_back()
                && previous_end > offset
            {
                return Err(LayoutError::Overlap {
                    offset,
                    end,
                    start,
                    previous_end,
                });
            }
            self.ends.insert(offset, end);
        }
        Ok(bytes)
    }

    pub fn one<T: for<'b> BinRead<Args<'b> = ()>>(&mut self, offset: u64, size: u64) -> Result<T> {
        read_at(self.take(offset, size)?, offset)
    }

    pub fn table<T: for<'b> BinRead<Args<'b> = ()>>(
        &mut self,
        offset: u64,
        count: u64,
        stride: u64,
    ) -> Result<Vec<T>> {
        let len = count
            .checked_mul(stride)
            .filter(|_| stride > 0 && stride <= usize::MAX as u64)
            .ok_or(LayoutError::TableSize {
                offset,
                count,
                stride,
            })?;
        records_at(self.take(offset, len)?, stride as usize, offset)
    }

    /// Keep the terminator and the original UTF-16 code units, including unpaired surrogates.
    pub fn name(&mut self, offset: u64, limit: u64) -> Result<&'a [u8]> {
        let bytes = slice(
            self.data,
            offset,
            limit
                .checked_sub(offset)
                .ok_or(LayoutError::NameOffset { offset, limit })?,
        )?;
        let n = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .position(|w| w == &[0, 0])
            .ok_or(LayoutError::UnterminatedName { offset })?;
        self.take(offset, (n as u64 + 1) * 2)
    }

    pub fn gaps(self) -> Vec<Raw<'a>> {
        let mut offset = 0;
        let mut gaps = Vec::new();
        let end = self.data.len() as u64;
        for (next, after) in self.ends.into_iter().chain([(end, end)]) {
            if offset < next {
                gaps.push(Raw {
                    offset,
                    bytes: &self.data[offset as usize..next as usize],
                });
            }
            offset = after;
        }
        gaps
    }
}

/// Referenced names may share offsets. Keep the original UTF-16 data in the source view.
pub(crate) fn wide(data: &[u8], offset: u64) -> Result<String> {
    let rest = data.get(offset as usize..).ok_or(LayoutError::NameOffset {
        offset,
        limit: data.len() as u64,
    })?;
    let n = rest
        .as_chunks::<2>()
        .0
        .iter()
        .position(|w| *w == [0; 2])
        .ok_or(LayoutError::UnterminatedName { offset })?;
    Ok(utf16(&rest[..(n + 1) * 2]))
}

pub(crate) fn utf16(name: &[u8]) -> String {
    char::decode_utf16(
        name.as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .take_while(|&c| c != 0),
    )
    .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
    .collect()
}

/// Fixed-layout reconstruction. Never allocate from a file-supplied offset.
pub(crate) struct Image(Vec<u8>);

impl Image {
    pub fn new(size: usize, gaps: &[Raw<'_>]) -> Result<Self> {
        let mut out = Self(vec![0; size]);
        for gap in gaps {
            out.put(gap.offset, gap.bytes)?;
        }
        Ok(out)
    }

    pub fn put<T: ?Sized + for<'b> BinWrite<Args<'b> = ()>>(
        &mut self,
        offset: u64,
        value: &T,
    ) -> Result<()> {
        let mut cursor = Cursor::new(self.0.as_mut_slice());
        cursor.set_position(offset);
        value
            .write_le(&mut cursor)
            .map_err(|source| LayoutError::Write {
                record: type_name::<T>(),
                offset,
                source,
            })?;
        Ok(())
    }

    pub fn finish(self) -> Vec<u8> {
        self.0
    }
}
