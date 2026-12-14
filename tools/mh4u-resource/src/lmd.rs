//! MH4U `lmd\0` UTF-16LE localized string table parser.
use crate::u32_le;
use anyhow::{Result, ensure};

pub fn parse(data: &[u8]) -> Result<Vec<String>> {
    ensure!(
        data.len() >= 36 && &data[..4] == b"lmd\0",
        "expected MH4U lmd\\0 header"
    );
    let str_count = u32_le(data, 16)? as usize;
    let off3 = u32_le(data, 28)? as usize;
    ensure!(
        off3 + str_count * 12 <= data.len(),
        "truncated LMD string descriptor table"
    );
    let mut out = Vec::with_capacity(str_count);
    for i in 0..str_count {
        let row = off3 + i * 12;
        let soff = u32_le(data, row)? as usize;
        let char_len = u32_le(data, row + 4)? as usize;
        let byte_end = soff + char_len * 2;
        ensure!(byte_end <= data.len(), "truncated LMD UTF-16 string {i}");
        let units: Vec<u16> = data[soff..byte_end]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let s = String::from_utf16_lossy(&units);
        out.push(s.trim_end_matches('\0').to_owned());
    }
    Ok(out)
}
