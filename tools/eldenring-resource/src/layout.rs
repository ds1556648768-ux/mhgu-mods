use anyhow::{Context, Result, ensure};
use binrw::{BinRead, BinWrite};
use std::{collections::BTreeMap, io::Cursor};

/// Bytes whose meaning or internal layout has not been established, including alignment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Raw<'a> {
    pub offset: u64,
    pub bytes: &'a [u8],
}

pub(crate) fn slice(data: &[u8], offset: u64, size: u64) -> Result<&[u8]> {
    let end = offset.checked_add(size).context("offset overflow")?;
    data.get(usize::try_from(offset)?..usize::try_from(end)?)
        .with_context(|| {
            format!(
                "range {offset:#x}..{end:#x} exceeds {:#x} bytes",
                data.len()
            )
        })
}

pub(crate) fn read<T: for<'b> BinRead<Args<'b> = ()>>(bytes: &[u8]) -> Result<T> {
    let mut cursor = Cursor::new(bytes);
    let value = T::read_le(&mut cursor)?;
    ensure!(
        cursor.position() == bytes.len() as u64,
        "unexpected {} record size",
        std::any::type_name::<T>()
    );
    Ok(value)
}

pub(crate) fn records<T: for<'b> BinRead<Args<'b> = ()>>(
    bytes: &[u8],
    stride: usize,
) -> Result<Vec<T>> {
    ensure!(
        bytes.len().is_multiple_of(stride),
        "partial {} record",
        std::any::type_name::<T>()
    );
    bytes.chunks_exact(stride).map(read).collect()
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
            if let Some((&start, &prev_end)) = self.ends.range(..end).next_back() {
                ensure!(
                    prev_end <= offset,
                    "record {offset:#x}..{end:#x} overlaps {start:#x}..{prev_end:#x}"
                );
            }
            self.ends.insert(offset, end);
        }
        Ok(bytes)
    }

    pub fn one<T: for<'b> BinRead<Args<'b> = ()>>(&mut self, offset: u64, size: u64) -> Result<T> {
        read(self.take(offset, size)?).with_context(|| format!("record at {offset:#x}"))
    }

    pub fn table<T: for<'b> BinRead<Args<'b> = ()>>(
        &mut self,
        offset: u64,
        count: u64,
        stride: u64,
    ) -> Result<Vec<T>> {
        let len = count.checked_mul(stride).context("table size overflow")?;
        records(self.take(offset, len)?, stride as usize)
            .with_context(|| format!("table at {offset:#x}"))
    }

    /// Keep the terminator and the original UTF-16 code units, including unpaired surrogates.
    pub fn name(&mut self, offset: u64, limit: u64) -> Result<&'a [u8]> {
        let bytes = slice(
            self.data,
            offset,
            limit
                .checked_sub(offset)
                .context("name outside string area")?,
        )?;
        let n = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .position(|w| w == &[0, 0])
            .with_context(|| format!("unterminated UTF-16 at {offset:#x}"))?;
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
        value.write_le(&mut cursor)?;
        Ok(())
    }

    pub fn finish(self) -> Vec<u8> {
        self.0
    }
}
