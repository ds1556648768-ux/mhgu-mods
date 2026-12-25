//! ABI adapter for the per-actor passive receipt service.
use mhgu_sdk::monster::{hit::HunterHit,context::MonsterContext};
use super::super::runtime::get;
pub(super) fn accepted(c:&MonsterContext,h:&mut HunterHit){
    if let Some(a)=get(){(a.hit)(c.actor_address(),h.hunter().actor_address(),h.hit_serial())}
}
pub fn retire(actor:u32)->(u32,u32){
    let mut out=[0;2];
    if let Some(a)=get(){(a.retire)(actor,&mut out)}
    out.into()
}
