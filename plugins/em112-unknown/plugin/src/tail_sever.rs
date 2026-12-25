//! The 23605 cut gate owns only the tail's queued sever channel.

use mhgu_sdk::monster::context::MonsterContext;

use crate::port;

pub fn open(ctx: &MonsterContext<'_>, phase: u8) -> bool {
    // Vita 819B7A74 clears +2148 until form 6 and strict HP < 6000.
    phase >= 6 && ctx.health().0 < 6000
}

#[forge::hook(offset = 0x97ddc)]
unsafe fn settle_part_damage(actor: u32) -> u32 {
    let phase = crate::STATES.with(|states| states.get(&actor).map(|state| state.phase));
    if let Some(phase) = phase
        && let Some(ctx) = unsafe { MonsterContext::from_raw(actor) }
        && ctx.locally_owned()
        && !open(&ctx, phase)
    {
        let channel: unsafe extern "C" fn(u32, u32) -> i32 = unsafe {
            core::mem::transmute((forge::mem::text_addr() + 0x710f0) as usize)
        };
        // DTT tail record selects element/cut channel 1. 97DDC keeps
        // that pending dose distinct from the tail's ordinary damage.
        let cut = unsafe { channel(actor, 1) };
        if (0..3).contains(&cut) {
            let status = unsafe { ((actor + 5160) as *const u32).read() };
            let field = status + 1176 + 16 * cut as u32 + 2 * u32::from(port::TAIL_PART);
            unsafe { (field as *mut u16).write(0) };
        }
    }
    original!(actor)
}

pub fn install() {
    forge::install_hook!(forge::mem::text_addr(), settle_part_damage);
}
