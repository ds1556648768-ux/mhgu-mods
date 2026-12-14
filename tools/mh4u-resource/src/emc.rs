//! MH4U `EMC\0` (23-table, version `20120804`) reader and GU 21-table converter.
use crate::u32_le;
use anyhow::{Result, ensure};

pub const EMC_VERSION: u32 = 0x2012_0804;
pub const MH4U_TABLE_COUNT: usize = 23;
pub const MHGU_TABLE_COUNT: usize = 21;

#[derive(Clone, Debug)]
pub struct EmcFile {
    pub version: u32,
    pub tables: Vec<Vec<Vec<u8>>>,
}

impl EmcFile {
    pub fn parse(data: &[u8]) -> Result<Self> {
        ensure!(
            data.len() >= 16 && &data[..4] == b"EMC\0",
            "expected EMC\\0 header"
        );
        let version = u32_le(data, 4)?;
        let table_count = u32_le(data, 8)? as usize;
        ensure!(
            16 + table_count * 16 <= data.len(),
            "truncated EMC table directory"
        );
        let mut tables = Vec::with_capacity(table_count);
        for t in 0..table_count {
            let row = 16 + t * 16;
            let slot_count = u32_le(data, row)? as usize;
            let dir_off = u32_le(data, row + 4)? as usize;
            let mut slots = Vec::with_capacity(slot_count);
            if slot_count > 0 {
                ensure!(
                    dir_off + slot_count * 16 <= data.len(),
                    "truncated EMC table {t} slot directory"
                );
                for s in 0..slot_count {
                    let srow = dir_off + s * 16;
                    let len = u32_le(data, srow)? as usize;
                    let start = u32_le(data, srow + 4)? as usize;
                    if len == 0 {
                        slots.push(Vec::new());
                    } else {
                        ensure!(
                            start + len <= data.len(),
                            "truncated EMC table {t} slot {s}"
                        );
                        slots.push(data[start..start + len].to_vec());
                    }
                }
            }
            tables.push(slots);
        }
        Ok(Self { version, tables })
    }

    /// Fold MH4U opcode `0x46` (species ID branch) blocks statically for `source_species`.
    ///
    /// In MH4U (`95201C`), `0x46` compares `status+448` against each `46 01 <id>` case and
    /// falls back to `46 02` (else). MHGU `8470C` ignores `0x46` and skips past the header,
    /// so folding `0x46` blocks preserves the exact MH4U normal/subspecies control flow.
    pub fn fold_species_checks(&mut self, source_species: u8) -> Result<usize> {
        let mut folded = 0usize;
        for table in &mut self.tables {
            for slot in table {
                if slot.is_empty() {
                    continue;
                }
                let (next, count) = fold_script_species(slot, source_species)?;
                if count > 0 {
                    *slot = next;
                    folded += count;
                }
            }
        }
        Ok(folded)
    }

    /// Repack into GU's 21-table `EMC\0` binary layout, verifying tables 21.. are empty.
    pub fn encode_gu(&self) -> Result<Vec<u8>> {
        for (idx, extra) in self.tables.iter().enumerate().skip(MHGU_TABLE_COUNT) {
            ensure!(
                extra.iter().all(|s| s.is_empty()),
                "MH4U EMC table {idx} is non-empty and cannot be dropped into GU 21-table EMC"
            );
        }
        let mut out = Vec::new();
        out.extend_from_slice(b"EMC\0");
        out.extend_from_slice(&self.version.to_le_bytes());
        out.extend_from_slice(&(MHGU_TABLE_COUNT as u32).to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());

        let header_end = 16 + MHGU_TABLE_COUNT * 16;
        out.resize(header_end, 0);

        let mut slot_dirs = Vec::with_capacity(MHGU_TABLE_COUNT);
        for t in 0..MHGU_TABLE_COUNT {
            let slots = self.tables.get(t).map(Vec::as_slice).unwrap_or(&[]);
            if slots.is_empty() {
                slot_dirs.push(0usize);
                continue;
            }
            let dir_off = out.len();
            slot_dirs.push(dir_off);
            let row = 16 + t * 16;
            out[row..row + 4].copy_from_slice(&(slots.len() as u32).to_le_bytes());
            out[row + 4..row + 8].copy_from_slice(&(dir_off as u32).to_le_bytes());
            out.resize(dir_off + slots.len() * 16, 0);
        }

        for t in 0..MHGU_TABLE_COUNT {
            let slots = self.tables.get(t).map(Vec::as_slice).unwrap_or(&[]);
            if slots.is_empty() {
                continue;
            }
            let dir_off = slot_dirs[t];
            for (s, payload) in slots.iter().enumerate() {
                if payload.is_empty() {
                    continue;
                }
                let start = out.len();
                out.extend_from_slice(payload);
                while out.len() % 4 != 0 {
                    out.push(0);
                }
                let srow = dir_off + s * 16;
                out[srow..srow + 4].copy_from_slice(&(payload.len() as u32).to_le_bytes());
                out[srow + 4..srow + 8].copy_from_slice(&(start as u32).to_le_bytes());
            }
        }
        Ok(out)
    }
}

