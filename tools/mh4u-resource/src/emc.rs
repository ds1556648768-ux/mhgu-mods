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
        let file = Self { version, tables };
        file.validate()?;
        Ok(file)
    }

    fn validate(&self) -> Result<()> {
        ensure!(
            matches!(self.tables.len(), MHGU_TABLE_COUNT | MH4U_TABLE_COUNT),
            "invalid EMC table count"
        );
        for (table, slots) in self.tables.iter().enumerate() {
            ensure!(slots.len() <= 256, "oversized EMC table {table}");
            for (slot, script) in slots.iter().enumerate() {
                let commands =
                    instructions(script).with_context(|| format!("EMC slot {table}:{slot}"))?;
                for cmd in commands {
                    let (target, index) = match *cmd {
                        [0x14, m] => (1, m),
                        // In a macro or event, 20 advances the cursor instead.
                        [0x20, state] if table == 0 => (0, state),
                        _ => continue,
                    };
                    ensure!(
                        self.tables[target]
                            .get(usize::from(index))
                            .is_some_and(|bytes| !bytes.is_empty()),
                        "EMC slot {table}:{slot} references missing slot {target}:{index}"
                    );
                }
            }
        }
        Ok(())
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
        // Check edits before a newly appended macro could hide an invalid call.
        self.validate()?;
        let mut bindings = Vec::new();
        let (native, extra) = self.tables.split_at_mut(MHGU_TABLE_COUNT);
        let macros = &mut native[1];
        let count = extra.iter().flatten().filter(|s| !s.is_empty()).count();
        ensure!(
            macros.len() + count <= 256,
            "no free GU macro slot for 4U event"
        );
        for (i, slots) in extra.iter_mut().enumerate() {
            for (j, script) in slots
                .iter_mut()
                .enumerate()
                .filter(|(_, bytes)| !bytes.is_empty())
            {
                let slot = macros.len() as u8;
                bindings.push((MHGU_TABLE_COUNT + i, j, slot));
                macros.push(std::mem::take(script));
            }
        }
        Ok(bindings)
    }

    /// Repack into GU's 21-table `EMC\0` binary layout, verifying tables 21.. are empty.
    pub fn encode_gu(&self) -> Result<Vec<u8>> {
        self.validate()?;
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

        let tables = &self.tables[..MHGU_TABLE_COUNT];
        let mut dir_off = 16 + MHGU_TABLE_COUNT * 16;
        let slot_count: usize = tables.iter().map(Vec::len).sum();
        out.resize(dir_off + slot_count * 16, 0);
        for (t, slots) in tables.iter().enumerate() {
            if slots.is_empty() {
                continue;
            }
            let row = 16 + t * 16;
            out[row..row + 4].copy_from_slice(&(slots.len() as u32).to_le_bytes());
            out[row + 4..row + 8].copy_from_slice(&(dir_off as u32).to_le_bytes());
            for (s, payload) in slots.iter().enumerate() {
                if payload.is_empty() {
                    continue;
                }
                let start = out.len();
                out.extend_from_slice(payload);
                out.resize(out.len().next_multiple_of(4), 0);
                let srow = dir_off + s * 16;
                out[srow..srow + 4].copy_from_slice(&(payload.len() as u32).to_le_bytes());
                out[srow + 4..srow + 8].copy_from_slice(&(start as u32).to_le_bytes());
            }
            dir_off += slots.len() * 16;
        }
        Ok(out)
    }
}

/// Split a script at native instruction boundaries. The first 0x92 entries of
/// 4U FFE9F4 and GU 1732C8C agree. An absent slot differs from an empty return (FF).
pub fn instructions(script: &[u8]) -> Result<Vec<&[u8]>> {
    let mut out = Vec::new();
    let mut stack = Vec::new();
    let mut pc = 0;
    while pc < script.len() {
        let op = script[pc];
        ensure!(
            op <= 0xa6 || op == 0xff,
            "unknown native EMC opcode {op:#x} at {pc}"
        );
        let size = insn_len(script, pc).context("missing EMC operands")?;
        let cmd = script.get(pc..pc + size).context("short EMC instruction")?;
        out.push(cmd);
        pc += size;
        if op == 0xff {
            ensure!(stack.is_empty(), "premature EMC end");
            ensure!(pc == script.len(), "bytes after EMC end");
        } else if is_block_op(op) {
            match cmd[1] {
                0 => stack.push(op),
                // Break can appear in another branch inside the repeat.
                3 if op == 0x31 => ensure!(stack.contains(&op), "break outside repeat"),
                1 | 2 => ensure!(stack.last() == Some(&op), "unmatched EMC case {op:#x}"),
                0xff => ensure!(stack.pop() == Some(op), "unmatched EMC end {op:#x}"),
                sub => anyhow::bail!("invalid EMC block selector {sub:#x}"),
            }
        }
    }
    ensure!(stack.is_empty(), "unclosed EMC block");
    ensure!(
        out.last().is_none_or(|cmd| cmd[0] == 0xff),
        "unterminated EMC script"
    );
    Ok(out)
}

