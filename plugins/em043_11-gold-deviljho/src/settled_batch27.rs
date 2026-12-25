//! Consumes only an ordered positive batch explicitly committed at the two sides of the
//! same GU HP transaction. A contribution is not necessarily a distinct hunter weapon hit.
use super::*;
use crate::pair_inputs::host_readback::{RAGE_GAINS,RAGE_THRESHOLD};
/// Validate the source record, not an observed HP delta, arbitrary HDE, or guessed source.
#[inline(never)]
fn valid27(w:Watch,event:&batchabi::Event,last:u64,prev:u64)->Option<u64>{
    let count=usize::try_from(event.count).ok()?;
    if w.scope!=event.scope||event.sequence<=last||count==0||count>batchabi::MAX_CONTRIBUTIONS||
       event._reserved!=0||event.hp==0||event.hp>=event.before||event.before>event.maximum||
       event.before.checked_sub(event.hp)!=Some(event.total){return None}
    let mut seq=prev;let mut total=0u32;
    for part in &event.contributions[..count]{
        if part.actor!=w.scope.actor || part.sequence<=seq || part.part>=8 || part.mode==2 || part.admitted<=0 ||
           i16::try_from(part.admitted).is_err(){return None}
        // Attribution to a hunter is not a requirement of primary HP, nor evidence that a
        // particular weapon affected a particular player. Optional source_* is not read.
        total=total.checked_add(part.admitted as u32)?;seq=part.sequence;
    }
    (total==event.total).then_some(seq)
}
/// If exact history was lost, a new independent observable stream can allow fresh ordinary
/// source actions. It does not assign the missing damage nor reopen the pending-rage test.
#[inline(never)]
fn uncredited27(ctx:&MonsterContext<'_>,w:Watch,api:&batchabi::Api,first:u32)->bool{
    if first==u32::MAX || !receipts::retail_owned(ctx){return false}
    let hp=ctx.health();if hp.0==0||hp.0>hp.1{return false}
    let Some((mut seq,mut parts))=with_admitted_controller(ctx,|h,i,_|{
       let r=&h.receipts[i];
       (r.damage_watch.is_some_and(|s|s.scope==w.scope&&s.batch)&&r.damage_unknown)
         .then_some((r.stream_sequence26.max(r.last_damage),r.batch_parts27))
    }).flatten()else{return false};
    for _ in 0..32{let mut ev=batchabi::Event::default();
       if !(api.pop)(ctx,&w.scope,&mut ev){break}
       let Some(s)=valid27(w,&ev,seq,parts)else{return false};
       seq=ev.sequence;parts=s;
    }
    let mut now=u32::MAX;if !(api.gaps)(ctx,&w.scope,&mut now)||first!=now||ctx.health()!=hp{return false}
    with_admitted_controller(ctx,|h,i,_|{
       let r=&mut h.receipts[i];if !r.damage_unknown || !r.damage_watch.is_some_and(|s|s.scope==w.scope&&s.batch){return false}
       let s=receipts::HealthObservation26{gaps:first,sequence:seq,hp};
       #[cfg(feature="source-main")] if r.observed26!=Some(s){if let Some(l)=h.live[i].as_mut(){super::super::opening::clear_native_wait26(&mut l.opening);}}
       r.observed26=Some(s);r.stream_sequence26=seq;r.batch_parts27=parts;true
    }).unwrap_or(false)
}
/// Never clear a historical fault because a later watch/HP exists. Used only at the real
/// original 1:31 full accumulator reset. An unexpected pending batch invalidates the boundary.
#[inline(never)]
pub(super) fn reset_boundary27(ctx:&MonsterContext<'_>,w:Watch,prior:receipts::HealthObservation26)->bool{
    let Some(api)=batchabi::get()else{return false};
    let mut n=u32::MAX;if !(api.gaps)(ctx,&w.scope,&mut n)||n!=prior.gaps||ctx.health()!=prior.hp{return false}
    let mut extra=batchabi::Event::default();
    if (api.pop)(ctx,&w.scope,&mut extra){uncertain(ctx,w);return false}
    (api.gaps)(ctx,&w.scope,&mut n)&&n==prior.gaps&&ctx.health()==prior.hp
}
/// Per-actor exact source start/flags; a group has one before/after HP and one scope stamp.
#[inline(never)]
pub(super) fn drain27(ctx:&MonsterContext<'_>,w:Watch,epoch:u64,unknown:bool,baseline:u32){
    let Some(api)=batchabi::get()else{uncertain(ctx,w);return};
    let mut gaps=0;
    if !receipts::retail_owned(ctx)||!(api.gaps)(ctx,&w.scope,&mut gaps){uncertain(ctx,w);return}
    if unknown||gaps!=baseline{
        if !unknown{uncertain(ctx,w)}
        if !uncredited27(ctx,w,api,gaps){uncertain(ctx,w)}return
    }
    #[cfg(feature="source-main")]let source=super::super::opening::damage_pose25(ctx);
    #[cfg(feature="source-main")]let mut span:Option<(u64,u32,u64,u32,u32)>=None;
    for _ in 0..32{
        let mut ev=batchabi::Event::default();
        if !(api.pop)(ctx,&w.scope,&mut ev){break}
        let emitted=with_admitted_controller(ctx,|h,i,t|{
            let r=&mut h.receipts[i];let l=h.live[i].as_mut()?;
            if l.epoch!=epoch||t!=epoch||r.damage_unknown||!r.damage_watch.is_some_and(|s|s.scope==w.scope&&s.batch)||
               r.settled_hp!=Some((ev.before,ev.maximum)){return None}
            let prev=r.last_damage;let last_part=valid27(w,&ev,prev,r.batch_parts27)?;
            if l.rage.flag_2726()==0{
              let next=if ev.count==1{
                // Only this one true contribution sees this one exact native starting HP.
                l.rage.hit(ev.contributions[0].admitted as i16,ev.before,ev.maximum,l.flags,RAGE_THRESHOLD,&RAGE_GAINS)
              }else{
                l.rage.ordinary_batch27(ev.before,ev.hp,ev.maximum,i32::try_from(ev.total).ok()?,l.flags,RAGE_THRESHOLD,&RAGE_GAINS)?
              }; l.rage=next;
            }
            r.last_damage=ev.sequence;r.batch_parts27=last_part;r.settled_hp=Some((ev.hp,ev.maximum));
            Some(prev)
        }).flatten();
        let Some(prev)=emitted else{uncertain(ctx,w);return};
        #[cfg(feature="source-main")]{
           let (first,before)=match span{
              None=>(prev,ev.before),Some((f,h,s,old,m))if s==prev&&old==ev.before&&m==ev.maximum=>(f,h),
              Some(_)=>{uncertain(ctx,w);return}
           };span=Some((first,before,ev.sequence,ev.hp,ev.maximum));
        }
    }
    let hp=ctx.health();
    if hp.0==0||hp.0>hp.1||!(api.gaps)(ctx,&w.scope,&mut gaps)||gaps!=baseline{uncertain(ctx,w);return}
    let verified=with_admitted_controller(ctx,|h,i,t|{
       let r=&mut h.receipts[i];if t!=epoch||r.damage_unknown||!r.damage_watch.is_some_and(|s|s.scope==w.scope&&s.batch)
          || r.settled_hp!=Some(hp){return false}
       r.stream_sequence26=r.last_damage;r.observed26=Some(receipts::HealthObservation26{gaps,sequence:r.last_damage,hp});true
    }).unwrap_or(false);
    if !verified{uncertain(ctx,w);return}
    #[cfg(feature="source-main")]if let Some((first,before,final_seq,after,max))=span{
       if hp==(after,max)&&source.is_some()&&super::super::opening::damage_pose25(ctx)==source{
          // C9C persisted across these real primary HP writes, not across any native
          // threshold/interrupt or unidentified debit. Does not interpret count as hits.
          super::super::opening::carry_ordinary_hit(ctx,epoch,first,final_seq,before,after,max);
       }
    }
}
