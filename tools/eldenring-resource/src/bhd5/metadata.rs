use super::{Bhd5Error, FileRecord, Index, Result};
use binrw::BinRead;
use openssl::symm::{Cipher, Crypter, Mode};
use std::{fmt, ops::Range};

const AES_BLOCK: usize = 16;
const DECRYPT_CHUNK: usize = 4096;

/// Half-open, member-relative bytes. Disabled slots retain both -1 values.
#[derive(Clone, Copy, Debug, PartialEq, Eq, BinRead)]
#[br(little)]
pub struct FileRange {
    pub start: i64,
    pub end: i64,
}

impl FileRange {
    pub fn disabled(self) -> bool {
        (self.start, self.end) == (-1, -1)
    }
}

/// AES-128-ECB key and validated, non-empty, 16-byte-aligned member-relative
/// encrypted ranges. Never includes raw key bytes in diagnostics.
#[derive(Clone)]
pub struct AesKey {
    key: [u8; 16],
    ranges: Vec<Range<u64>>,
}

impl fmt::Debug for AesKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AesKey")
            .field("ranges", &self.ranges)
            .finish_non_exhaustive()
    }
}

impl AesKey {
    fn from_raw(key: [u8; 16], raw: &[FileRange]) -> Self {
        let ranges = raw
            .iter()
            .filter(|r| !r.disabled() && r.start < r.end)
            .map(|r| r.start as u64..r.end as u64)
            .collect();
        Self { key, ranges }
    }

    pub fn ranges(&self) -> &[Range<u64>] {
        &self.ranges
    }

    /// Decrypt every active AES-128-ECB range in place, leaving unencrypted
    /// bytes and any trailing archive padding untouched.
    pub fn decrypt(&self, data: &mut [u8]) -> Result<()> {
        for range in &self.ranges {
            let end = usize::try_from(range.end).unwrap_or(usize::MAX);
            if end > data.len() {
                return Err(Bhd5Error::DecryptRange {
                    start: range.start,
                    end: range.end,
                    len: data.len(),
                });
            }
        }
        let mut out = [0u8; DECRYPT_CHUNK + AES_BLOCK];
        for range in &self.ranges {
            let start = range.start as usize;
            let end = range.end as usize;
            for chunk in data[start..end].chunks_mut(DECRYPT_CHUNK) {
                self.decrypt_blocks(chunk, &mut out[..chunk.len() + AES_BLOCK])?;
                chunk.copy_from_slice(&out[..chunk.len()]);
            }
        }
        Ok(())
    }

    /// Decrypt 16-byte-aligned ciphertext blocks into `out` (whose length must
    /// be at least `input.len() + 16`).
    pub(crate) fn decrypt_blocks(&self, input: &[u8], out: &mut [u8]) -> Result<()> {
        debug_assert!(input.len().is_multiple_of(AES_BLOCK));
        debug_assert!(out.len() >= input.len() + AES_BLOCK);
        if input.is_empty() {
            return Ok(());
        }
        let mut crypter =
            Crypter::new(Cipher::aes_128_ecb(), Mode::Decrypt, &self.key, None)
                .map_err(Bhd5Error::Decrypt)?;
        crypter.pad(false);
        let n = crypter
            .update(input, out)
            .map_err(Bhd5Error::Decrypt)?;
        let tail = crypter
            .finalize(&mut out[n..])
            .map_err(Bhd5Error::Decrypt)?;
        debug_assert_eq!(n + tail, input.len());
        Ok(())
    }
}

/// The digest is recorded, not verified. Protection metadata describes
/// coverage and carries the AES key without exposing it in diagnostics.
#[derive(Debug, Default)]
pub struct FileMetadata {
    pub digest: Option<[u8; 32]>,
    pub hash_ranges: Vec<FileRange>,
    pub protected_ranges: Vec<FileRange>,
    pub aes: Option<AesKey>,
}

impl Index<'_> {
    /// Read optional tables on demand. Corrupt metadata for one file should
    /// not prevent a caller from listing the directory or opening a sibling.
    pub fn metadata(&self, file: &FileRecord) -> Result<FileMetadata> {
        let mut info = FileMetadata::default();
        if file.metadata_offset != 0 {
            let (digest, ranges) = self.table::<32>(file, file.metadata_offset)?;
            info.digest = Some(*digest);
            info.hash_ranges = ranges;
        }
        if file.is_protected() {
            let (key, ranges) = self.table::<16>(file, file.protected_data_offset)?;
            info.aes = Some(AesKey::from_raw(*key, &ranges));
            info.protected_ranges = ranges;
        }
        Ok(info)
    }

    /// Read only the AES-128-ECB encryption table for a protected entry.
    pub fn aes(&self, file: &FileRecord) -> Result<Option<AesKey>> {
        if !file.is_protected() {
            return Ok(None);
        }
        let (key, ranges) = self.table::<16>(file, file.protected_data_offset)?;
        Ok(Some(AesKey::from_raw(*key, &ranges)))
    }

    fn table<const PREFIX: usize>(
        &self,
        file: &FileRecord,
        offset: u64,
    ) -> Result<(&[u8; PREFIX], Vec<FileRange>)> {
        let invalid = || Bhd5Error::Metadata {
            hash: file.path_hash,
            offset,
        };
        // A table must lie in a gap between directory records, and finish
        // before the next referenced table. Check this before allocating.
        let i = self.gaps.partition_point(|gap| gap.offset <= offset);
        let gap = self.gaps[..i].last().ok_or_else(invalid)?;
        let i = self.auxiliary_offsets.partition_point(|&at| at < offset);
        let offsets = &self.auxiliary_offsets[i..];
        if offsets.first() != Some(&offset) || offsets.get(1) == Some(&offset) {
            return Err(invalid());
        }
        let limit = offsets
            .get(1)
            .copied()
            .unwrap_or(u64::MAX)
            .min(u64::from(self.header.file_size))
            .min(gap.offset + gap.bytes.len() as u64);
        if offset >= limit {
            return Err(invalid());
        }
        let bytes = &gap.bytes[(offset - gap.offset) as usize..(limit - gap.offset) as usize];
        let (prefix, tail) = bytes.split_first_chunk::<PREFIX>().ok_or_else(invalid)?;
        let (count, data) = tail.split_first_chunk::<4>().ok_or_else(invalid)?;
        let count = u32::from_le_bytes(*count) as usize;
        if count > data.len() / 16 {
            return Err(invalid());
        }
        let ranges: Vec<FileRange> = crate::layout::records(&data[..count * 16], 16)?;
        let mut previous = 0;
        for (i, &range) in ranges.iter().enumerate() {
            if range.disabled() {
                continue;
            }
            let FileRange { start, end } = range;
            if start < previous
                || end < start
                || end > i64::from(file.padded_size)
                || (PREFIX == 16 && (start % 16 != 0 || end % 16 != 0))
            {
                return Err(Bhd5Error::MetadataRange {
                    hash: file.path_hash,
                    offset: offset + (PREFIX + 4 + i * 16) as u64,
                    start,
                    end,
                });
            }
            previous = end;
        }
        Ok((prefix, ranges))
    }
}
