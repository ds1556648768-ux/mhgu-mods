//! GU 1.4 stores one magnitude for all bits in a contact. Keep the native
//! status magnitude and correct the individual elemental terms before summing.
use super::{BLADE_CONTACT_OFFSETS, read, recorded_strike};

const ELEMENTS: u32 = 0x2f0;
const STATUS: u32 = 0x20007;

#[derive(Clone, Copy)]
pub(super) struct Correction {
    mask: u32,
    ratio: f32,
}

// Only called for an independent Strike after 2B76CC built the primary channel.
pub(super) unsafe fn combine(actor: u32, hit: u32) -> Option<Correction> {
    unsafe {
        let table = read::<u32>(actor, 0);
        if table == 0 {
            return None;
        }
        let getter = read::<u32>(table, 348);
        if getter == 0 {
            return None;
        }
        let stat: unsafe extern "C" fn(u32, u32) -> i32 = core::mem::transmute(getter);
        let secondary = stat(actor, 18);
        if !(1..=9).contains(&secondary) {
            return None;
        }
        let primary = stat(actor, 17);
        if !(1..=9).contains(&primary) || primary == secondary || (primary > 5 && secondary > 5) {
            return None;
        }
        let bits = (hit + 72) as *mut u32;
        let power = (hit + 80) as *mut u16;
        let first = bits.read() & (ELEMENTS | STATUS);
        let a = power.read();
        if first == 0 && primary <= 5 || first != 0 && a == 0 {
            return None;
        }
        // Use the same native roll index as the first channel. 2B76CC has
        // already incremented the byte once. Do not repeat KO, crit or motion.
        let resolve: unsafe extern "C" fn(u32, *mut u64, *mut u16, u32, u32, u32, u32) -> u32 =
            core::mem::transmute(forge::mem::text_addr() + 0x2acfb8);
        let mut mask = 0u64;
        let mut b = 0u16;
        resolve(
            actor,
            &mut mask,
            &mut b,
            1,
            1,
            u32::from(read::<u16>(actor, 9506)),
            u32::from(read::<u8>(actor, 9508).wrapping_sub(1)),
        );
        let second = mask as u32;
        if second == 0 || b == 0 || first & second != 0 {
            return None;
        }
        bits.write(bits.read() | second);
        if first == 0 || second & STATUS != 0 {
            power.write(b);
            if first == 0 {
                ((hit + 88) as *mut u8).write(10);
                return None;
            }
            Some(Correction {
                mask: first,
                ratio: f32::from(a) / f32::from(b),
            })
        } else {
            Some(Correction {
                mask: second,
                ratio: f32::from(b) / f32::from(a),
            })
        }
    }
}

// S18, S20, S24, S26 and S28 contain dragon, fire, water, ice and thunder
// after GU's 173944 hitzone lookup. Leave zero/resisted terms zero.
unsafe extern "C" fn adjust(actor: u32, hit: u32, terms: *mut f32) -> u32 {
    let resume = forge::mem::text_addr() + 0x177094;
    if actor == 0 || !mhgu_sdk::service::on_game_thread() {
        return resume;
    }
    let Some(hand) = BLADE_CONTACT_OFFSETS
        .iter()
        .position(|&o| hit.wrapping_sub(actor) == o)
    else {
        return resume;
    };
    unsafe {
        let local = super::super::local_hunter() == actor;
        let strike = recorded_strike(actor, hit, hand, local);
        if let Some(c) = strike.as_ref().and_then(|s| s.correction) {
            let index = match c.mask {
                0x80 => 0,
                0x10 => 2,
                0x20 => 6,
                0x200 => 8,
                0x40 => 10,
                _ => return resume,
            };
            *terms.add(index) *= c.ratio;
        }
    }
    resume
}

// 17708C is also the branch target when dragon is absent. Replay both
// displaced instructions; the next instruction sets r1 for 16DB68.
#[unsafe(naked)]
unsafe extern "C" fn settle() {
    core::arch::naked_asm!(
        "push {{r4, lr}}",
        "vpush {{d9-d14}}",
        "mov r0, r5",
        "mov r1, r6",
        "mov r2, sp",
        "bl {adjust}",
        "mov ip, r0",
        "vpop {{d9-d14}}",
        "pop {{r4, lr}}",
        "vldr s30, [sp, #0x50]",
        "mov r0, r4",
        "bx ip",
        adjust = sym adjust,
    );
}

pub(super) fn install(base: u32) {
    unsafe {
        forge::sys::hook::forge_hook_create(
            (base + 0x17708c) as _,
            settle as _,
            core::ptr::null_mut(),
        );
    }
}
