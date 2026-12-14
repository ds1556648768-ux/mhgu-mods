//! Voljang (species 158) EMD 301/302 selectors, 27 action macros, blends, and parabolic curves.
use anyhow::{Context, Result, bail, ensure};
use mhfz_monster_port::behavior::{ACTION_GROUP, Band, FIRST_SLOT, Program, Script, Source};
use std::fmt::Write;

const ROOT_DESCRIPTOR: u32 = 0x82b2cbd8;
const ACTION_MACRO_COUNT: usize = 27;
const MOTION_ROW_COUNT: usize = 152;
const PARABOLA_Y_TABLE: u32 = 0x82b2c9e8;
const PARABOLA_Z_TABLE: u32 = 0x82b2ca5c;

fn expect(script: &mut Script<'_>, bytes: &[u8]) -> Result<()> {
    script.0 = script.0.strip_prefix(bytes).with_context(|| {
        format!(
            "expected Voljang script bytes {bytes:02x?}, found {:02x?}",
            &script.0[..script.0.len().min(bytes.len())]
        )
    })?;
    Ok(())
}

/// Parse one Voljang EMD combat selector (301 calm / 302 enraged):
/// 5 distance bands with nested airborne (`9B`) and 90-degree (`14 00 5a`) splits -> 8 buckets A..=H.
fn parse_selector(mut script: Script<'_>) -> Result<[Band; 8]> {
    expect(&mut script, &[0x83, 0x00, 0x04])?;

    // Band 1: d <= 600 -> A (airborne), B (angle >= 90), C (angle < 90)
    expect(&mut script, &[0x83, 0x01, 0x9b, 0x00])?;
    let a = script.weights()?;
    expect(&mut script, &[0x9b, 0x01, 0x14, 0x00, 0x5a])?;
    let b = script.weights()?;
    expect(&mut script, &[0x14, 0x01])?;
    let c = script.weights()?;
    expect(&mut script, &[0x14, 0x02, 0x9b, 0x02])?;

    // Band 2: 600 < d <= 1200 -> D (angle >= 90), E (angle < 90)
    expect(&mut script, &[0x83, 0x02, 0x14, 0x00, 0x5a])?;
    let d = script.weights()?;
    expect(&mut script, &[0x14, 0x01])?;
    let e = script.weights()?;
    expect(&mut script, &[0x14, 0x02])?;

    // Bands 3..5: F (1200..2700], G (2700..5000], H (>5000)
    expect(&mut script, &[0x83, 0x03])?;
    let f = script.weights()?;
    expect(&mut script, &[0x83, 0x04])?;
    let g = script.weights()?;
    expect(&mut script, &[0x83, 0x05])?;
    let h = script.weights()?;
    expect(&mut script, &[0x83, 0xff, 0xff, 0x01])?;

    Ok([a, b, c, d, e, f, g, h])
}

#[derive(Clone, Copy, Debug)]
enum Op {
    Request(u8, u8),
    JumpIfNotAngle { threshold: u16, target: u8 },
    JumpIfNotRage { target: u8 },
    JumpIfNotDistLe { dist: u16, target: u8 },
    JumpIfNotRelYaw { lo: u16, hi: u16, target: u8 },
    JumpIfNotQuery { query: u8, target: u8 },
    Jump { target: u8 },
    BumpRng,
}

impl Op {
    fn set_target(&mut self, target: u8) -> Result<()> {
        match self {
            Self::JumpIfNotAngle { target: t, .. }
            | Self::JumpIfNotRage { target: t }
            | Self::JumpIfNotDistLe { target: t, .. }
            | Self::JumpIfNotRelYaw { target: t, .. }
            | Self::JumpIfNotQuery { target: t, .. }
            | Self::Jump { target: t } => {
                *t = target;
                Ok(())
            }
            other => bail!("cannot patch jump target on {other:?}"),
        }
    }

