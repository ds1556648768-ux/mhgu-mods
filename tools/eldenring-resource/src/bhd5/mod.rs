//! PC BHD5 directory. File offsets address the companion BDT.
mod envelope;
mod metadata;
pub use envelope::index_bytes;
pub use metadata::{AesKey, FileMetadata, FileRange};

use crate::{
    Raw,
    layout::{Image, Layout},
};
use binrw::{BinRead, BinWrite};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    ops::Range,
};
use thiserror::Error;

type Result<T> = std::result::Result<T, Bhd5Error>;

#[derive(Debug, Error)]
pub enum Bhd5Error {
    #[error("expected a plain BHD5 index")]
    NotPlain,
    #[error("signed BHD5 length {0} is not a whole number of 256-byte blocks")]
    BlockLength(usize),
    #[error("cannot initialize BHD5 public key reader")]
    PublicKey(#[from] openssl::error::ErrorStack),
    #[error("invalid BHD5 signature block {0}")]
    InvalidBlock(usize),
    #[error("invalid signed BHD5 padding (declared size {size}, recovered {len})")]
    Padding { size: usize, len: usize },
    #[error("unsupported BHD5 byte order {0:#x}")]
    ByteOrder(u8),
    #[error("invalid BHD5 directory size {size} in {len} bytes")]
    DirectorySize { size: u32, len: usize },
    #[error("BHD5 path {hash:#018x} belongs to bucket {expected}, found in {actual}")]
    Bucket {
        hash: u64,
        expected: usize,
        actual: usize,
    },
    #[error("duplicate BHD5 path hash {0:#018x}")]
    Duplicate(u64),
    #[error("invalid BHD5 metadata at {offset:#x} for path {hash:#018x}")]
    Metadata { hash: u64, offset: u64 },
    #[error("invalid BHD5 range {start}..{end} at {offset:#x} for path {hash:#018x}")]
    MetadataRange {
        hash: u64,
        offset: u64,
        start: i64,
        end: i64,
    },
    #[error("protected BDT entry {0:#x} is unsupported")]
    Protected(u64),
    #[error("AES decryption failed")]
    Decrypt(#[source] openssl::error::ErrorStack),
    #[error("encrypted range {start}..{end} exceeds {len} bytes")]
    DecryptRange { start: u64, end: u64, len: usize },
    #[error(
        "invalid BDT entry at {offset:#x} ({size} bytes, padded to {padded_size}, BDT length {len})"
    )]
    Range {
        offset: u64,
        size: u32,
        padded_size: u32,
        len: u64,
    },
    #[error(transparent)]
    Layout(#[from] crate::LayoutError),
}

#[derive(Debug, BinRead, BinWrite)]
#[brw(little, magic = b"BHD5")]
pub struct Header {
    pub byte_order: u8,
    pub unknown_05: u8,
    pub unknown_06: [u8; 2],
    pub unknown_08: u32,
    pub file_size: u32,
    pub bucket_count: u32,
    pub buckets_offset: u32,
    pub salt_length: u32,
}

#[derive(Debug, BinRead, BinWrite)]
#[brw(little)]
pub struct BucketRecord {
    pub file_count: u32,
    pub files_offset: u32,
}

#[derive(Debug, Copy, Clone, BinRead, BinWrite)]
#[brw(little)]
pub struct FileRecord {
    pub path_hash: u64,
    pub padded_size: u32,
    /// The unpadded length field. Zero means no separate length was supplied.
    pub size: u32,
    pub offset: u64,
    pub metadata_offset: u64,
    pub protected_data_offset: u64,
}

impl FileRecord {
    pub fn is_protected(&self) -> bool {
        self.protected_data_offset != 0
    }

    /// Data3 commonly only supplies a padded size. Keep the raw zero in `size`.
    pub fn read_size(&self) -> u32 {
        if self.size == 0 {
            self.padded_size
        } else {
            self.size
        }
    }

    /// Audit the entire stored extent, including any padding, without opening the entry.
    pub fn stored_range(&self, len: u64) -> Result<Range<u64>> {
        self.checked_range(len, self.padded_size)
    }

    /// A plaintext reader can omit padding when the directory supplies a length.
    pub fn plain_range(&self, len: u64) -> Result<Range<u64>> {
        if self.is_protected() {
            return Err(Bhd5Error::Protected(self.path_hash));
        }
        self.checked_range(len, self.read_size())
    }

    fn checked_range(&self, len: u64, length: u32) -> Result<Range<u64>> {
        let Self {
            offset,
            size,
            padded_size,
            ..
        } = *self;
        if size > padded_size || offset > len || u64::from(length) > len - offset {
            return Err(Bhd5Error::Range {
                offset,
                size,
                padded_size,
                len,
            });
        }
        Ok(offset..offset + u64::from(length))
    }
}

#[derive(Debug)]
pub struct Bucket {
    pub record: BucketRecord,
    pub files: Vec<FileRecord>,
}

#[derive(Debug)]
pub struct Index<'a> {
    pub header: Header,
    pub salt: &'a [u8],
    pub buckets: Vec<Bucket>,
    /// Includes auxiliary record data, alignment and trailing bytes.
    pub gaps: Vec<Raw<'a>>,
    auxiliary_offsets: Vec<u64>,
    size: usize,
}

