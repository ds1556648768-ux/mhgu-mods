//! Original em155 vslot160 (81B4E8C6), after the EMC has really selected 3:10.
//! GU action identity, native clip acknowledgement and source clock are separate.
//! No HP, capture qualification or control result is derived from visible M50.
use super::{MonsterContext,ActionId,receipts,with_controller};
const ROUTE:(u8,u8)=(3,10);
const LEAD:u16=53;
const EATING:u16=50;
const ADVANCES:u64=60; // 81B4E90C loads #60 into actor+8 on the issued M53.
#[derive(Clone,Copy)]
enum Phase {
    Enter, Lead{start:u64,acked:bool}, AwaitEating, Eating{retained:i16},
    Exit{left:i16}, ExitTimeout, ReleaseAck, ReleasePlay, Recover,
}
#[derive(Clone,Copy)]
pub(super) struct FeedClock {edge:(ActionId,u16),last:u64,observed:Option<u64>,bite:Option<(u64,crate::target_action::TargetHunter)>,phase:Phase}

fn play(ctx:&mut MonsterContext<'_>,route:(u8,u8),clip:u16)->Option<()> {
    let &(_,_,seq)=crate::species::ROUTES.iter().find(|r|r.0==ctx.current_action().slot && r.1==route)?;
    if !match route {ROUTE=>seq==[LEAD,EATING],(3,11)=>seq==[51],(3,12)=>seq==[140],_=>false} {return None;}
    let &(_,_,first,incoming,_)=crate::species::STARTS.iter().find(|r|r.0==route && r.1==clip)?;
    ctx.play_clip_blended(crate::species::motion(clip),first,f32::from(incoming));
    Some(())
}
fn acknowledged(ctx:&MonsterContext<'_>,clip:u16)->bool {
    let c=ctx.character(); c.packed_motion()==crate::species::motion(clip)
        && c.motion_sample().is_finite() && c.motion_sample()>=0.
}
/// One consumer, including the direct native adapter. Unrelated actions and
/// source-clock gaps can never replay this animation or advance the target table.
pub(super) fn update(ctx:&mut MonsterContext<'_>)->bool{
    let action=ctx.current_action();
    let Some(route @ (3,10..=12))=crate::native_motion::source_key(action) else {return false;};
    let release=if route==(3,11) {51} else {140};
    if !receipts::retail_owned(ctx) {return true;}
    let edge=(action,ctx.action_seed());
    let Some((mut state,epoch))=with_controller(ctx,|h,i,epoch|{
        let live=h.live[i]?; if live.epoch!=epoch || h.receipts[i].actor.is_none() {return None;}
        let d=&mut h.targets[i];
        if let Some(st)=d.feed.take(){
            if st.edge==edge && st.last==epoch {d.feed=Some(st); return None;}
            if st.edge!=edge || st.last.checked_add(1)!=Some(epoch) {return None;}
            return Some((st,epoch));
        }
        if !d.take_entry(action,epoch) {return None;}
        Some((FeedClock{edge,last:epoch,observed:None,bite:None,phase:Phase::Enter},epoch))
    }).flatten() else {return true};
    let next=(|| match state.phase {
        Phase::Enter=>{
            // On-entry effects do not change target, damage or GU controller.
            if !ctx.take_action_entry() {return None;}
            if route!=ROUTE {
                play(ctx,route,release)?;
                return Some(if acknowledged(ctx,release) {Phase::ReleasePlay} else {Phase::ReleaseAck});
            }
            play(ctx,route,LEAD)?;
            Some(Phase::Lead{start:epoch,acked:acknowledged(ctx,LEAD)})
        }
        Phase::Lead{start,acked}=>{
            let current=acknowledged(ctx,LEAD);
            if acked && !current {return None;} // interrupted or replaced
            let elapsed=epoch.checked_sub(start)?;
            if elapsed<ADVANCES {return Some(Phase::Lead{start,acked:acked||current});}
            if elapsed!=ADVANCES || !current {return None;}
            play(ctx,route,EATING)?;
            Some(if acknowledged(ctx,EATING){Phase::Eating{retained:0}}else{Phase::AwaitEating})
        }
        Phase::AwaitEating=>Some(if acknowledged(ctx,EATING){Phase::Eating{retained:0}}else{Phase::AwaitEating}),
        // The +520 target and source flags, not bare animation, own the
        // damage/qualification or the native 3:11 recovery.
        Phase::Eating{retained}=>acknowledged(ctx,EATING).then_some(Phase::Eating{retained}),
        Phase::Exit{left}=>{
            // Phase 3 (81B4E9xx) decrements, changes phase at <=0, then
            // still attempts mode 4 on that *same* tick if the fence is set.
            let next=left.saturating_sub(1);
            let next=if next<=0 {Phase::ExitTimeout} else {Phase::Exit{left:next}};
            if super::target_host::feed_end(ctx,true)==Some(true) &&
               super::target_host::branch_request(ctx,(3,11,4)).is_some() {return None;}
            Some(next)
        }
        Phase::ExitTimeout=>{
            if super::target_host::feed_end(ctx,false)==Some(true) &&
               super::target_host::branch_request(ctx,(3,11,0)).is_some() {None}
            else {Some(Phase::ExitTimeout)}
        }
        Phase::ReleaseAck=>Some(if acknowledged(ctx,release){Phase::ReleasePlay}else{Phase::ReleaseAck}),
        Phase::ReleasePlay=>{
            if !acknowledged(ctx,release){return None;}
            if super::target_host::feed_end(ctx,false)!=Some(true){return Some(Phase::ReleasePlay);}
            // v161 preserves target bit4/tables when +520/524 clear. v162
            // additionally clears bit4 and publishes v693. No forced GU release.
            with_controller(ctx,|h,i,_|{
                h.targets[i].clear_lock();
                if route==(3,11) {h.tables[i].establish_target(None);}
                else {h.tables[i].clear_target_and_publish(false);}
            });
            Some(if super::target_host::recover_feed(ctx)==Some(true){return None}else{Phase::Recover})
        }
        Phase::Recover=>if super::target_host::recover_feed(ctx)==Some(true){None}else{Some(Phase::Recover)},
    })();
    if let Some(phase)=next && (ctx.current_action(),ctx.action_seed())==edge {
        state.last=epoch;state.phase=phase;
        with_controller(ctx,|h,i,now|{if now==epoch{h.targets[i].feed=Some(state);}});
    }
    true
}
pub(super) fn eating(ctx:&MonsterContext<'_>,epoch:u64)->bool {
    let edge=(ctx.current_action(),ctx.action_seed());
    if !acknowledged(ctx,EATING){return false;}
    with_controller(ctx,|h,i,now|now==epoch && h.targets[i].feed.is_some_and(|s|
        s.edge==edge && (s.last==now || s.last.checked_add(1)==Some(now)) && matches!(s.phase,Phase::Eating{..}))).unwrap_or(false)
}

