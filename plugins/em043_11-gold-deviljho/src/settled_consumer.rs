//! Read-only consumer of the optional runtime MSD1 service. Keep the event
//! ABI byte-identical to the shared SDK; no extra engine hooks or damage calls.
use super::{MonsterContext,OWNER,pending,receipts,source_rage_hit,with_admitted_controller};
#[allow(unused_imports)]mod context {pub use mhgu_sdk::monster::context::MonsterContext;}
#[path="abi/msd1.rs"]mod abi;
#[path="abi/msb1.rs"]mod batchabi;
#[path="settled_batch27.rs"]mod batch;
#[derive(Clone,Copy)]pub(super) struct Watch{scope:abi::Scope,batch:bool}
pub(super) fn forget(w:Option<Watch>){
    let Some(w)=w else{return};
    if w.batch{if let Some(api)=batchabi::get(){(api.forget)(&w.scope);} }
    else if let Some(api)=abi::get(){(api.forget)(&w.scope);}
}
pub(super) fn forget_actor(actor:u32){
    let w=OWNER.with(|(_,v)|{
        let h=v.as_mut()?;let i=h.actors.iter().position(|v|*v==Some(actor))?;
        h.receipts[i].damage_watch.take()
    });forget(w);
}
/// Called only on the original same-actor admission; no mid-hunt rebase.
pub(super) fn birth(ctx:&MonsterContext<'_>)->bool{
    let bundled=batchabi::get();
    let Some(w)=with_admitted_controller(ctx,|h,i,epoch|{
        let a=h.receipts[i].actor?;
        if epoch!=0 || a.address!=ctx.actor_address() || h.receipts[i].damage_watch_attempted{return None;}
        h.receipts[i].damage_watch_attempted=true; h.receipts[i].damage_unknown=true;
        Some(Watch{batch:bundled.is_some(),scope:abi::Scope{actor:a.address,quest:a.quest,generation:a.epoch,
            quest_id:h.plan.quest_id,attempt:h.plan.attempt.get()}})
    }).flatten() else{return false;};
    // Per admitted life choose *one* source. An installed but refusing newer service
    // cannot be bypassed by claiming the same life on the older endpoint.
    let admitted=if let Some(api)=bundled{(api.watch)(ctx,&w.scope)}
      else{abi::get().is_some_and(|api|(api.watch)(ctx,&w.scope))};
    if !admitted{return false}
    let health=ctx.health();
    if health.0==0 || health.0>health.1{forget(Some(w));return false}
    let ok=with_admitted_controller(ctx,|h,i,epoch|{
        if epoch!=0 || h.receipts[i].actor.is_none_or(|a|a.address!=w.scope.actor || a.epoch!=w.scope.generation){return false;}
        let r=&mut h.receipts[i];r.damage_watch=Some(w);r.settled_hp=Some(health);
        r.observed26=Some(receipts::HealthObservation26{gaps:0,sequence:0,hp:health});r.damage_unknown=false;true
    }).unwrap_or(false);
    if !ok{forget(Some(w));}ok
}
fn uncertain(ctx:&MonsterContext<'_>,w:Watch){
    // Unknown rage only invalidates consumers of that field. Do not suspend
    // locomotion, playback, independent meter inputs, normal damage or quests.
    with_admitted_controller(ctx,|h,i,_|{
        if h.receipts[i].damage_watch.is_some_and(|old|old.scope==w.scope){
            h.receipts[i].damage_unknown=true;h.receipts[i].observed26=None;
            // +AA8/+AA2 are not +AA6. An unknown HP transaction never changes
            // the already committed source rage mode on its own.
            #[cfg(feature="source-main")] if let Some(l)=h.live[i].as_mut(){super::opening::clear_native_wait26(&mut l.opening);}
        }
    });
}
/// Revalidate the same watched, living, locally owned instance after a loss of exact credit.
/// The separate observation will only attest an unchanged *subsequent* native stream;
/// it cannot manufacture the missing amount, prior C9C, contact, or a genuine flinch.
#[inline(never)]
fn observe_without_credit26(ctx:&MonsterContext<'_>,w:Watch,api:&abi::Api,first:u32)->bool{
    if first==u32::MAX || !receipts::retail_owned(ctx){return false}
    let health=ctx.health();
    if health.0==0 || health.0>health.1{return false}
    let Some(mut seq)=with_admitted_controller(ctx,|h,i,_|{
        let r=&h.receipts[i];
        (r.damage_watch.is_some_and(|x|x.scope==w.scope)&&r.damage_unknown)
            .then_some(r.stream_sequence26.max(r.last_damage))
    }).flatten()else{return false};
    for _ in 0..32 {
        let mut ev=abi::Event::default();
        if !(api.pop)(ctx,&w.scope,&mut ev){break}
        if ev.scope!=w.scope || ev.sequence<=seq || ev.part>=8 || ev.maximum!=health.1 ||
           ev.hp==0 || ev.hp>ev.maximum{return false}
        seq=ev.sequence;
    }
    let mut now=u32::MAX;
    if !(api.gaps)(ctx,&w.scope,&mut now)||now!=first||ctx.health()!=health{return false}
    with_admitted_controller(ctx,|h,i,_|{
        let r=&mut h.receipts[i];if !r.damage_unknown||!r.damage_watch.is_some_and(|x|x.scope==w.scope){return false}
        let observed=receipts::HealthObservation26{gaps:now,sequence:seq,hp:health};
        #[cfg(feature="source-main")] if r.observed26!=Some(observed){
            // Invalidating rather than inheriting a prior unknown interval is essential:
            // even a later net heal back to the same HP must not revive the old proof.
            if let Some(l)=h.live[i].as_mut(){super::opening::clear_native_wait26(&mut l.opening);}
        }
        r.stream_sequence26=seq;r.observed26=Some(observed);true
    }).unwrap_or(false)
}
/// 1:31/v81 actually clears AA2/AA8/AA6/AA4. Only *then* may a new
/// future debit ledger start at the currently observed real HP and stream
/// position. A past loss is neither unobserved nor distributed across hits.
#[cfg(feature="source-main")]
#[inline(never)]
pub(super) fn after_original_end26(ctx:&MonsterContext<'_>,epoch:u64){
    let a=ctx.current_action();let paid=(a,ctx.action_seed(),ctx.emc_position());
    if crate::native_motion::source_key(a)!=Some((1,31))||!receipts::retail_owned(ctx){return}
    let Some((w,prior))=with_admitted_controller(ctx,|h,i,t|{
        let l=h.live[i]?;let r=&h.receipts[i];
        if l.epoch!=t||t!=epoch||l.paid_action!=Some(paid)||l.rage.flag_2726()!=0||l.rage.pending_exact27()!=Some(false)
            ||!r.damage_unknown{return None}
        Some((r.damage_watch?,r.observed26?))
    }).flatten()else{return};
    if w.batch{
        if !batch::reset_boundary27(ctx,w,prior){return}
    }else{
    let Some(api)=abi::get()else{return};
    let mut seen=u32::MAX;let mut extra=abi::Event::default();
    if prior.gaps==u32::MAX||prior.hp!=ctx.health()||!(api.gaps)(ctx,&w.scope,&mut seen)||seen!=prior.gaps{return}
    // A live non-empty queue is not a safe boundary: do not consume any
    // amount or credit it to the previous or next rage interval.
    if (api.pop)(ctx,&w.scope,&mut extra){uncertain(ctx,w);return}
    if !(api.gaps)(ctx,&w.scope,&mut seen)||seen!=prior.gaps||ctx.health()!=prior.hp{return}}
    with_admitted_controller(ctx,|h,i,t|{
        let Some(l)=h.live[i]else{return};let r=&mut h.receipts[i];
        if t!=epoch||l.epoch!=t||l.paid_action!=Some(paid)||r.observed26!=Some(prior)||
            !r.damage_watch.is_some_and(|v|v.scope==w.scope)||!r.damage_unknown{return}
        r.settled_base_gaps26=prior.gaps;r.last_damage=prior.sequence;r.settled_hp=Some(prior.hp);
        r.damage_unknown=false;
    });
}
/// Drain before advancing the monster clock; the corresponding source state
/// and actual owner's flags still refer to the previous combat interval.
pub(super) fn drain(ctx:&MonsterContext<'_>){
    let Some((w,epoch,actor,unknown,baseline))=with_admitted_controller(ctx,|h,i,clock|{
        let live=h.live[i]?;let r=&h.receipts[i];
        if live.epoch!=clock{return None;}
        Some((r.damage_watch?,clock,r.actor?,r.damage_unknown,r.settled_base_gaps26))
    }).flatten() else{return;};
    if w.batch{batch::drain27(ctx,w,epoch,unknown,baseline);return}
    let Some(api)=abi::get() else{uncertain(ctx,w);return;};
    let mut gaps=0;
    if !receipts::retail_owned(ctx) || !(api.gaps)(ctx,&w.scope,&mut gaps) {uncertain(ctx,w);return;}
    if unknown || gaps!=baseline {
        if !unknown {uncertain(ctx,w)}
        if !observe_without_credit26(ctx,w,api,gaps){uncertain(ctx,w)}
        return
    }
    // Documented MSD1 queue window is 32. Global sequence is not a
    // per-actor contiguous index. Explicit provider gaps above are authoritative.
    #[cfg(feature="source-main")] let scope=super::opening::damage_pose25(ctx);
    #[cfg(feature="source-main")] let mut span:Option<(u64,u32,u64,u32,u32)>=None;
    for _ in 0..32 {
        let mut ev=abi::Event::default();
        if !(api.pop)(ctx,&w.scope,&mut ev){break;}
        if ev.scope!=w.scope || ev.sequence==0 || ev.part>=8 || ev.admitted<=0 || ev.applied!=ev.admitted ||
           ev.hp==0 || ev.maximum==0 || ev.hp>ev.maximum || i16::try_from(ev.admitted).is_err(){
            uncertain(ctx,w);return;
        }
        let Some(was)=ev.hp.checked_add(ev.applied as u32).filter(|hp|*hp<=ev.maximum) else{uncertain(ctx,w);return;};
        // The positive, attributed primary amount goes to the source rage
        // accumulator before the source battle routine commits final HP.
        // A genuine crossing therefore uses its pre-hit band, not the lower one.
        let state=with_admitted_controller(ctx,|h,i,now|{
            if epoch!=now || h.receipts[i].last_damage>=ev.sequence || h.receipts[i].actor!=Some(actor) || h.receipts[i].settled_hp!=Some((was,ev.maximum)){return None;}
            Some((h.live[i]?.rage.flag_2726()!=0,h.receipts[i].last_damage))
        }).flatten();
        let Some((active,prior))=state else{uncertain(ctx,w);return;};
        match active{
            true=> { // 8168A67C ordinary damage skips 81699828 while active.
                with_admitted_controller(ctx,|h,i,_|h.receipts[i].last_damage=ev.sequence);
            }
            false=>{
                let hit=pending::Damage{actor,settlement:ev.sequence,signed_input:ev.admitted,hp:ev.hp,maximum:ev.maximum};
                if !source_rage_hit(ctx,epoch,ev.sequence,hit,was){uncertain(ctx,w);return;}
            }
        }
        with_admitted_controller(ctx,|h,i,now|{if now==epoch && h.receipts[i].damage_watch.is_some_and(|v|v.scope==w.scope){h.receipts[i].settled_hp=Some((ev.hp,ev.maximum));}});
        // MSD1 already excludes a merged native HP transaction: this is a chain of
        // independently attributed GU transactions, never an apportionment of a total.
        // Apply each one's original band/amount above. Only the wait ledger moves once.
        #[cfg(feature="source-main")] {
            let (first,first_hp)=match span{
                None=>(prior,was),
                Some((f,fh,last,old_hp,m))if last==prior&&was==old_hp&&m==ev.maximum=>(f,fh),
                Some(_)=>{uncertain(ctx,w);return;}
            };
            span=Some((first,first_hp,ev.sequence,ev.hp,ev.maximum));
        }
    }
    #[cfg(feature="source-main")] if let Some((prior,was,last,hp,max))=span{
        if !(api.gaps)(ctx,&w.scope,&mut gaps)||gaps!=baseline{uncertain(ctx,w);return}
        if scope.is_some()&&super::opening::damage_pose25(ctx)==scope&&ctx.health()==(hp,max){
            super::opening::carry_ordinary_hit(ctx,epoch,prior,last,was,hp,max);
        }
    }
    // An HP difference without an attributed event is not damage credit and not a safe HP baseline.
    // In particular an otherwise quiet drain cannot confirm the previous C9C fence after a heal.
    let hp=ctx.health();
    if !(api.gaps)(ctx,&w.scope,&mut gaps)||gaps!=baseline||hp.0==0||hp.0>hp.1{uncertain(ctx,w);return}
    let exact=with_admitted_controller(ctx,|h,i,_|{
        let r=&mut h.receipts[i];
        if r.damage_unknown||!r.damage_watch.is_some_and(|x|x.scope==w.scope)||r.settled_hp!=Some(hp){return false}
        r.stream_sequence26=r.last_damage;r.observed26=Some(receipts::HealthObservation26{gaps,sequence:r.last_damage,hp});true
    }).unwrap_or(false);
    if !exact{uncertain(ctx,w)}
}

#[cfg(feature="source-main")]
pub(super) fn prepare_adopt48(c:&MonsterContext<'_>,a:super::pending::Instance,quest_id:u32,attempt:u64)->Option<Watch>{
 if !c.locally_owned()||c.health().0==0||a.address!=c.actor_address(){return None}
 let bundled=batchabi::get();let w=Watch{batch:bundled.is_some(),scope:abi::Scope{actor:a.address,quest:a.quest,generation:a.epoch,quest_id,attempt}};
 let accepted=if let Some(api)=bundled{(api.watch)(c,&w.scope)}else{abi::get().is_some_and(|api|(api.watch)(c,&w.scope))};accepted.then_some(w)
}