impl<'a> Index<'a> {
    /// Parse the directory returned by [index_bytes]. The declared end, not
    /// any trailing data, bounds every offset in the index.
    pub fn parse(bytes: &'a [u8]) -> Result<Self> {
        if !bytes.starts_with(b"BHD5") {
            return Err(Bhd5Error::NotPlain);
        }
        let mut layout = Layout::new(bytes);
        let header: Header = layout.one(0, 0x1c)?;
        if header.byte_order != 0xff {
            return Err(Bhd5Error::ByteOrder(header.byte_order));
        }
        let end = u64::from(header.file_size);
        if !(0x1c..=bytes.len() as u64).contains(&end) {
            return Err(Bhd5Error::DirectorySize {
                size: header.file_size,
                len: bytes.len(),
            });
        }
        let trailing = layout.take(end, bytes.len() as u64 - end)?;
        let salt = layout.take(0x1c, header.salt_length.into())?;
        let records: Vec<BucketRecord> =
            layout.table(header.buckets_offset.into(), header.bucket_count.into(), 8)?;
        let mut buckets = Vec::with_capacity(records.len());
        let mut auxiliary_offsets = Vec::new();
        let mut seen = HashSet::new();
        for (actual, record) in records.into_iter().enumerate() {
            let files: Vec<FileRecord> =
                layout.table(record.files_offset.into(), record.file_count.into(), 0x28)?;
            seen.clear();
            for file in &files {
                let hash = file.path_hash;
                let expected = (hash % u64::from(header.bucket_count)) as usize;
                if actual != expected {
                    return Err(Bhd5Error::Bucket {
                        hash,
                        expected,
                        actual,
                    });
                }
                if !seen.insert(hash) {
                    return Err(Bhd5Error::Duplicate(hash));
                }
                for offset in [file.metadata_offset, file.protected_data_offset] {
                    if offset != 0 {
                        auxiliary_offsets.push(offset);
                    }
                }
            }
            buckets.push(Bucket { record, files });
        }
        auxiliary_offsets.sort_unstable();
        let mut gaps = layout.gaps();
        if !trailing.is_empty() {
            gaps.push(Raw {
                offset: end,
                bytes: trailing,
            });
        }
        Ok(Self {
            header,
            salt,
            buckets,
            gaps,
            auxiliary_offsets,
            size: bytes.len(),
        })
    }

    pub fn files(&self) -> impl Iterator<Item = &FileRecord> {
        self.buckets.iter().flat_map(|b| &b.files)
    }

    pub fn lookup(&self, path: &str) -> Option<&FileRecord> {
        self.lookup_hash(path_hash(path))
    }

    pub fn lookup_hash(&self, hash: u64) -> Option<&FileRecord> {
        let bucket = hash.checked_rem(self.buckets.len() as u64)? as usize;
        self.buckets[bucket]
            .files
            .iter()
            .find(|file| file.path_hash == hash)
    }

    /// Match a UTF-8 path list, including UXM's #archive section headings.
    /// Keep only hits, and retain all candidates if names share a hash.
    pub fn resolve_names<'n>(&self, dictionary: &'n str) -> HashMap<u64, BTreeSet<&'n str>> {
        let mut names = HashMap::new();
        for path in dictionary
            .trim_start_matches('\u{feff}')
            .lines()
            .map(str::trim)
        {
            if path.is_empty() || path.starts_with('#') {
                continue;
            }
            let hash = path_hash(path);
            if self.lookup_hash(hash).is_some() {
                names.entry(hash).or_insert_with(BTreeSet::new).insert(path);
            }
        }
        names
    }

    /// Reconstruct the index at the original offsets. BDT data is untouched.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut out = Image::new(self.size, &self.gaps)?;
        out.put(0, &self.header)?;
        out.put(0x1c, self.salt)?;
        for (i, bucket) in self.buckets.iter().enumerate() {
            out.put(
                u64::from(self.header.buckets_offset) + 8 * i as u64,
                &bucket.record,
            )?;
            out.put(bucket.record.files_offset.into(), &bucket.files)?;
        }
        Ok(out.finish())
    }
}

/// BHD5 stores a numeric resource identifier instead of a file name.
pub fn path_hash(path: &str) -> u64 {
    path.replace('\\', "/")
        .trim_start_matches('/')
        .to_lowercase()
        .encode_utf16()
        .fold(u64::from(b'/'), |hash, c| {
            hash.wrapping_mul(0x85).wrapping_add(u64::from(c))
        })
}
