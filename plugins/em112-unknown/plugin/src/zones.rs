use crate::routes::{FINAL_PHASE_ZONES, PHASE_ZONES};
use mhgu_sdk::monster::context::MonsterContext;

// GU 1.4.0 BABB8 and BABF4 assign a DTT row pointer to each live hitzone.
// The two native DTT banks cannot hold all eight UNKNOWN banks. Keep the same
// pointer ABI and use the plugin-resident rows generated from FZ EMD 81D93444.
pub fn apply(ctx: &MonsterContext<'_>, phase: u8, final_shield: bool) {
    const ACTOR_STATUS: usize = 5160;
    const ACTOR_TUNING: usize = 30188;
    const HITZONE_ROWS: usize = 1048;

    let actor = ctx.actor_address() as usize;
    if actor == 0 || unsafe { *((actor + ACTOR_TUNING) as *const u32) } == 0 {
        return;
    }
    let status = unsafe { *((actor + ACTOR_STATUS) as *const usize) };
    if status == 0 {
        return;
    }
    let rows = (status + HITZONE_ROWS) as *mut *const u8;
    let bank = if phase == 8 && final_shield {
        &FINAL_PHASE_ZONES
    } else {
        &PHASE_ZONES[usize::from(phase - 1)]
    };
    for (slot, row) in bank.iter().enumerate() {
        unsafe { rows.add(slot).write(row.as_ptr()) };
    }
}