    fn fmt_rust(self) -> String {
        match self {
            Self::Request(g, s) => format!("MacroOp::Request({g}, {s})"),
            Self::JumpIfNotAngle { threshold, target } => {
                format!("MacroOp::JumpIfNotAngle {{ threshold: {threshold}, target: {target} }}")
            }
            Self::JumpIfNotRage { target } => format!("MacroOp::JumpIfNotRage {{ target: {target} }}"),
            Self::JumpIfNotDistLe { dist, target } => {
                format!("MacroOp::JumpIfNotDistLe {{ dist: {dist}, target: {target} }}")
            }
            Self::JumpIfNotRelYaw { lo, hi, target } => {
                format!("MacroOp::JumpIfNotRelYaw {{ lo: {lo}, hi: {hi}, target: {target} }}")
            }
            Self::JumpIfNotQuery { query, target } => {
                format!("MacroOp::JumpIfNotQuery {{ query: {query}, target: {target} }}")
            }
            Self::Jump { target } => format!("MacroOp::Jump {{ target: {target} }}"),
            Self::BumpRng => "MacroOp::BumpRng".to_string(),
        }
    }
}

/// Compile one Vita action macro (root[18][slot], terminated by `FF 02`) into flat jump bytecode.
fn compile_macro(mut bytes: &[u8]) -> Result<Vec<Op>> {
    struct Frame {
        opcode: u8,
        branch_pc: usize,
        else_jump_pc: Option<usize>,
    }

    let take = |b: &mut &[u8]| -> Result<u8> {
        let (&first, rest) = b.split_first().context("truncated Voljang action macro")?;
        *b = rest;
        Ok(first)
    };

    let mut ops: Vec<Op> = Vec::new();
    let mut stack: Vec<Frame> = Vec::new();

    loop {
        let op = take(&mut bytes)?;
        match op {
            0x05 => {
                let group = take(&mut bytes)?;
                let slot = take(&mut bytes)?;
                let mode = take(&mut bytes)?;
                ensure!(mode == 0, "unexpected action request mode byte {mode:#x}");
                ops.push(Op::Request(group, slot));
            }
            0x84 => ops.push(Op::BumpRng),
            0x14 | 0x35 | 0x36 | 0x78 => {
                let sub = take(&mut bytes)?;
                match sub {
                    0 => {
                        let instr = match op {
                            0x14 => {
                                let deg = take(&mut bytes)?;
                                // 816A9956 rounds degrees to u16 half-turn units.
                                let threshold = ((u32::from(deg) * 65536 + 180) / 360) as u16;
                                Op::JumpIfNotAngle {
                                    threshold,
                                    target: 0,
                                }
                            }
                            0x35 => Op::JumpIfNotRage { target: 0 },
                            0x36 => {
                                let units = take(&mut bytes)?;
                                Op::JumpIfNotDistLe {
                                    dist: u16::from(units) * 100,
                                    target: 0,
                                }
                            }
                            0x78 => {
                                let lo = u16::from(take(&mut bytes)?) << 8;
                                let hi = u16::from(take(&mut bytes)?) << 8;
                                Op::JumpIfNotRelYaw { lo, hi, target: 0 }
                            }
                            _ => unreachable!(),
                        };
                        let branch_pc = ops.len();
                        ops.push(instr);
                        stack.push(Frame {
                            opcode: op,
                            branch_pc,
                            else_jump_pc: None,
                        });
                    }
                    1 => {
                        let frame = stack.last_mut().context("orphan else in Voljang macro")?;
                        ensure!(
                            frame.opcode == op && frame.else_jump_pc.is_none(),
                            "mismatched else for opcode {op:#x}"
                        );
                        let jump_pc = ops.len();
                        ops.push(Op::Jump { target: 0 });
                        let after = u8::try_from(ops.len())?;
                        ops[frame.branch_pc].set_target(after)?;
                        frame.else_jump_pc = Some(jump_pc);
                    }
                    2 => {
                        let frame = stack.pop().context("orphan end in Voljang macro")?;
                        ensure!(frame.opcode == op, "mismatched end for opcode {op:#x}");
                        let after = u8::try_from(ops.len())?;
                        if let Some(jump_pc) = frame.else_jump_pc {
                            ops[jump_pc].set_target(after)?;
                        } else {
                            ops[frame.branch_pc].set_target(after)?;
                        }
                    }
                    other => bail!("invalid conditional sub-op {other:#x} for {op:#x}"),
                }
            }
            0x79 => {
                let sub = take(&mut bytes)?;
                match sub {
                    0 => {
                        let cases = take(&mut bytes)?;
                        let query = take(&mut bytes)?;
                        ensure!(cases == 1, "expected single-case query in Voljang macro");
                        let sub2 = take(&mut bytes)?;
                        let sub2_op = take(&mut bytes)?;
                        let val = take(&mut bytes)?;
                        ensure!(
                            sub2 == 0x79 && sub2_op == 1 && val == 1,
                            "expected `79 01 01` after `79 00 01 {query}`"
                        );
                        let branch_pc = ops.len();
                        ops.push(Op::JumpIfNotQuery { query, target: 0 });
                        stack.push(Frame {
                            opcode: 0x79,
                            branch_pc,
                            else_jump_pc: None,
                        });
                    }
                    2 => {
                        let frame = stack.last_mut().context("orphan 79 default")?;
                        ensure!(
                            frame.opcode == 0x79 && frame.else_jump_pc.is_none(),
                            "mismatched 79 default"
                        );
                        let jump_pc = ops.len();
                        ops.push(Op::Jump { target: 0 });
                        let after = u8::try_from(ops.len())?;
                        ops[frame.branch_pc].set_target(after)?;
                        frame.else_jump_pc = Some(jump_pc);
                    }
                    3 => {
                        let frame = stack.pop().context("orphan 79 end")?;
                        ensure!(frame.opcode == 0x79, "mismatched 79 end");
                        let after = u8::try_from(ops.len())?;
                        if let Some(jump_pc) = frame.else_jump_pc {
                            ops[jump_pc].set_target(after)?;
                        } else {
                            ops[frame.branch_pc].set_target(after)?;
                        }
                    }
                    other => bail!("invalid 79 sub-op {other:#x}"),
                }
            }
            0xff => {
                let kind = take(&mut bytes)?;
                ensure!(kind == 2, "expected macro return FF 02, got FF {kind:02x}");
                ensure!(stack.is_empty(), "unclosed branch in Voljang macro");
                ensure!(!ops.is_empty(), "empty Voljang macro");
                return Ok(ops);
            }
            other => bail!("unsupported Voljang macro opcode {other:#x}"),
        }
    }
}