fn fold_script_species(script: &[u8], source: u8) -> Result<(Vec<u8>, usize)> {
    let mut out = Vec::with_capacity(script.len());
    let mut stack = Vec::new();
    let mut emitting = true;
    let mut folded = 0;
    for cmd in instructions(script)? {
        ensure!(
            cmd[0] <= 0x91 || cmd[0] == 0xff,
            "unknown 4U opcode {:#x}",
            cmd[0]
        );
        match *cmd {
            [0x46, 0] => {
                folded += 1;
                stack.push((emitting, false));
                emitting = false;
            }
            [0x46, 1, _] | [0x46, 2] => {
                let (parent, matched) = stack.last_mut().context("missing species check")?;
                let select = !*matched && (cmd[1] == 2 || cmd[2] == source);
                *matched |= select;
                emitting = *parent && select;
            }
            [0x46, 0xff] => emitting = stack.pop().context("missing species check")?.0,
            _ if emitting => out.extend_from_slice(cmd),
            _ => {}
        }
    }
    Ok((out, folded))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file() -> EmcFile {
        EmcFile {
            version: EMC_VERSION,
            tables: vec![vec![]; MH4U_TABLE_COUNT],
        }
    }

    #[test]
    fn check_references_only_at_command_boundaries() -> Result<()> {
        let mut emc = file();
        // 14 and 20 are operands here. The second 20 is in a macro, not a state jump.
        emc.tables[0] = vec![vec![0, 0x14, 0x20, 0x14, 1, 0xff]];
        emc.tables[1] = vec![vec![0x20, 99, 0xff], vec![0xff], vec![]];
        emc.encode_gu()?;
        for bad in [
            vec![0x20, 1, 0xff], // no state 1
            vec![0x14, 2, 0xff], // absent macro
            vec![0x14, 3, 0xff], // beyond the directory
            vec![0x14, 0],       // no end instruction
            vec![0x14],          // truncated operand
            vec![0xff, 0x14, 0, 0xff],
            vec![0x6f, 0, 11, 0x6e, 0xff, 0xff],
        ] {
            emc.tables[0][0] = bad;
            assert!(emc.encode_gu().is_err(), "{:?}", emc.tables[0][0]);
        }
        Ok(())
    }

    #[test]
    fn event_relocation_does_not_fill_dangling_calls_or_partially_overflow() {
        let mut emc = file();
        emc.tables[0].push(vec![0x14, 0, 0xff]);
        emc.tables[21].push(vec![0xff]);
        assert!(emc.relocate_extra_events().is_err());
        assert!(emc.tables[1].is_empty());
        emc.tables[1] = vec![vec![0xff]; 255];
        emc.tables[22].push(vec![0xff]);
        let before = emc.tables.clone();
        assert!(emc.relocate_extra_events().is_err());
        assert_eq!(emc.tables, before);
        emc.tables[22].clear();
        assert_eq!(emc.relocate_extra_events().unwrap(), [(21, 0, 255)]);
        assert!(emc.encode_gu().is_ok());
    }

    #[test]
    fn nested_species_branches_follow_the_original_call_site() {
        let script = [
            0x46, 0, 0x46, 1, 49, 0x46, 0, 0x46, 1, 48, 0x14, 1, 0x46, 2, 0x14, 2, 0x46, 0xff,
            0x46, 2, 0x14, 3, 0x46, 0xff, 0xff,
        ];
        assert_eq!(
            fold_script_species(&script, 49).unwrap(),
            (vec![0x14, 2, 0xff], 2)
        );
        assert_eq!(
            fold_script_species(&script, 48).unwrap(),
            (vec![0x14, 3, 0xff], 2)
        );
    }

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
        let mut emc = file();
        emc.tables[1] = vec![vec![0xff], vec![]];
        emc.tables[21] = vec![vec![], vec![0x19, 0xff]];
        assert!(emc.encode_gu().is_err());
        assert_eq!(emc.relocate_extra_events().unwrap(), [(21, 1, 2)]);
        assert_eq!(emc.tables[1], [vec![0xff], vec![], vec![0x19, 0xff]]);
        assert!(emc.encode_gu().is_ok());
    }
}
