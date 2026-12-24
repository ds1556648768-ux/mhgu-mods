use crate::bhd5::AesKey;
use std::{
    io::{self, Read, Seek, SeekFrom},
    ops::Range,
};

const CHUNK: usize = 4096;

/// Each handle has its own cursor. All visible offsets are member-relative.
/// Protected BDT members decrypt only their active 16-byte AES-128-ECB ranges.
pub(super) struct Region<R> {
    reader: R,
    start: u64,
    len: u64,
    pos: u64,
    reader_pos: u64,
    aes: Option<AesKey>,
}

impl<R: Seek> Region<R> {
    pub fn new(mut reader: R, range: Range<u64>, aes: Option<AesKey>) -> io::Result<Self> {
        reader.seek(SeekFrom::Start(range.start))?;
        Ok(Self {
            reader,
            start: range.start,
            len: range.end - range.start,
            pos: 0,
            reader_pos: 0,
            aes,
        })
    }
}

impl<R: Read + Seek> Read for Region<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() || self.pos >= self.len {
            return Ok(0);
        }
        let next_enc = self.aes.as_ref().and_then(|aes| {
            let i = aes.ranges().partition_point(|r| r.end <= self.pos);
            aes.ranges().get(i).cloned()
        });
        let Some(range) = next_enc.as_ref().filter(|r| self.pos >= r.start) else {
            let limit = next_enc.map_or(self.len, |r| r.start.min(self.len));
            let want = (limit - self.pos).min(buf.len() as u64) as usize;
            if self.reader_pos != self.pos {
                self.reader.seek(SeekFrom::Start(self.start + self.pos))?;
                self.reader_pos = self.pos;
            }
            let n = self.reader.read(&mut buf[..want])?;
            self.pos += n as u64;
            self.reader_pos += n as u64;
            return Ok(n);
        };
        let aes = self.aes.as_ref().unwrap();
        let aligned_start = self.pos & !15;
        let in_block = (self.pos - aligned_start) as usize;
        let max_end = range.end.min(self.len);
        let want_end = (self.pos + buf.len() as u64).min(max_end);
        let aligned_end = want_end
            .next_multiple_of(16)
            .min(range.end)
            .min(aligned_start + CHUNK as u64);
        let cipher_len = (aligned_end - aligned_start) as usize;
        let copy_len = (want_end.min(aligned_end) - self.pos) as usize;
        if self.reader_pos != aligned_start {
            self.reader
                .seek(SeekFrom::Start(self.start + aligned_start))?;
            self.reader_pos = aligned_start;
        }
        let mut raw = [0u8; CHUNK];
        let mut plain = [0u8; CHUNK + 16];
        self.reader.read_exact(&mut raw[..cipher_len])?;
        self.reader_pos = aligned_end;
        aes.decrypt_blocks(&raw[..cipher_len], &mut plain[..cipher_len + 16])
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        buf[..copy_len].copy_from_slice(&plain[in_block..in_block + copy_len]);
        self.pos += copy_len as u64;
        Ok(copy_len)
    }
}

impl<R: Seek> Seek for Region<R> {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        let pos = match from {
            SeekFrom::Start(pos) => Some(pos),
            SeekFrom::Current(delta) => self.pos.checked_add_signed(delta),
            SeekFrom::End(delta) => self.len.checked_add_signed(delta),
        }
        .ok_or(io::ErrorKind::InvalidInput)?;
        self.pos = pos;
        Ok(pos)
    }

    fn stream_position(&mut self) -> io::Result<u64> {
        Ok(self.pos)
    }
}
