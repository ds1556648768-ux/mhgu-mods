//! Native GU input provider for the existing port-kit yaw-lowering scheme.
//! Does not dispatch, re-roll or complete an action and is not installed alone.
use mhgu_sdk::monster::{behavior::EmcQueryFn, context::MonsterContext};

mod shared_yaw {
    include!("../local/port-kit/yaw.rs");
    pub(super) fn read(id: u8, relative: Option<u16>, valid: u8, thresholds: &[(u8, u16)]) -> i32 {
        yaw_query(id, relative, valid, thresholds).unwrap_or(0)
    }
}

// Query IDs and native inclusive thresholds are emitted by the same shared
// compiler as the EMC inputs. Do not rebuild a second table in the actor host.
use crate::pair_inputs::{VALID, YAW};
use crate::source_meter::SOURCE_METER_QUERY;

extern "C" fn read(ctx: &MonsterContext<'_>, id: u8) -> i32 {
    if !crate::pair_spawn_host::owns_spawn(ctx) {
        return 0;
    }
    #[cfg(feature="source-main")] if crate::pair_spawn_host::opening::claims(id){return crate::pair_spawn_host::opening::query(ctx,id);}
    if (crate::emc_link::BAND_RECEIPT_BASE..=crate::emc_link::BAND_RECEIPT_END).contains(&id) {
        return i32::from(crate::pair_spawn_host::publish_selected_band(ctx,id-crate::emc_link::BAND_RECEIPT_BASE));
    }
    if id == crate::emc_link::SOURCE_WORD_READY_QUERY {
        return i32::from(crate::pair_spawn_host::source_word_ready(ctx));
    }
    if id == crate::emc_link::SOURCE_WORD_STEP_QUERY {
        return i32::from(crate::pair_spawn_host::source_word_step(ctx));
    }
    if id == crate::emc_link::STATE3_QUERY {
        return crate::pair_spawn_host::state3_case(ctx);
    }
    if id == crate::sector_query::ORDERED_SECTOR_QUERY {
        return crate::pair_spawn_host::ordered_sector(ctx).unwrap_or(0);
    }
    if id == SOURCE_METER_QUERY {
        // No value until original initialization and real committed event
        // stream exist for this live owner. This never reads visible HP.
        return crate::pair_spawn_host::source_meter_half_query(ctx);
    }
    // In the original angle opcode the selector first writes B24 with
    // 81696E72 and then evaluates heading. GU's cached target yaw does not
    // provide that write, or prove the source target mode.
    let is_yaw=YAW.iter().any(|&(query,_)|query==id);
    if !is_yaw && id!=VALID {return 0;}
    let relative=crate::pair_spawn_host::source_yaw_relative(ctx,is_yaw);
    shared_yaw::read(id, relative, VALID, YAW)
}

/// Attach through MonsterEntity::emc_query only in the proven generated host.
pub const QUERY: EmcQueryFn = read;

/// Classify before checking ownership: a private miss is still Some(0).
pub fn private(ctx:&MonsterContext<'_>,id:u8)->Option<i32> {
    use crate::emc_link::*;
    let claimed=(cfg!(feature="source-main") && crate::pair_spawn_host::opening::claims(id)) || matches!(id,STATE3_QUERY|SOURCE_WORD_READY_QUERY|SOURCE_WORD_STEP_QUERY|
        SOURCE_METER_QUERY|crate::sector_query::ORDERED_SECTOR_QUERY|VALID)
        || (BAND_RECEIPT_BASE..=BAND_RECEIPT_END).contains(&id)
        || YAW.iter().any(|&(key,_)|key==id);
    claimed.then(||read(ctx,id))
}
