//! GU's Zinogre has the same target search and 8/9 dispatch as 4U.
//! These entries use the common actor/status fields and the loaded LMT.
use mhgu_sdk::monster::{ActionId, context::MonsterContext};

pub(super) fn choose(ctx: &mut MonsterContext<'_>, kind: u8) -> bool {
    // EFA510: C752C searches hunters first, then companions. C6CE8 takes
    // the packed result, including bit 7 for a companion, and updates slot 0.
    let base = forge::mem::text_addr();
    unsafe {
        let find: unsafe extern "C" fn(u32, u32) -> u32 =
            core::mem::transmute((base + 0xc752c) as usize);
        let target = find(ctx.actor_address(), u32::from(kind)) as u8;
        if target == 255 {
            return false;
        }
        let select: unsafe extern "C" fn(u32, u32) -> u32 =
            core::mem::transmute((base + 0xc6ce8) as usize);
        select(ctx.actor_address(), u32::from(target));
    }
    true
}

pub(super) fn handler(id: ActionId) -> Option<unsafe extern "C" fn(u32) -> u32> {
    let offset = match (id.group, id.slot) {
        (8, 0) => 0xf01c18,     // 546 -> 13, target validation and timeout
        (9, 0..=2) => 0xf02164, // F01F18 or 548, then 1:20/21
        _ => return None,
    };
    Some(unsafe { core::mem::transmute((forge::mem::text_addr() + offset) as usize) })
}
