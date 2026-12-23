//! PC BND4 with UTF-16 names, 32-bit file offsets and the extended path hash table.
use crate::{
    Raw, dcx,
    layout::{Image, Layout, utf16},
};
use anyhow::{Result, ensure};
use binrw::{BinRead, BinWrite};
use std::borrow::Cow;

#[derive(Clone, Debug, BinRead, BinWrite)]
#[brw(little, magic = b"BND4")]
pub struct Header {
    pub unknown_04: u8,
    pub unknown_05: u8,
    pub unknown_06: [u8; 3],
    pub big_endian: u8,
    pub reverse_bits: u8,
    pub unknown_0b: u8,
    pub file_count: u32,
    pub header_size: u64,
    pub version: [u8; 8],
    pub record_size: u64,
    pub directory_end: u64,
    pub unicode: u8,
    pub format: u8,
    pub extended: u8,
    pub unknown_33: u8,
    pub unknown_34: u32,
    pub hash_offset: u64,
}

#[derive(Clone, Debug, BinRead, BinWrite)]
#[brw(little)]
pub struct FileRecord {
    pub flags: u8,
    pub unknown_01: [u8; 3],
    pub unknown_04: i32,
    pub stored_size: u64,
    pub unpacked_size: u64,
    pub data_offset: u32,
    pub id: i32,
    pub name_offset: u32,
}

#[derive(Clone, Debug, BinRead, BinWrite)]
#[brw(little)]
pub struct HashHeader {
    pub entries_offset: u64,
    pub bucket_count: u32,
    pub unknown_0c: [u8; 4],
}

#[derive(Clone, Debug, BinRead, BinWrite)]
#[brw(little)]
pub struct Bucket {
    pub count: u32,
    pub first: u32,
}

#[derive(Clone, Debug, BinRead, BinWrite)]
#[brw(little)]
pub struct PathHash {
    pub hash: u32,
    pub file_index: u32,
}

#[derive(Debug)]
pub struct HashTable {
    pub header: HashHeader,
    pub buckets: Vec<Bucket>,
    pub entries: Vec<PathHash>,
}

#[derive(Debug)]
pub struct Member<'a> {
    pub record: FileRecord,
    pub name_utf16le: &'a [u8],
    pub stored: &'a [u8],
}

impl<'a> Member<'a> {
    pub fn path(&self) -> String {
        utf16(self.name_utf16le)
    }

    pub fn unpack(&self, max_size: usize) -> Result<Cow<'a, [u8]>> {
        let size = usize::try_from(self.record.unpacked_size)?;
        ensure!(
            size <= max_size,
            "BND4 member {} exceeds limit",
            self.record.id
        );
        // 0x74 uses reversed bit order on disk.
        if self.record.flags & 0x80 == 0 {
            ensure!(size == self.stored.len(), "BND4 stored length mismatch");
            return Ok(Cow::Borrowed(self.stored));
        }
        let data = if self.stored.starts_with(b"DCX\0") {
            dcx::Dcx::parse(self.stored)?.unpack(size)?
        } else {
            dcx::inflate(self.stored, size)?
        };
        ensure!(data.len() == size, "BND4 unpacked length mismatch");
        Ok(Cow::Owned(data))
    }
}

#[derive(Debug)]
pub struct Binder<'a> {
    pub header: Header,
    pub members: Vec<Member<'a>>,
    pub hashes: Option<HashTable>,
    pub gaps: Vec<Raw<'a>>,
    size: usize,
}

impl<'a> Binder<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self> {
        let mut layout = Layout::new(bytes);
        let h: Header = layout.one(0, 0x40)?;
        ensure!(
            (
                h.big_endian,
                h.reverse_bits,
                h.unicode,
                h.format,
                h.header_size,
                h.record_size
            ) == (0, 1, 1, 0x74, 0x40, 0x24),
            "unsupported BND4 layout"
        );
        ensure!(
            h.directory_end <= bytes.len() as u64
                && h.header_size + h.record_size * u64::from(h.file_count) <= h.directory_end,
            "bad BND4 directory"
        );
        let records: Vec<FileRecord> =
            layout.table(h.header_size, h.file_count.into(), h.record_size)?;
        let mut members = Vec::new();
        for record in records {
            ensure!(
                record.stored_size == 0 || u64::from(record.data_offset) >= h.directory_end,
                "BND4 member {} points into directory",
                record.id
            );
            let name_utf16le = layout.name(record.name_offset.into(), h.directory_end)?;
            let stored = layout.take(record.data_offset.into(), record.stored_size)?;
            members.push(Member {
                record,
                name_utf16le,
                stored,
            });
        }
        ensure!(
            matches!(h.extended, 0 | 4),
            "unsupported BND4 extended mode {}",
            h.extended
        );
        let hashes = if h.extended == 4 {
            let header: HashHeader = layout.one(h.hash_offset, 16)?;
            let buckets: Vec<Bucket> =
                layout.table(h.hash_offset + 16, header.bucket_count.into(), 8)?;
            let entries: Vec<PathHash> =
                layout.table(header.entries_offset, h.file_count.into(), 8)?;
            ensure!(
                header.entries_offset + 8 * u64::from(h.file_count) <= h.directory_end
                    && h.hash_offset + 16 + 8 * u64::from(header.bucket_count) <= h.directory_end,
                "hash table outside BND4 directory"
            );
            for b in &buckets {
                ensure!(
                    b.first <= h.file_count && b.count <= h.file_count - b.first,
                    "invalid BND4 hash bucket"
                );
            }
            ensure!(
                entries.iter().all(|e| e.file_index < h.file_count),
                "invalid BND4 hash file index"
            );
            Some(HashTable {
                header,
                buckets,
                entries,
            })
        } else {
            None
        };
        Ok(Self {
            header: h,
            members,
            hashes,
            gaps: layout.gaps(),
            size: bytes.len(),
        })
    }

    /// Rebuild at the original offsets. This does not relocate entries or regenerate hashes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut out = Image::new(self.size, &self.gaps)?;
        out.put(0, &self.header)?;
        for (i, member) in self.members.iter().enumerate() {
            let r = &member.record;
            out.put(0x40 + i as u64 * 0x24, r)?;
            out.put(r.name_offset.into(), member.name_utf16le)?;
            out.put(r.data_offset.into(), member.stored)?;
        }
        if let Some(table) = &self.hashes {
            let offset = self.header.hash_offset;
            out.put(offset, &table.header)?;
            out.put(offset + 16, &table.buckets)?;
            out.put(table.header.entries_offset, &table.entries)?;
        }
        Ok(out.finish())
    }
}
