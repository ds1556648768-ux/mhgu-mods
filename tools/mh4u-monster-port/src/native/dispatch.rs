//! Follow the 4U factory and the two levels of actor dispatch. The ARC's
//! resource owner is not necessarily the actor class used by the game.
use super::Action;
use anyhow::{Context, Result, ensure};
use mh4u_resource::arm::{Image, branch, immediate};

#[derive(Debug)]
pub struct Class {
    pub constructor: u32,
    pub vtable: u32,
    pub dispatch: u32,
    pub remap: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct Entry {
    pub slot_pc: u32,
    pub handler: u32,
    pub args: [Option<u32>; 4],
}

impl Class {
    pub fn resolve(image: &Image<'_>, species: u8) -> Result<Self> {
        // 690228 switches on the source species, then allocates the actor
        // and calls its constructor. Non-null branches can join another case.
        let mut pc = image
            .case(0x6902a4, species)
            .context("missing MH4U 690228 factory case")?;
        let mut calls = 0;
        for _ in 0..40 {
            let op = image.word(pc).context("truncated MH4U actor factory")?;
            match op >> 24 {
                0xeb => {
                    calls += 1;
                    if calls == 2 {
                        let ctor = branch(pc, op).context("invalid MH4U constructor")?;
                        return Self::constructor(image, ctor)
                            .with_context(|| format!("no actor vtable in {ctor:#x}"));
                    }
                }
                0xea | 0x1a => {
                    pc = branch(pc, op).context("invalid factory branch")?;
                    continue;
                }
                _ => {}
            }
            pc += 4;
        }
        anyhow::bail!("no constructor for em{species:03}")
    }

    fn constructor(image: &Image<'_>, constructor: u32) -> Option<Self> {
        for pc in (constructor..constructor.checked_add(128)?).step_by(4) {
            let op = image.word(pc)?;
            if op & 0xffff_0000 != 0xe59f_0000 {
                continue;
            }
            let store = 0xe580_0000 | (op & 0xf000);
            if !(1..=6).any(|i| image.word(pc + 4 * i) == Some(store)) {
                continue;
            }
            let vtable = image.literal(pc)?;
            let dispatch = image.word(vtable.checked_add(0xb0)?)?;
            let remap = image.word(vtable.checked_add(0xb8)?)?;
            image.word(dispatch)?;
            image.word(remap)?;
            return Some(Self {
                constructor,
                vtable,
                dispatch,
                remap,
            });
        }
        None
    }

    pub fn entry(&self, image: &Image<'_>, (group, slot): Action) -> Result<Entry> {
        let mut pc = self.dispatch;
        let mut reg = [None; 16];
        let mut stack = None;
        let mut flags = u16::MAX;
        let mut slot_pc = None;
        let mut group_read = false;
        let mut tail = false;
        for _ in 0..96 {
            let raw = image.word(pc).context("invalid action entry")?;
            let here = pc;
            pc += 4;
            let mask = super::trace::condition(raw >> 28);
            if flags & mask == 0 {
                continue;
            }
            ensure!(flags & !mask == 0, "conditional action wrapper");
            let op = raw & 0x0fff_ffff;
            let rd = (op >> 12 & 15) as usize;
            let rn = (op >> 16 & 15) as usize;
            let rm = (op & 15) as usize;
            if op & !15 == 0x079ff100 {
                let key = reg[rm].context("dynamic action switch")?;
                pc = image
                    .case(here, u8::try_from(key)?)
                    .context("invalid dispatch case")?;
                if slot_pc.is_some() {
                    slot_pc = Some(pc);
                }
                continue;
            }
            if let Some(to) = branch(here, raw) {
                let first = image.word(to).context("invalid action handler")?;
                if let Some(slot_pc) = slot_pc {
                    if op >> 24 == 0xb || tail || first >> 16 == 0xe92d || first == 0xe52de004 {
                        return Ok(Entry {
                            slot_pc,
                            handler: to,
                            args: [reg[1], reg[2], reg[3], stack],
                        });
                    }
                }
                // A group dispatch can call or tail-call a second dispatcher.
                // Shared stubs also jump between the individual slot cases.
                pc = to;
                tail = false;
                continue;
            }
            match op {
                0x012fff1e => break,
                _ if op & 0x0fff8000 == 0x08bd8000 => break,
                _ if op & 0x0ff00fff == 0x05d001ca => {
                    reg[rd] = Some(u32::from(group));
                    group_read = true;
                }
                _ if op & 0x0ff00fff == 0x05d001cb => {
                    ensure!(group_read, "missing group selector");
                    reg[rd] = Some(u32::from(slot));
                    slot_pc = Some(pc);
                }
                _ if op & 0x0ff0f000 == 0x03500000 => {
                    flags = super::trace::compare(reg[rn].map(|v| (v, immediate(op))))
                }
                _ if op & 0x0fff0000 == 0x03a00000 => reg[rd] = Some(immediate(op)),
                _ if op & 0x0fff0ff0 == 0x01a00000 => reg[rd] = reg[rm],
                _ if op & 0x0ff00000 == 0x02400000 => {
                    reg[rd] = reg[rn].map(|v| v.wrapping_sub(immediate(op)))
                }
                _ if op & 0x0fff0fff == 0x058d0000 => stack = reg[rd],
                _ if op & 0x0fff0000 == 0x059f0000 => reg[rd] = image.literal(here),
                _ if op & 0x0fff0000 == 0x08bd0000 => tail = op & 0x4000 != 0,
                _ if op == 0x0320f000 || rd >= 13 || op >> 24 == 0xc || op >> 16 == 0x092d => {}
                _ => {
                    if op >> 26 == 0 && op & (1 << 20) != 0 {
                        flags = u16::MAX;
                    }
                    reg[rd] = None;
                }
            }
        }
        anyhow::bail!("no action handler at {pc:#x}")
    }
}