/// Opcode fixed-argument descriptors matching MH4U `0xFFE9F4` / MHGU `0x1732C8C` for all
/// conditional/simple opcodes appearing in MH4U scripts.
fn opcode_arg_len(op: u8) -> Result<Option<usize>> {
    // Returns `Some(fixed_args)` for non-block opcodes, or `None` for block opcodes (`0x80`/`0x81`).
    match op {
        0x00 => Ok(Some(2)), // action (group, slot)
        0x01 => Ok(Some(4)), // target select
        0x14 => Ok(Some(1)), // macro call (tbl1)
        0x20 => Ok(Some(1)), // state call (tbl0)
        0x02 | 0x0A | 0x1C | 0x46 | 0x6A => Ok(None), // 0x80 block (no selector byte on 00)
        0x11 | 0x6F => Ok(None), // 0x81 block (1-byte selector on 00)
        _ => anyhow::bail!("unexpected EMC opcode 0x{op:02x} during species folding"),
    }
}

fn block_has_selector(op: u8) -> bool {
    matches!(op, 0x11 | 0x6F)
}

fn fold_script_species(script: &[u8], source_species: u8) -> Result<(Vec<u8>, usize)> {
    let mut out = Vec::with_capacity(script.len());
    let mut i = 0usize;
    let mut folded = 0usize;
    let mut stack: Vec<(u8, bool)> = Vec::new(); // (block_op, is_folded_0x46)

    // For a folded `0x46` block, track whether we are currently copying the matching branch.
    let mut active_46: Option<(bool, bool)> = None; // (copying_now, matched_any_case)

    while i < script.len() {
        let op = script[i];
        if op == 0xFF {
            if active_46.is_none() {
                out.push(0xFF);
            }
            break;
        }
        if let Some(arg_len) = opcode_arg_len(op)? {
            ensure!(i + 1 + arg_len <= script.len(), "truncated EMC op 0x{op:02x}");
            let copy = active_46.map_or(true, |(copying, _)| copying);
            if copy {
                out.extend_from_slice(&script[i..i + 1 + arg_len]);
            }
            i += 1 + arg_len;
            continue;
        }
        // Block opcode (0x80 or 0x81): next byte is subcode (0x00 start, 0x01 case, 0x02 else, 0xFF end).
        ensure!(i + 1 < script.len(), "truncated EMC block op 0x{op:02x}");
        let sub = script[i + 1];
        let step = match sub {
            0x00 => {
                if block_has_selector(op) {
                    3
                } else {
                    2
                }
            }
            0x01 => 3, // op, 0x01, value/weight
            0x02 => 2, // op, 0x02 (else)
            0xFF => 2, // op, 0xFF (end)
            other => anyhow::bail!("unexpected EMC block subcode 0x{other:02x} for op 0x{op:02x}"),
        };
        ensure!(i + step <= script.len(), "truncated EMC block 0x{op:02x} sub 0x{sub:02x}");

        if op == 0x46 {
            match sub {
                0x00 => {
                    ensure!(active_46.is_none(), "nested 0x46 block not supported");
                    active_46 = Some((false, false));
                    stack.push((op, true));
                    folded += 1;
                }
                0x01 => {
                    let val = script[i + 2];
                    let (copying, matched) = active_46.as_mut().expect("0x46 case without start");
                    if !*matched && val == source_species {
                        *copying = true;
                        *matched = true;
                    } else {
                        *copying = false;
                    }
                }
                0x02 => {
                    let (copying, matched) = active_46.as_mut().expect("0x46 else without start");
                    *copying = !*matched;
                }
                0xFF => {
                    let top = stack.pop();
                    ensure!(top == Some((0x46, true)), "mismatched 0x46 end");
                    active_46 = None;
                }
                _ => unreachable!(),
            }
            i += step;
            continue;
        }

        match sub {
            0x00 => stack.push((op, false)),
            0xFF => {
                let top = stack.pop();
                ensure!(top == Some((op, false)), "mismatched EMC block end for 0x{op:02x}");
            }
            _ => {}
        }
        let copy = active_46.map_or(true, |(copying, _)| copying);
        if copy {
            out.extend_from_slice(&script[i..i + step]);
        }
        i += step;
    }
    ensure!(stack.is_empty(), "unclosed EMC block(s)");
    Ok((out, folded))
}
