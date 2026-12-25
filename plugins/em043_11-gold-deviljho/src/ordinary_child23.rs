//! A committed native action and an original derivative are both necessary. In particular
//! an observed GU action with a convenient number cannot inherit its predecessor's timer.
use super::*;
include!("regular23_profile.rs");
#[derive(Clone,Copy)]
pub(super) struct Transfer {
   parent:ActionId, child:ActionId, mode:u8, child_seed:u16, pc:(u8,u8,u32), area:u8,
   owner:core::num::NonZeroU64, generation:u64,
}
#[inline(never)]
pub(crate) fn recorded(c:&MonsterContext<'_>,p:ActionId,d:ActionId,mode:u8,pre:Option<u16>)->bool{
 let Some(parent_seed)=pre else{return false};
 if p==d || c.current_action()!=d||!c.entering_action()||!c.locally_owned()||!c.in_active_area(){return false}
 let (Some(pc),Some(owner),Some(k),Some(dest))=(c.emc_position(),super::admitted_attempt(c),crate::native_motion::source_key(p),crate::native_motion::source_key(d)) else{return false};
 if !original_transfer(k,dest,mode){return false}
 let area=c.character().area();let child_seed=c.action_seed();
 with_admitted_controller(c,|h,i,t|{let l=h.live[i].as_mut()?;
     let (prev,seed,old_pc)=l.opening.last_admission?;
     if l.epoch!=t||prev!=p||old_pc!=Some(pc)||seed!=parent_seed||!h.receipts[i].sampled_owner26(){return None}
     l.opening.child23=Some(Transfer{parent:p,child:d,mode,child_seed,pc,area,owner,generation:l.opening.next_admission});Some(())
 }).flatten().is_some()
}
#[inline(never)]
pub(super) fn accepted(c:&MonsterContext<'_>,a:ActionId)->Option<(ActionId,u8)>{
 if c.current_action()!=a||!c.entering_action(){return None}
 let pc=c.emc_position()?;let t=super::admitted_attempt(c)?;let area=c.character().area();let seed=c.action_seed();
 with_admitted_controller(c,|h,i,epoch|{let l=h.live[i].as_mut()?;let q=l.opening.child23.take()?;
   (l.epoch==epoch && q.pc==pc&&q.area==area&&q.owner==t&&q.child==a&&q.child_seed==seed&&q.generation.checked_add(1)==Some(l.opening.next_admission))
     .then_some((q.parent,q.mode))
 }).flatten()
}