fn read_curve(vita: &mhfz_monster_port::Vita<'_>, ptr: u32) -> Result<Vec<(f32, f32)>> {
    if ptr == 0 {
        return Ok(Vec::new());
    }
    let bytes = vita.at(ptr)?;
    let mut out = Vec::new();
    for pair in bytes.as_chunks::<8>().0 {
        let frame = f32::from_le_bytes(pair[0..4].try_into()?);
        let value = f32::from_le_bytes(pair[4..8].try_into()?);
        if !out.is_empty() && frame == 0. && value == 0. {
            break;
        }
        ensure!(
            frame.is_finite() && value.is_finite(),
            "non-finite Voljang curve entry at {ptr:#x}"
        );
        out.push((frame, value));
        ensure!(out.len() <= 32, "unterminated Voljang curve at {ptr:#x}");
    }
    Ok(out)
}

pub(super) fn build(source: &Source<'_>) -> Result<Program> {
    let vita = source.vita;

    // 81091862 loads EMD scripts 301 (calm) and 302 (enraged) for G-Rank Origin Voljang.
    let calm = parse_selector(source.emd_script(301)?)?;
    let enraged = parse_selector(source.emd_script(302)?)?;
    let limits = source.distances(4)?;
    ensure!(
        limits == [600.0, 1200.0, 2700.0, 5000.0],
        "unexpected Voljang distance limits {limits:?}"
    );

    let mut bindings = String::new();
    writeln!(
        bindings,
        "pub const DISTANCE_LIMITS: [f32; 4] = {:?};",
        [limits[0], limits[1], limits[2], limits[3]]
    )?;
    writeln!(
        bindings,
        "pub const SELECTOR: [[[u8; 32]; 8]; 2] = {:#?};",
        [calm, enraged]
    )?;

    let rage = source.rage()?;
    writeln!(
        bindings,
        "pub const RAGE_THRESHOLD: u16 = {};",
        rage.threshold
    )?;
    writeln!(
        bindings,
        "pub const RAGE_FRAMES: f32 = {:?};",
        2. * f32::from(rage.ticks)
    )?;
    writeln!(
        bindings,
        "pub const RAGE_GAINS: [f32; 11] = {:?};",
        rage.gains
    )?;
    writeln!(bindings, "pub const RAGE_SPEED: f32 = {:?};", rage.speed)?;
    writeln!(bindings, "pub const RAGE_ATTACK: f32 = {:?};", rage.attack)?;

    // 8168ED54 -> 8257F6A4[5] = 824B1540: 152 twelve-byte motion descriptor rows (+6 in, +7 out).
    let motion_table = vita.ptr(0x8257ddf4 + 40 * 158 + 20)?;
    ensure!(
        motion_table == 0x824b1540,
        "unexpected Voljang motion table {motion_table:#x}"
    );
    let rows = vita
        .at(motion_table)?
        .get(..MOTION_ROW_COUNT * 12)
        .context("short Voljang motion descriptor table")?;
    let blends: Vec<(u8, u8)> = rows
        .chunks_exact(12)
        .enumerate()
        .map(|(i, row)| {
            ensure!(
                usize::from(row[0]) == i,
                "Voljang motion row {i} mismatch ({})",
                row[0]
            );
            Ok((row[6], row[7]))
        })
        .collect::<Result<_>>()?;
    writeln!(
        bindings,
        "pub const MOTION_BLEND: [(u8, u8); {MOTION_ROW_COUNT}] = {blends:?};"
    )?;

    // 8109208E parabolic displacement tables (3 entries each).
    let mut y_curves = Vec::new();
    let mut z_curves = Vec::new();
    for i in 0..3u32 {
        y_curves.push(read_curve(vita, vita.ptr(PARABOLA_Y_TABLE + 4 * i)?)?);
        z_curves.push(read_curve(vita, vita.ptr(PARABOLA_Z_TABLE + 4 * i)?)?);
    }
    writeln!(bindings, "pub const PARABOLA_Y: [&[(f32, f32)]; 3] = [")?;
    for c in &y_curves {
        writeln!(bindings, "    &{c:?},")?;
    }
    writeln!(bindings, "];")?;
    writeln!(bindings, "pub const PARABOLA_Z: [&[(f32, f32)]; 3] = [")?;
    for c in &z_curves {
        writeln!(bindings, "    &{c:?},")?;
    }
    writeln!(bindings, "];")?;

    // Compile all 27 action macros from root[18] = 82B2CAE8.
    let macro_dir = vita.ptr(ROOT_DESCRIPTOR + 18 * 4)?;
    ensure!(
        macro_dir == 0x82b2cae8,
        "unexpected Voljang macro directory {macro_dir:#x}"
    );
    bindings.push_str(
        "#[derive(Clone, Copy, Debug, PartialEq, Eq)]\npub enum MacroOp {\n    Request(u8, u8),\n    JumpIfNotAngle { threshold: u16, target: u8 },\n    JumpIfNotRage { target: u8 },\n    JumpIfNotDistLe { dist: u16, target: u8 },\n    JumpIfNotRelYaw { lo: u16, hi: u16, target: u8 },\n    JumpIfNotQuery { query: u8, target: u8 },\n    Jump { target: u8 },\n    BumpRng,\n}\n",
    );
    writeln!(
        bindings,
        "pub const ACTION_MACROS: [&[MacroOp]; {ACTION_MACRO_COUNT}] = ["
    )?;
    for slot in 0..ACTION_MACRO_COUNT {
        let addr = vita.ptr(macro_dir + 4 * slot as u32)?;
        let ops = compile_macro(vita.at(addr)?)
            .with_context(|| format!("compile Voljang macro {slot} at {addr:#x}"))?;
        bindings.push_str("    &[");
        for (i, op) in ops.iter().enumerate() {
            if i > 0 {
                bindings.push_str(", ");
            }
            bindings.push_str(&op.fmt_rust());
        }
        bindings.push_str("],\n");
    }
    bindings.push_str("];\n");

    // Minimal idle GU EMC command table: routes combat decision ticks into the plugin's
    // action 3:128 (`IDLE`), matching em110's runtime-driven state machine.
    let idle = vec![0, ACTION_GROUP, FIRST_SLOT, 0x20, 0, 255];
    Ok(Program {
        states: vec![idle.clone(), vec![255], vec![255], idle],
        bindings,
        ..Program::default()
    })
}
