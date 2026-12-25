//! Row-31 spread for the two admitted, local map-70 adaptations of source quest 55917.
use core::num::NonZeroU64;
use mhgu_sdk::{monster::context::MonsterContext,scene::Scene};
mod evidence {include!("fan55917_data.rs");}

/// Use only as Inputs::fan_predicate. The row-81 special action and source action-control
/// gate remain owned by world_contact::Lane::motion. No spawn/scene/attempt => no answer.
#[inline(never)]
pub fn ordinary(ctx:&MonsterContext<'_>, attempt:NonZeroU64, clip:u16)->Option<bool>{
    if !matches!(clip,41|52){return None}
    form11_ordinary(ctx,attempt)
}
/// The same two verified #55917 form11 slots supply v206's 816B2CCC predicate (EMD5 instead of 7).
#[inline(never)]
pub fn form11_ordinary(ctx:&MonsterContext<'_>,attempt:NonZeroU64)->Option<bool>{
    if crate::pair_spawn_host::admitted_attempt(ctx)!=Some(attempt){return None}
    let Scene::Quest(q)=Scene::current()? else{return None};
    if !matches!(q.number(),11_954_851|11_954_852) || q.map_id().0!=70 || q.is_night(){return None}
    // Both original seats have the same source species and class. Their *roster* is
    // consulted, never a partner's live HP, spawn index or currently present body.
    Some(evidence::ROW31_SPREAD)
}
