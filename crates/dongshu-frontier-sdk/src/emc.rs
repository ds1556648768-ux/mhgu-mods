//! Preserve the GU retail EMC query for variants with a verified native parent.
use mhgu_sdk::{monster::context::MonsterContext, service};

const EM043_TABLE: u32 = 0x17C6DEC;
const QUERY_SLOT: usize = 133;
const EM043_QUERY: u32 = 0xE83EA0;
const QUERY_HEAD: [u32; 3] = [0xE92D4830, 0xE1A04000, 0xE3510003];

/// Dispatch to GU 1.4's retail uEm043_00 query (selectors 0–3 and retail
/// defaults). Some(0) is an actual return from that query.
///
/// # Safety
/// Call only for a live actor built by the team's GU 1.4 SpeciesActor
/// descriptor ABI. That ABI stores the descriptor at vtable[-3] and
/// its actor/parent tables after eight MtDTI words. Use the active Forge
/// text address for base. Other descriptors do not have this layout.
pub unsafe fn em043_parent(base: u32, ctx: &MonsterContext<'_>, selector: u8) -> Option<i32> {
    if base == 0 || !service::on_game_thread() {
        return None;
    }
    let table = base.checked_add(EM043_TABLE)? as *const u32;
    let entry = base.checked_add(EM043_QUERY)?;
    unsafe {
        if (entry as *const [u32; 3]).read() != QUERY_HEAD || table.add(QUERY_SLOT).read() != entry {
            return None;
        }
        let actor = ctx.actor_address() as *const *const u32;
        let vtable = actor.read();
        if vtable.is_null() || vtable == table {
            return None;
        }
        let descriptor = vtable.sub(3).read() as *const [u32; 10];
        if descriptor.is_null() {
            return None;
        }
        let [.., actor_table, parent_table] = descriptor.read();
        if actor_table != vtable as u32 || parent_table != table as u32 {
            return None;
        }
        let query: unsafe extern "C" fn(*const *const u32, u32) -> i32 =
            core::mem::transmute(entry as usize);
        Some(query(actor, u32::from(selector)))
    }
}
