//! Small interpreter for the Vita 82C55500 combat calls.
// Only walk siblings of the current condition. 14 can be nested inside 14,
// and 83 can contain several empty bands. Resume directly after the request.
fn skip(code: &[u8], pc: &mut usize, op: u8, want: u8) -> Option<()> {
    let mut depth = 0;
    loop {
        let a = *code.get(*pc)?;
        let b = *code.get(*pc + 1)?;
        if a == op {
            if b == 0 {
                depth += 1;
            } else if depth == 0 && (b == want || b == 2 && op != 0x83 || b == 255) {
                *pc += 2;
                return Some(());
            } else if b == 2 && op != 0x83 || b == 255 {
                depth -= 1;
            }
        }
        *pc += match (a, b) {
            (5, _) | (0x78, 0) | (0x79, 0) => 4,
            (0x14 | 0x83, 0) | (0x79, 1) => 3,
            (0x84, _) => 1,
            _ => 2,
        };
    }
}

pub fn step(
    code: &[u8],
    cursor: &mut u8,
    band: usize,
    yaw: u16,
    allowed: impl Fn(u8) -> bool,
) -> Option<(u8, u8)> {
    let mut pc = usize::from(*cursor);
    *cursor = 0;
    while pc < code.len() {
        let op = code[pc];
        if op == 0x84 {
            return None;
        }
        let kind = *code.get(pc + 1)?;
        pc += 2;
        match (op, kind) {
            (5, group) => {
                let slot = *code.get(pc)?;
                pc += 2;
                if pc < code.len() {
                    *cursor = pc as u8;
                }
                return Some((group, slot));
            }
            (0x14, 0) => {
                let angle = (u32::from(*code.get(pc)?) * 65536 + 180) / 360;
                pc += 1;
                if u32::from((yaw as i16).unsigned_abs()) < angle {
                    skip(code, &mut pc, op, 1)?;
                }
            }
            (0x78, 0) => {
                let lo = u16::from(*code.get(pc)?) << 8;
                let hi = u16::from(*code.get(pc + 1)?) << 8;
                pc += 2;
                if !(lo..=hi).contains(&yaw) {
                    skip(code, &mut pc, op, 1)?;
                }
            }
            (0x14 | 0x78, 1) => skip(code, &mut pc, op, 2)?,
            (0x14 | 0x78, 2) | (0x79, 3) | (0x83, 255) => {}
            (0x83, 0) => {
                pc += 1;
                skip(code, &mut pc, op, 1 + band as u8)?;
            }
            (0x83, _) => skip(code, &mut pc, op, 255)?,
            // All 79 calls here use 00 02 q, case 0 -> 84, case 1 -> body.
            (0x79, 0) => {
                if *code.get(pc)? != 2
                    || !allowed(*code.get(pc + 1)?)
                    || code.get(pc + 2..pc + 9)? != [0x79, 1, 0, 0x84, 0x79, 1, 1]
                {
                    return None;
                }
                pc += 9;
            }
            _ => return None,
        }
    }
    None
}
