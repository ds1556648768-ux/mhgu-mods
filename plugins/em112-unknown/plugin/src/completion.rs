//! The upstream CommonLarge native-completion provider is the single retry
//! owner after a genuine completed playback. The original macro must not
//! draw again merely because a native action request was not accepted.
//! Do not use Resume for a running clip or airborne movement: upstream
//! BC8B0 resets native movement mode before entering the requested action.
use mhgu_sdk::monster::{ActionId,TransitionMode,behavior::{BehaviorExt,Completion},context::MonsterContext};
use crate::{with_state,is_source,transition_phase,flight,IDLE};

#[derive(Clone,Copy)]
pub(crate) struct Pending{from:ActionId,seed:u16,to:ActionId,mode:TransitionMode,air_source:Option<(u32,bool)>,age:f32,offered:bool}
// Store the actual Frontier action as well as GU's alternating SOURCE_A/B id.
// The latter alone cannot distinguish a different source request on a later tick.
fn selected_source(ctx:&MonsterContext<'_>)->Option<(u32,bool)>{
 with_state(ctx,|s|s.pending_source.map(|a|(a.encode(),a.arena_target)))
}
// Same bounded native-admission window as the pre-existing playback watchdog.
const GRACE:f32=18.;
pub(crate) static BEHAVIOR:BehaviorExt=BehaviorExt{
 complete:Some(complete), before_look:None,map_joint:None,
};
fn owns_terminal(ctx:&MonsterContext<'_>,p:Pending)->bool {
 ctx.locally_owned() && ctx.health().0>0 && crate::battle_actor(ctx) &&
 ctx.current_action()==p.from && ctx.action_seed()==p.seed &&
 !ctx.entering_action() && flight::is_airborne(ctx)==p.air_source.is_some() &&
 (p.air_source.is_none() || selected_source(ctx)==p.air_source) &&
 with_state(ctx,|s|s.playback.finished()) &&
 (is_source(p.from)||transition_phase(p.from).is_some()) &&
 ctx.hunters_in_area().iter().any(Option::is_some)
}
pub(crate) fn record_request(ctx:&MonsterContext<'_>,from:ActionId,seed:u16,to:ActionId,actual:ActionId,mode:TransitionMode) {
 if actual==to {with_state(ctx,|s|s.completion_pending=None);return;}
 if actual!=from || to==from || to==IDLE {return;}
 let air_source=if flight::is_airborne(ctx){
  if !is_source(to){return;}
  let Some(a)=selected_source(ctx) else{return;};
  Some(a)
 }else{None};
 let p=Pending{from,seed,to,mode,air_source,age:0.,offered:false};
 if !owns_terminal(ctx,p) ||
 !(is_source(to)||transition_phase(to).is_some()) {return;}
 with_state(ctx,|s|s.completion_pending=Some(p));
 forge::log::prelude::info!("23605 R37 completed request not accepted from={}:{} seed={} to={}:{}; retain original selection",from.group,from.slot,seed,to.group,to.slot);
}
extern "C" fn complete(ctx:&MonsterContext<'_>)->Completion {
 let Some(p)=with_state(ctx,|s|s.completion_pending)else{return Completion::Native;};
 if p.air_source.is_some() || !owns_terminal(ctx,p) || p.age>=GRACE{return Completion::Native;}
 let first=with_state(ctx,|s|match s.completion_pending.as_mut(){
  Some(q) if q.from==p.from&&q.seed==p.seed&&q.to==p.to=>!core::mem::replace(&mut q.offered,true),
  _=>false,
 });
 if first {forge::log::prelude::info!("23605 R37 genuine MHB3 completion resumes retained {:}:{:} seed={}",p.to.group,p.to.slot,p.seed);}
 // Provider checks the native actor action AND entry state and returns
 // behavior::RETRY when not accepted. We never manufacture the receipt.
 Completion::Resume(p.to)
}
// Only a rejected, genuinely selected airborne terminal protects against the
// unsolicited normal/force idle.  Explicit idle, hit, death, sync & area exit win.
pub(crate) fn protects_idle(ctx:&MonsterContext<'_>)->bool{
 let Some(p)=with_state(ctx,|s|if s.explicit_idle{None}else{s.completion_pending})else{return false;};
 p.air_source.is_some() && p.age<GRACE && owns_terminal(ctx,p)
}
pub(crate) fn await_native(ctx:&mut MonsterContext<'_>,frames:f32)->bool {
 let Some(p)=with_state(ctx,|s|s.completion_pending)else{return false;};
 if !owns_terminal(ctx,p) {
  with_state(ctx,|s|s.completion_pending=None);
  return false;
 }
 let wait=with_state(ctx,|s|{
  let Some(q)=s.completion_pending.as_mut() else{return false;};
  if frames.is_finite()&&frames>0.{q.age+=frames;}
  q.age<GRACE
 });
 if wait {
  // Ground uses its upstream completion provider; its BC8B0 preamble is
  // deliberately never used in flight. Reoffer the unchanged original action
  // with its ORIGINAL mode, once on a subsequent owner tick. Do not reroll,
  // mutate flight mode, restart playback, synthesize a sample, or reset age.
  if p.air_source.is_some() && frames.is_finite() && frames>0. && !p.offered {
   let offer=with_state(ctx,|s|s.completion_pending.as_mut().is_some_and(|q|
     q.from==p.from && q.seed==p.seed && q.to==p.to && q.air_source==p.air_source &&
     !core::mem::replace(&mut q.offered,true)));
   if offer{
    ctx.request_action(p.to,p.mode);
    let observed=ctx.current_action();
    if observed==p.to{
     with_state(ctx,|s|s.completion_pending=None);
    }
    forge::log::prelude::info!("23605 R42 air retained native request from={}:{} seed={} to={}:{} observed={}:{}",p.from.group,p.from.slot,p.seed,p.to.group,p.to.slot,observed.group,observed.slot);
   }
  }
  return true;
 }
 // Never strand a monster if the engine does not call the completion
 // provider. Only after the existing bounded admission window expires,
 // release the unaccepted original branch and reselect from a fresh cursor.
 with_state(ctx,|s|{
  s.completion_pending=None;s.pending_source=None;s.pending_source_id=None;s.brain.interrupt();
 });
 forge::log::prelude::info!("23605 R37 retained native transition expired {:}:{:}->{}:{}; original fresh selection",p.from.group,p.from.slot,p.to.group,p.to.slot);
 false
}