/// Only an actual source equivalent may provide v160 +520/+52A's status.
/// No GU camera lock, contact mark, or animation on its own is sufficient.
#[derive(Clone,Copy)]
pub enum Gate {
    NoTarget,
    InCooldown,
    Invalid,
    MissingQualification,
    Qualified {token:u16,crossed:Option<i16>},
}
pub struct TargetObservation {
    pub actor:super::pending::Instance,pub epoch:u64,
    pub target:Option<crate::target_action::TargetHunter>,pub gate:Gate,
}
pub fn observe(ctx:&MonsterContext<'_>,obs:TargetObservation)->bool {
    if !receipts::retail_owned(ctx) || !eating(ctx,obs.epoch) {return false;}
    let edge=(ctx.current_action(),ctx.action_seed());
    // Invalid/null targets can be genuine release conditions; only a
    // qualified human target is required to still own a live FHL instance.
    if matches!(obs.gate,Gate::Qualified{..}) &&
       !obs.target.is_some_and(|v|receipts::registered_life(ctx,v).is_some()) {return false;}
    with_controller(ctx,|h,i,epoch|{
        if epoch!=obs.epoch || h.receipts[i].actor!=Some(obs.actor) ||
           (!h.tables[i].target_observed()||h.tables[i].selected_target()!=obs.target.map(|v|v.address)){return false;}
        let Some(s)=h.targets[i].feed.as_mut() else {return false};
        if s.edge!=edge || s.observed.is_some_and(|old|old>=epoch) {return false;}
        let Phase::Eating{retained}=s.phase else{return false};
        let stage=match obs.gate {
            Gate::NoTarget if obs.target.is_none()=>Phase::Exit{left:retained},
            Gate::Invalid|Gate::MissingQualification if obs.target.is_some()=>Phase::Exit{left:retained},
            Gate::InCooldown if obs.target.is_some()=>Phase::Eating{retained:600},
            Gate::Qualified{token,crossed}=>{
                let Some(who)=obs.target else{return false};
                if crossed.is_some_and(|v|v!=crate::pair_inputs::host_readback::TARGET_CROSSING){return false;}
                let Some(end)=h.tables[i].target_phase_two(who.address,155,token,crossed.is_some(),epoch,
                    crate::pair_inputs::host_readback::TARGET_PHASE_LIMIT) else {return false};
                if token==1050 && crossed==Some(crate::pair_inputs::host_readback::TARGET_CROSSING){s.bite=Some((epoch,who));}
                if end{Phase::Exit{left:600}}else{Phase::Eating{retained:600}}
            }
            _=>return false,
        };
        s.phase=stage;s.observed=Some(epoch);true
    }).unwrap_or(false)
}

/// Called under the same one-actor owner lock as the actual feeding commit.
/// The qualifying final crossing can change Eating -> Exit before damage is
/// reported. Consume that crossing once; phase alone is neither necessary
/// nor sufficient evidence. No cross-epoch catch-up or post-roll damage.
pub(super) fn take_bite(s:Option<&mut FeedClock>,epoch:u64,target:crate::target_action::TargetHunter)->bool {
    let Some(s)=s else{return false};
    if s.bite!=Some((epoch,target)) {return false;}
    s.bite=None; true
}
