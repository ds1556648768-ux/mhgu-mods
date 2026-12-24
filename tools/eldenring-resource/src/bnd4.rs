//! PC BND4 with UTF-16 names, 32-bit file offsets and the extended path hash table.
use crate::{
    Raw, dcx,
    layout::{Image, Layout, utf16},
};
use binrw::{BinRead, BinWrite};
use std::borrow::Cow;
use thiserror::Error;

type Result<T> = std::result::Result<T, Bnd4Error>;

#[derive(Debug, Error)]
pub enum Bnd4Error {
    #[error(transparent)]
    Layout(#[from] crate::LayoutError),
    #[error("unsupported BND4 layout (format {format:#x}, record size {record_size:#x})")]
    UnsupportedLayout { format: u8, record_size: u64 },
    #[error("unsupported BND4 extended mode {0}")]
    UnsupportedMode(u8),
    #[error("invalid BND4 directory end {end:#x} for {count} records")]
    Directory { end: u64, count: u32 },
    #[error("BND4 member {id} at {offset:#x} points into the directory")]
    MemberOffset { id: i32, offset: u32 },
    #[error("BND4 member {id} expands to {size} bytes, limit {limit}")]
    SizeLimit { id: i32, size: u64, limit: usize },
    #[error("BND4 member {id} has length {actual}, expected {expected}")]
    MemberSize {
        id: i32,
        expected: usize,
        actual: usize,
    },
    #[error("cannot decompress BND4 member {id}")]
    Compression {
        id: i32,
        #[source]
        source: dcx::DcxError,
    },
    #[error("hash table outside BND4 directory")]
    HashTable,
    #[error("invalid BND4 hash bucket {index}")]
    HashBucket { index: usize },
    #[error("invalid BND4 hash file index {0}")]
    HashIndex(u32),
}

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
        self.record.unpack(self.stored, max_size)
    }
}

impl FileRecord {
    pub(crate) fn unpack<'a>(&self, stored: &'a [u8], max_size: usize) -> Result<Cow<'a, [u8]>> {
        let id = self.id;
        let size = self.unpacked_size;
        if size > max_size as u64 {
            return Err(Bnd4Error::SizeLimit {
                id,
                size,
                limit: max_size,
            });
        }
        let size = size as usize;
        // 0x74 uses reversed bit order on disk.
        let data = if self.flags & 0x80 == 0 {
            Cow::Borrowed(stored)
        } else {
            let decoded = if stored.starts_with(b"DCX\0") {
                dcx::Dcx::parse(stored).and_then(|file| file.unpack(size))
            } else {
                dcx::inflate(stored, size)
            };
            Cow::Owned(decoded.map_err(|source| Bnd4Error::Compression { id, source })?)
        };
        if data.len() != size {
            return Err(Bnd4Error::MemberSize {
                id,
                expected: size,
                actual: data.len(),
            });
        }
        Ok(data)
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
        if (
            h.big_endian,
            h.reverse_bits,
            h.unicode,
            h.format,
            h.header_size,
            h.record_size,
        ) != (0, 1, 1, 0x74, 0x40, 0x24)
        {
            return Err(Bnd4Error::UnsupportedLayout {
                format: h.format,
                record_size: h.record_size,
            });
        }
        if h.directory_end > bytes.len() as u64
            || h.header_size + h.record_size * u64::from(h.file_count) > h.directory_end
        {
            return Err(Bnd4Error::Directory {
                end: h.directory_end,
                count: h.file_count,
            });
        }
        let records: Vec<FileRecord> =
            layout.table(h.header_size, h.file_count.into(), h.record_size)?;
        let mut members = Vec::new();
        for record in records {
            if record.stored_size != 0 && u64::from(record.data_offset) < h.directory_end {
                return Err(Bnd4Error::MemberOffset {
                    id: record.id,
                    offset: record.data_offset,
                });
            }
            let name_utf16le = layout.name(record.name_offset.into(), h.directory_end)?;
            let stored = layout.take(record.data_offset.into(), record.stored_size)?;
            members.push(Member {
                record,
                name_utf16le,
                stored,
            });
        }
        if !matches!(h.extended, 0 | 4) {
            return Err(Bnd4Error::UnsupportedMode(h.extended));
        }
        let hashes = if h.extended == 4 {
            let header: HashHeader = layout.one(h.hash_offset, 16)?;
            let buckets: Vec<Bucket> =
                layout.table(h.hash_offset + 16, header.bucket_count.into(), 8)?;
            let entries: Vec<PathHash> =
                layout.table(header.entries_offset, h.file_count.into(), 8)?;
            if header.entries_offset + 8 * u64::from(h.file_count) > h.directory_end
                || h.hash_offset + 16 + 8 * u64::from(header.bucket_count) > h.directory_end
            {
                return Err(Bnd4Error::HashTable);
            }
            for (index, b) in buckets.iter().enumerate() {
                if b.first > h.file_count || b.count > h.file_count - b.first {
                    return Err(Bnd4Error::HashBucket { index });
                }
            }
            if let Some(e) = entries.iter().find(|e| e.file_index >= h.file_count) {
                return Err(Bnd4Error::HashIndex(e.file_index));
            }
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
