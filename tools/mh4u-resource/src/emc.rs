//! MH4U `EMC\0` (23-table, version `20120804`) reader and GU 21-table converter.
use crate::u32_le;
use anyhow::{Context, Result, ensure};
use mhgu_sdk::monster::emc::{insn_len, is_block_op};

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
            version == EMC_VERSION
                && table_count == MH4U_TABLE_COUNT
                && 16 + table_count * 16 <= data.len(),
            "invalid MH4U EMC version or table directory"
        );
        let mut tables = Vec::with_capacity(table_count);
        for t in 0..table_count {
            let row = 16 + t * 16;
            let slot_count = u32_le(data, row)? as usize;
            let dir_off = u32_le(data, row + 4)? as usize;
            ensure!(slot_count <= 256, "oversized EMC table {t}");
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
        for (t, table) in self.tables.iter_mut().enumerate() {
            for (i, slot) in table.iter_mut().enumerate() {
                if slot.is_empty() {
                    continue;
                }
                let (next, count) = fold_script_species(slot, source_species)
                    .with_context(|| format!("EMC slot {t}:{i}"))?;
                if count > 0 {
                    *slot = next;
                    folded += count;
                }
            }
        }
        Ok(folded)
    }

    /// Keep 4U-only event scripts addressable by content code without
    /// renumbering native states or claiming a GU dispatcher for the event.
    pub fn relocate_extra_events(&mut self) -> Result<Vec<(usize, usize, u8)>> {
        ensure!(self.tables.len() == MH4U_TABLE_COUNT, "missing EMC tables");
        let mut bindings = Vec::new();
        let (native, extra) = self.tables.split_at_mut(MHGU_TABLE_COUNT);
        let macros = &mut native[1];
        for (i, slots) in extra.iter_mut().enumerate() {
            for (j, script) in slots
                .iter_mut()
                .enumerate()
                .filter(|(_, bytes)| !bytes.is_empty())
            {
                let slot =
                    u8::try_from(macros.len()).context("no free GU macro slot for 4U event")?;
                bindings.push((MHGU_TABLE_COUNT + i, j, slot));
                macros.push(std::mem::take(script));
            }
        }
        Ok(bindings)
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

// The 4U descriptor table at FFE9F4 equals the first 0x92 entries of
// GU 1732C8C. Use the SDK decoder for both fixed and variable-size operands.
fn fold_script_species(script: &[u8], source: u8) -> Result<(Vec<u8>, usize)> {
    let mut out = Vec::with_capacity(script.len());
    let mut stack = Vec::new();
    let mut emitting = true;
    let mut folded = 0;
    let mut i = 0;
    while i < script.len() {
        let op = script[i];
        ensure!(op <= 0x91 || op == 0xff, "unknown 4U opcode {op:#x} at {i}");
        let size = insn_len(script, i).context("missing EMC operands")?;
        let instruction = script.get(i..i + size).context("short EMC instruction")?;
        i += size;
        if op == 0xff {
            ensure!(stack.is_empty(), "premature EMC end");
            out.extend_from_slice(&script[i - 1..]);
            break;
        }
        if is_block_op(op) {
            let sub = instruction[1];
            if sub == 0 {
                stack.push((op, emitting, false));
                if op == 0x46 {
                    folded += 1;
                    emitting = false;
                }
            } else if op == 0x31 && sub == 3 {
                // break targets the enclosing repeat, even inside other branches.
                ensure!(
                    stack.iter().any(|&(op, _, _)| op == 0x31),
                    "break outside repeat"
                );
            } else {
                let (open, parent, matched) = stack.last_mut().context("EMC case outside block")?;
                ensure!(*open == op, "mismatched EMC block {op:#x}");
                match sub {
                    1 | 2 if op == 0x46 => {
                        let select = !*matched && (sub == 2 || instruction[2] == source);
                        *matched |= select;
                        emitting = *parent && select;
                    }
                    1 | 2 => {}
                    0xff => {
                        emitting = *parent;
                        stack.pop();
                    }
                    _ => anyhow::bail!("invalid EMC block selector {sub:#x}"),
                }
            }
        }
        if emitting && op != 0x46 {
            out.extend_from_slice(instruction);
        }
    }
    ensure!(stack.is_empty(), "unclosed EMC block");
    Ok((out, folded))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn break_in_species_case_keeps_repeat_scope() {
        let script = [
            0x31, 0, 3, 0, 0x46, 0, 0x46, 1, 2, 0x31, 3, 0x46, 2, 0x19, 0x46, 0xff, 0x31, 0xff,
            0xff,
        ];
        assert_eq!(
            fold_script_species(&script, 2).unwrap().0,
            [0x31, 0, 3, 0, 0x31, 3, 0x31, 0xff, 0xff]
        );
        assert_eq!(
            fold_script_species(&script, 1).unwrap().0,
            [0x31, 0, 3, 0, 0x19, 0x31, 0xff, 0xff]
        );
        for bad in [
            &[0x31, 3][..],
            &[0x46, 0, 0x46, 1],
            &[0x46, 0, 0x46, 0xff, 0x31],
        ] {
            assert!(fold_script_species(bad, 1).is_err());
        }
    }

    #[test]
    fn extra_events_never_overwrite_macros() {
        let mut emc = EmcFile {
            version: EMC_VERSION,
            tables: vec![vec![]; MH4U_TABLE_COUNT],
        };
        emc.tables[1] = vec![vec![0xff], vec![]];
        emc.tables[21] = vec![vec![], vec![0x19, 0xff]];
        assert!(emc.encode_gu().is_err());
        assert_eq!(emc.relocate_extra_events().unwrap(), [(21, 1, 2)]);
        assert_eq!(emc.tables[1], [vec![0xff], vec![], vec![0x19, 0xff]]);
        assert!(emc.encode_gu().is_ok());
    }
}
