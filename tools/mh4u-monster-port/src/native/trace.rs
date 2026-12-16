//! Bounded constant propagation for the ARM code that selects a motion or
//! queues an action. Unknown conditions fork. A result is usable only if the
//! paths agree on the action, its phase and its trigger.
use super::{
    Action,
    dispatch::{Class, Entry},
};
use anyhow::{Context, Result, bail, ensure};
use mh4u_resource::arm::{Image, branch, immediate};
use std::cell::Cell;
use std::collections::{BTreeSet, HashSet};

type Value = Option<u32>;
// Symbolic bases are outside all segments of the 4U executable.
const ACTOR: u32 = 0x7000_0000;
const STATUS: u32 = 0x7100_0000;
const STACK: u32 = 0x7200_0000;
const WORK: u32 = 0x7300_0000;
const PHASE: u32 = STATUS + 324;
const TIMER: u32 = STATUS + 468;
const ELAPSED: u32 = 0x7400_0000;
const GROUP: u32 = STATUS + 464;
const SLOT: u32 = GROUP + 1;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Step {
    pub phase: u8,
    pub clip: Option<u16>,
    pub timer: Option<u16>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Effect {
    Tick(Step),
    Queue(Action),
    Resume,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Probe {
    Idle,
    End,
    Frame(u16),
    Past(u16),
    Expired,
    Remap(bool),
}

#[derive(Default)]
pub struct Paths {
    pub frames: BTreeSet<u16>,
    pub elapsed: BTreeSet<u16>,
    pub effects: BTreeSet<Effect>,
    pub landing: bool,
    pub reads_owner: bool,
}

#[derive(Debug, Default, Clone, Copy)]
pub struct Inputs {
    pub guest: bool,
    pub rank: Value,
    pub seed: Value,
    pub work: Option<(u16, u32)>,
    pub target: Value,
}

#[derive(Default, Clone)]
pub struct Reads {
    pub seed: Cell<Option<u8>>,
    pub work: Cell<Option<(u16, u32)>>,
    pub target: Cell<Option<u8>>,
}

#[derive(Clone)]
pub struct Trace<'a> {
    pub image: &'a Image<'a>,
    pub class: &'a Class,
    pub species: u8,
    pub action: Action,
    pub entry: Entry,
    pub inputs: Inputs,
    pub reads: Reads,
}

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
struct State {
    pc: u32,
    r: [Value; 16],
    s: [Value; 32],
    flags: u16,
    fcmp: Option<(u32, u32)>,
    step: Step,
    dest: Action,
    tail: bool,
    count_up: bool,
    target_selected: bool,
    saved: [Option<(u32, u32)>; 4],
}

// Each bit denotes one possible NZCV word. Preserve predicates across
// adjacent conditional instructions until a call or an instruction sets flags.
pub(super) fn condition(code: u32) -> u16 {
    const N: u16 = 0xff00;
    const Z: u16 = 0xf0f0;
    const C: u16 = 0xcccc;
    const V: u16 = 0xaaaa;
    let mask = match code >> 1 {
        0 => Z,
        1 => C,
        2 => N,
        3 => V,
        4 => C & !Z,
        5 => !(N ^ V),
        6 => !(N ^ V) & !Z,
        _ => u16::MAX,
    };
    if code & 1 == 0 { mask } else { !mask }
}

pub(super) fn compare(pair: Option<(u32, u32)>) -> u16 {
    let Some((a, b)) = pair else {
        return u16::MAX;
    };
    let (diff, overflow) = (a as i32).overflowing_sub(b as i32);
    let nzcv = u32::from(diff < 0) * 8
        + u32::from(diff == 0) * 4
        + u32::from(a >= b) * 2
        + u32::from(overflow);
    1 << nzcv
}

fn sample(bits: Value) -> Option<u16> {
    let x = f32::from_bits(bits?);
    (x > 0. && x == f32::from(x as u16)).then_some(x as u16)
}

fn arg(v: Value) -> Result<u8> {
    u8::try_from(v.context("dynamic action operand")?).context("invalid action byte")
}

/// Recognize the compiler's unsigned remainder by 100 before treating a
/// status halfword as a percentage. The comparison can use HS or HI.
fn roll_cutoff(image: &Image<'_>, pc: u32, seed: usize, r: &[Value; 16]) -> Option<u8> {
    let long = image.word(pc + 4)?;
    let quotient = (long >> 16) & 15;
    let mul = image.word(pc + 12)?;
    let product = (mul >> 16) & 15;
    let add = image.word(pc + 16)?;
    // hi(word * 0x51eb851f) >> 5, then word + ((q * -25) << 2).
    if long & 0xfff0_0ff0 != 0xe080_0090 | (seed as u32) << 8
        || r[(long & 15) as usize] != Some(0x51eb_851f)
        || image.word(pc + 8)? != 0xe1a0_02a0 | quotient << 12 | quotient
        || mul & 0xfff0_f0ff != 0xe000_0090 | quotient
        || r[(mul >> 8 & 15) as usize] != Some((-25i32) as u32)
        || add & 0xffff_0fff != 0xe080_0100 | (seed as u32) << 16 | product
    {
        return None;
    }
    let register = add >> 12 & 15;
    let mut rank = false;
    let mut g = false;
    for i in 5..30 {
        let p = pc + i * 4;
        let op = image.word(p)?;
        if branch(p, op) == Some(0x69ae70) {
            rank = true;
        }
        if rank && op == 0xe3500005 {
            g = true;
        }
        if g && op & 0xffff_f000 == 0xe350_0000 | register << 16 {
            let inclusive = match image.word(p + 4)? >> 24 {
                0x2a | 0x3a => true,
                0x8a | 0x9a => false,
                _ => return None,
            };
            let cutoff = immediate(op).checked_add(u32::from(!inclusive))?;
            return (1..100).contains(&cutoff).then_some(cutoff as u8);
        }
    }
    None
}

impl State {
    fn alu(&mut self, op: u32, pc: u32) -> Result<()> {
        let rd = (op >> 12 & 15) as usize;
        let rn = (op >> 16 & 15) as usize;
        let rm = (op & 15) as usize;
        let lhs = self.r[rn];
        let rhs = if op & (1 << 25) != 0 {
            Some(immediate(op))
        } else if op & 16 == 0 {
            let n = op >> 7 & 31;
            self.r[rm].and_then(|v| match (op >> 5 & 3, n) {
                (0, _) => Some(v << n),
                (_, 0) => None,
                (1, _) => Some(v >> n),
                (2, _) => Some(((v as i32) >> n) as u32),
                _ => Some(v.rotate_right(n)),
            })
        } else {
            None
        };
        let kind = op >> 21 & 15;
        if kind == 10 || kind == 11 {
            self.flags =
                compare(lhs.zip(rhs.map(|x| if kind == 11 { x.wrapping_neg() } else { x })));
            return Ok(());
        }
        if kind == 8 {
            self.flags = lhs.zip(rhs).map_or(u16::MAX, |(a, b)| match a & b {
                0 => 0x00f0,
                1..=0x7fffffff => 0x000f,
                _ => 0x0f00,
            });
            return Ok(());
        }
        ensure!(rd != 15 && kind != 9, "unsupported op {op:#x} at {pc:#x}");
        self.r[rd] = match kind {
            13 => rhs,
            15 => rhs.map(|x| !x),
            _ => lhs.zip(rhs).and_then(|(a, b)| {
                Some(match kind {
                    0 => a & b,
                    1 => a ^ b,
                    2 => a.wrapping_sub(b),
                    3 => b.wrapping_sub(a),
                    4 => a.wrapping_add(b),
                    12 => a | b,
                    14 => a & !b,
                    _ => return None,
                })
            }),
        };
        if op & (1 << 20) != 0 {
            self.flags = self.r[rd].map_or(u16::MAX, |v| match v {
                0 => 0x00f0,
                1..=0x7fff_ffff => 0x000f,
                _ => 0x0f00,
            });
        }
        Ok(())
    }
}

impl Trace<'_> {
    pub fn run(&self, step: Step, probe: Probe, dest: Action) -> Result<Paths> {
        let remap = matches!(probe, Probe::Remap(_));
        let mut r = [None; 16];
        r[0] = Some(ACTOR);
        r[13] = Some(STACK);
        r[1..4].copy_from_slice(&self.entry.args[..3]);
        if remap {
            r[1] = Some(GROUP);
            r[2] = Some(SLOT);
        }
        let start = State {
            pc: if remap {
                self.class.remap
            } else {
                self.entry.handler
            },
            r,
            s: [None; 32],
            flags: u16::MAX,
            fcmp: None,
            step,
            dest,
            tail: false,
            count_up: false,
            target_selected: false,
            saved: [None; 4],
        };
        let mut pending = vec![start];
        let mut paths = Paths::default();
        let mut joins = HashSet::new();
        let mut budget = 8192;
        while let Some(mut st) = pending.pop() {
            loop {
                ensure!(budget > 0, "unbounded or complex handler at {:#x}", st.pc);
                budget -= 1;
                let pc = st.pc;
                let raw = self
                    .image
                    .word(pc)
                    .with_context(|| format!("bad code address {pc:#x}"))?;
                st.pc += 4;
                let mask = condition(raw >> 28);
                if st.flags & mask == 0 {
                    continue;
                }
                let skipped = st.flags & !mask;
                if skipped != 0 {
                    pending.push(State {
                        flags: skipped,
                        ..st
                    });
                    st.flags &= mask;
                }
                let op = raw & 0x0fff_ffff;
                let rm = (op & 15) as usize;
                if op == 0x012fff1e || op & 0xffff8000 == 0x08bd8000 {
                    paths.effects.insert(if remap {
                        Effect::Queue(st.dest)
                    } else {
                        Effect::Tick(st.step)
                    });
                    break;
                }
                if op & !15 == 0x079ff100 {
                    let index = arg(st.r[rm])?;
                    st.pc = self.image.case(pc, index).context("unknown switch")?;
                    continue;
                }
                let blx = op & !15 == 0x012fff30 || op & !15 == 0x012fff10;
                let target = if blx {
                    Some(st.r[rm].context("indirect call")?)
                } else {
                    branch(pc, raw)
                };
                if let Some(to) = target {
                    let linked = if blx {
                        op & 32 != 0
                    } else {
                        op & (1 << 24) != 0
                    };
                    if !linked && !st.tail && !blx && !matches!(to, 0x94ef9c | 0x94e350) {
                        ensure!(to.abs_diff(start.pc) < 0x4000, "external tail {to:#x}");
                        st.pc = to;
                        continue;
                    }
                    if self.call(&mut st, to, probe, &mut paths)? {
                        break;
                    }
                    if !linked {
                        paths.effects.insert(Effect::Tick(st.step));
                        break;
                    }
                    // Equivalent paths often rejoin after a visual effect.
                    if !joins.insert(st) {
                        break;
                    }
                    continue;
                }
                if op & 0x0ff0_fff0 == 0x0150_0000
                    && st.r[(op >> 16 & 15) as usize] == Some(ELAPSED)
                {
                    let at = sample(st.r[rm]).context("dynamic scene threshold")?;
                    let cc = self.image.word(st.pc).context("missing timer branch")? >> 28;
                    ensure!(matches!(cc, 12 | 13), "unsupported timer predicate");
                    paths.elapsed.insert(at);
                    st.flags = compare(Some((
                        u32::from(matches!(probe,Probe::Past(f) if f>=at)),
                        0,
                    )));
                    continue;
                }
                self.data(&mut st, pc, op, remap, &mut paths)?;
            }
        }
        Ok(paths)
    }

    fn call(&self, st: &mut State, to: u32, probe: Probe, paths: &mut Paths) -> Result<bool> {
        let remap = matches!(probe, Probe::Remap(_));
        let [this, a, b, ..] = st.r;
        let result = match to {
            0x94ef9c => {
                ensure!(!remap && this == Some(ACTOR), "foreign action request");
                if let Some(target) = self.inputs.target {
                    ensure!(
                        st.target_selected == (target != 255),
                        "target search and assignment disagree"
                    );
                }
                paths.effects.insert(Effect::Queue((arg(a)?, arg(b)?)));
                return Ok(true);
            }
            0x94e350 => {
                ensure!(!remap && this == Some(ACTOR), "foreign motion");
                st.step.clip = Some(u16::try_from(a.context("dynamic clip")?)?);
                None
            }
            0xb05df4 => Some(u32::from(probe == Probe::End)),
            0x941dbc | 0x91ab1c if to == 0x941dbc || matches!(a, Some(0 | 1)) => {
                let at = sample(st.s[0]).context("dynamic motion frame")?;
                paths.frames.insert(at);
                let continuous = to == 0x91ab1c && a == Some(1);
                Some(u32::from(
                    matches!(probe,Probe::Frame(f) if f==at || continuous && f>at),
                ))
            }
            0x90f994 => st.step.clip.map(u32::from),
            0x942258 | 0x92dd04 => {
                paths.landing = true;
                None
            }
            0xb052c4 if a == Some(TIMER) => {
                st.count_up = true;
                this
            }
            0xb0709c if a == Some(TIMER) => {
                let expired = probe == Probe::Expired;
                if expired {
                    st.step.timer = Some(0);
                }
                st.step.timer.map(|_| u32::from(expired))
            }
            0x69ae70 => self.inputs.rank,
            0x918f70 if this == Some(ACTOR) => {
                let kind = arg(a)?;
                ensure!(
                    self.reads.target.get().is_none_or(|old| old == kind),
                    "multiple target search modes"
                );
                self.reads.target.set(Some(kind));
                self.inputs.target
            }
            0x935fc4 if this == Some(ACTOR) && self.inputs.target.is_some() => {
                ensure!(a == self.inputs.target, "target changed after search");
                st.target_selected = true;
                None
            }
            0x91e130 if remap && a == Some(0) => Some(u32::from(probe == Probe::Remap(true))),
            _ if remap => bail!("dynamic remap call {to:#x}"),
            _ if self.image.word(self.class.vtable + 0x164) == Some(to) => {
                paths.effects.insert(Effect::Resume);
                return Ok(true);
            }
            _ => None,
        };

        // AAPCS volatile registers and flags cannot carry constants across calls.
        st.r[..4].fill(None);
        st.r[0] = result;
        st.r[12] = None;
        st.s[..16].fill(None);
        st.flags = u16::MAX;
        st.fcmp = None;
        Ok(false)
    }

    fn data(&self, st: &mut State, pc: u32, op: u32, remap: bool, paths: &mut Paths) -> Result<()> {
        let rd = (op >> 12 & 15) as usize;
        let rn = (op >> 16 & 15) as usize;
        let rm = (op & 15) as usize;
        match op {
            0x0320f000 => {}
            0x092d0000..=0x092dffff | 0x08bd0000..=0x08bdffff => {
                let bytes = 4 * (op & 0xffff).count_ones();
                if op >> 16 == 0x092d {
                    st.r[13] = st.r[13].map(|v| v.wrapping_sub(bytes));
                    let mut address = st.r[13];
                    for i in 0..4 {
                        if op & (1 << i) != 0 {
                            st.saved[i] = address.zip(st.r[i]);
                            address = address.map(|v| v.wrapping_add(4));
                        }
                    }
                } else {
                    st.tail = op & 0x4000 != 0;
                    for i in 0..13 {
                        if op & (1 << i) != 0 {
                            st.r[i] = None;
                        }
                    }
                    st.r[13] = st.r[13].map(|v| v.wrapping_add(bytes));
                }
            }
            _ if op & 0x0fff0f00 == 0x0d2d0b00 || op & 0x0fff0f00 == 0x0cbd0b00 => {
                let bytes = 4 * (op & 255);
                st.r[13] = st.r[13].map(|v| {
                    if rn == 13 && op >> 24 == 13 {
                        v.wrapping_sub(bytes)
                    } else {
                        v.wrapping_add(bytes)
                    }
                });
            }
            _ if op & 0x0f000f00 == 0x0d000a00 => {
                let sd = rd * 2 + ((op >> 22) & 1) as usize;
                let off = (op & 255) * 4;
                let addr = st.r[rn].map(|v| {
                    if op & (1 << 23) != 0 {
                        v.wrapping_add(off)
                    } else {
                        v.wrapping_sub(off)
                    }
                });
                if op & (1 << 20) != 0 {
                    st.s[sd] = if rn == 15 {
                        self.image.literal(pc)
                    } else if addr == Some(TIMER) {
                        st.step.timer.map(|v| f32::from(v).to_bits())
                    } else {
                        addr.and_then(|a| self.image.word(a))
                    };
                } else if addr == Some(TIMER) {
                    st.step.timer = sample(st.s[sd]);
                }
            }
            0x0ef1fa10 => st.flags = compare(st.fcmp),
            _ if op & 0x0f000f00 == 0x0e000a00 => {
                let sd = rd * 2 + ((op >> 22) & 1) as usize;
                let sm = rm * 2 + ((op >> 5) & 1) as usize;
                match op & 0x0fbf0fd0 {
                    0x0eb00a40 => st.s[sd] = st.s[sm],
                    0x0eb40ac0 | 0x0eb40a40 => {
                        st.fcmp = st.s[sd].zip(st.s[sm]).and_then(|(a, b)| {
                            let (x, y) = (f32::from_bits(a), f32::from_bits(b));
                            x.partial_cmp(&y).map(|ord| match ord {
                                std::cmp::Ordering::Less => (0, 1),
                                std::cmp::Ordering::Equal => (0, 0),
                                std::cmp::Ordering::Greater => (1, 0),
                            })
                        });
                    }
                    _ if op & 0x10 != 0 => st.r[rd] = None,
                    _ => st.s[sd] = None,
                }
            }
            _ if op & 0x0f000000 == 0x05000000 => {
                let off = op & 4095;
                let addr = st.r[rn].map(|v| {
                    if op & (1 << 23) != 0 {
                        v.wrapping_add(off)
                    } else {
                        v.wrapping_sub(off)
                    }
                });
                if op & (1 << 21) != 0 {
                    st.r[rn] = addr;
                }
                if op & (1 << 20) != 0 {
                    ensure!(rd != 15, "dynamic jump at {pc:#x}");
                    st.r[rd] = if rn == 15 {
                        self.image.literal(pc)
                    } else {
                        match addr {
                            Some(ACTOR) => Some(self.class.vtable),
                            Some(v) if v == ACTOR + 3624 => Some(STATUS),
                            Some(v) if v == ACTOR + 36232 => Some(WORK),
                            Some(STACK) => self.entry.args[3],
                            Some(v) if (STACK - 64..STACK).contains(&v) => st
                                .saved
                                .iter()
                                .flatten()
                                .find(|(addr, _)| *addr == v)
                                .map(|&(_, x)| x),
                            Some(PHASE) => Some(st.step.phase.into()),
                            Some(TIMER) if st.count_up => Some(ELAPSED),
                            Some(v) if v == STATUS + 448 => Some(self.species.into()),
                            Some(v) if v == STATUS + 458 => Some(self.action.0.into()),
                            Some(v) if v == STATUS + 459 => Some(self.action.1.into()),
                            Some(v) if v == STATUS + 473 && op & (1 << 22) != 0 => {
                                paths.reads_owner = true;
                                Some(u32::from(!self.inputs.guest))
                            }
                            Some(GROUP) if remap => Some(st.dest.0.into()),
                            Some(SLOT) if remap => Some(st.dest.1.into()),
                            Some(v) if v == self.class.vtable + 0x164 => self.image.word(v),
                            _ => None,
                        }
                    };
                } else {
                    match addr {
                        Some(GROUP) if remap => st.dest.0 = arg(st.r[rd])?,
                        Some(SLOT) if remap => st.dest.1 = arg(st.r[rd])?,
                        _ if remap => bail!("unknown remap store at {pc:#x}"),
                        Some(PHASE) => st.step.phase = arg(st.r[rd])?,
                        Some(TIMER) => st.step.timer = sample(st.r[rd]),
                        Some(v) if (STACK - 64..STACK).contains(&v) => {
                            for saved in &mut st.saved {
                                if saved.is_some_and(|(addr, _)| addr == v) {
                                    *saved = None;
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            _ if op & 0x0fe00000 == 0x08800000 => {
                ensure!(
                    !remap && op & 0x8000 == 0,
                    "unknown block transfer at {pc:#x}"
                );
                if op & (1 << 20) != 0 {
                    for i in 0..15 {
                        if op & (1 << i) != 0 {
                            st.r[i] = None;
                        }
                    }
                }
            }
            _ if op & 0x0f200f00 == 0x0c000a00 && !remap => {
                let sd = rd * 2 + ((op >> 22) & 1) as usize;
                let count = (op & 255) as usize;
                ensure!(sd + count <= 32, "invalid VFP register range");
                if op & (1 << 20) != 0 {
                    st.s[sd..sd + count].fill(None);
                }
            }
            _ if op & 0x0ff0_00f0 == 0x0080_0090 => {
                // UMULL followed by LSR, MUL, ADD lowers a constant remainder.
                let product = st.r[rm]
                    .zip(st.r[(op >> 8 & 15) as usize])
                    .map(|(a, b)| u64::from(a) * u64::from(b));
                st.r[rd] = product.map(|v| v as u32);
                st.r[rn] = product.map(|v| (v >> 32) as u32);
            }
            _ if op & 0x0ff0_f0f0 == 0x0000_0090 => {
                st.r[rn] = st.r[rm]
                    .zip(st.r[(op >> 8 & 15) as usize])
                    .map(|(a, b)| a.wrapping_mul(b));
            }
            _ if op & 0x0f0000f0 == 0x00000090 => {
                st.r[rn] = None;
                if op & (1 << 23) != 0 {
                    st.r[rd] = None;
                }
                if op & (1 << 20) != 0 {
                    st.flags = u16::MAX;
                }
            }
            _ if matches!(op & 0x0ff0_00f0, 0x01d0_00b0 | 0x01d0_00f0) => {
                let off = (op >> 4 & 0xf0) | (op & 15);
                let addr = st.r[rn].and_then(|v| v.checked_add(off));
                st.r[rd] = match addr {
                    Some(v) if v == STATUS + 466 => {
                        if self.reads.seed.get().is_none() {
                            self.reads.seed.set(roll_cutoff(self.image, pc, rd, &st.r));
                        }
                        self.inputs.seed
                    }
                    Some(v) if (WORK..WORK + 65536).contains(&v) => {
                        let offset = (v - WORK) as u16;
                        if let Some(cmp) = self.image.word(pc + 4)
                            && cmp & 0xfff0_f000 == 0xe350_0000
                            && (cmp >> 16 & 15) as usize == rd
                        {
                            let field = (offset, immediate(cmp));
                            ensure!(
                                self.reads.work.get().is_none_or(|old| old == field),
                                "multiple work comparisons"
                            );
                            self.reads.work.set(Some(field));
                        }
                        self.inputs
                            .work
                            .filter(|(off, _)| *off == offset)
                            .map(|(_, value)| value)
                    }
                    _ => None,
                };
            }
            _ if op & 0x0e000090 == 0x00000090 => {
                // Halfword / doubleword accesses to animation work space.
                ensure!(
                    !remap && op & 0x60 != 0,
                    "unsupported memory operation at {pc:#x}"
                );
                if op & (1 << 20) != 0 {
                    st.r[rd] = None;
                } else if op & 0x60 == 0x40 && rd < 15 {
                    st.r[rd..=rd + 1].fill(None);
                }
            }
            _ if op & 0x0c000000 == 0 => {
                st.alu(op, pc)?;
            }
            _ if op & 0x0fff03f0 == 0x06ff0070 => st.r[rd] = st.r[rm].map(|v| v & 65535),
            _ => bail!("unsupported op {op:#x} at {pc:#x}"),
        }
        Ok(())
    }
}
