//! Optional per-move HUD producer. A separate diagnostic NRO subscribes.
//! Combat never reads or branches on any diagnostic outcome.
use crate::{ai,debug_api::*,with_state};
use mhgu_sdk::{monster::context::MonsterContext,service,sync::Shared};

#[derive(Clone,Copy)]
struct Request { actor:u32, source:u32, raw:u32, mac:u32, pc:u32 }
impl Request{ const EMPTY: Self=Self{actor:0,source:NONE,raw:NONE,mac:NONE,pc:NONE}; }
struct Host { api:Option<&'static Api>, request:Request, snap:Snapshot, checked_actor:u32, selected_pending:bool }
static HOST:Shared<Host>=Shared::new(Host{api:None,request:Request::EMPTY,snap:Snapshot::EMPTY,checked_actor:0,selected_pending:false});
fn key(group:u8,slot:u8)->u32{(u32::from(group)<<8)|u32::from(slot)}
fn emit(api: &'static Api,snap:Snapshot){unsafe{(api.receive)(&snap);}}
fn api_for(ctx:&MonsterContext<'_>)->Option<&'static Api>{
    let actor=ctx.actor_address();
    let (checked,res)=HOST.with(|h|(h.checked_actor==actor,h.api));
    if checked {return res;}
    if !service::on_game_thread(){return None;}
    // All mod entrypoints are initialized before this actor spawns.
    let api=unsafe{service::find::<Api>(NAME,MAGIC)};
    HOST.with(|h|{h.checked_actor=actor;h.api=api;h.snap=Snapshot::EMPTY;h.request=Request::EMPTY;h.selected_pending=false;});
    api
}
pub fn selected(ctx:&MonsterContext<'_>,raw_group:u8,raw_slot:u8,source:ai::SourceAction,mac:u8,op_pc:u16){
    if api_for(ctx).is_none(){return;}
    HOST.with(|h|{h.request=Request{actor:ctx.actor_address(),source:key(source.group,source.slot),raw:key(raw_group,raw_slot),mac:u32::from(mac),pc:u32::from(op_pc)};h.selected_pending=true;});
}
pub fn direct_request(ctx:&MonsterContext<'_>,source:ai::SourceAction){
    if api_for(ctx).is_none(){return;}
    let source=key(source.group,source.slot);
    let actor=ctx.actor_address();
    HOST.with(|h|{if !h.selected_pending||h.request.actor!=actor||h.request.source!=source{
        // Native recovery/charge followups may have no SELECT macro.
        h.request=Request{actor,source,raw:source,mac:NONE,pc:NONE};
    }h.selected_pending=false;});
}
pub fn admit(ctx:&MonsterContext<'_>,segment:usize,step:crate::playback::Step,sample:f32){
    let Some(api)=api_for(ctx)else{return;};
    if !crate::battle_visible(ctx){return;}
    let action=ctx.current_action();
    let (phase,source)=with_state(ctx,|s|(s.phase,s.source));
    let source=source.map_or(NONE,|s|key(s.group,s.slot));
    let actor=ctx.actor_address();
    let snap=HOST.with(|h|{
        let r=h.request;
        let matched=r.actor==actor&&source!=NONE&&r.source==source;
        // Same source, distinct macro/PC are retained for every admitted
        // segment. This record is NOT a GU wrapper slot (129/130).
        let s=Snapshot{actor,phase:u32::from(phase),source,raw_source:if matched{r.raw}else{source},
            macro_id:if matched{r.mac}else{NONE},pc:if matched{r.pc}else{NONE},
            action:key(action.group,action.slot),segment:segment as u32,expected:u32::from(step.clip),
            actual:u32::from(ctx.character().packed_motion()&0xff),start:step.start,
            handoff:step.handoff,sample,flags:ADMITTED};
        h.snap=s;s
    });
    emit(api,snap);
    // One line per confirmed clip only; no frame spam. Anchors screen labels
    // to the user's contemporaneous diagnostic log.
    forge::log::prelude::info!("23605 HUD admitted source={:04x} macro={} pc={} phase={} GU={:04x} segment={} M{} frame={}",snap.source,snap.macro_id,snap.pc,snap.phase,snap.action,snap.segment,snap.actual,snap.sample);
}
pub fn observe(ctx:&MonsterContext<'_>){
    let Some(api)=api_for(ctx)else{return;};
    let actor=ctx.actor_address();
    let action=ctx.current_action();
    let action_key=key(action.group,action.slot);
    let (phase,source)=with_state(ctx,|s|(s.phase,s.source));
    let source=source.map_or(NONE,|s|key(s.group,s.slot));
    let native=ctx.character();
    let actual=u32::from(native.packed_motion()&0xff);
    let frame=native.motion_frame().frame;
    let (snap,change)=HOST.with(|h|{
        let prior=h.snap;
        let mut s=prior;
        if !crate::battle_visible(ctx){
            s=Snapshot::EMPTY;
        }else if action.group==10||action.group==11 {
            // Native reaction/death animation actually read from engine.
            s=Snapshot{actor,phase:u32::from(phase),action:action_key,expected:actual,actual,sample:frame,flags:NATIVE,..Snapshot::EMPTY};
        }else if s.actor==actor&&s.flags&ADMITTED!=0&&s.expected!=u32::from(crate::routes::IDLE_CLIP)&&actual==u32::from(crate::routes::IDLE_CLIP)&&s.action!=action_key{
            // A wrapper-to-idle transition can occur outside the clip owner.
            // Preserve the last real receipt for this single observed edge;
            // do not claim this ordinary or premature idle is itself a bug.
            s.action=action_key;s.actual=actual;s.sample=frame;
        }else if s.actor!=actor||s.action!=action_key||s.source!=source||s.flags&ADMITTED==0{
            // Await a new receipt: do not label the requested attack as played.
            s=Snapshot{actor,phase:u32::from(phase),source,action:action_key,actual,sample:frame,flags:WAIT,..Snapshot::EMPTY};
        }else{
            s.sample=frame;s.actual=actual;
        }
        let mismatch=|s:Snapshot|s.flags&ADMITTED!=0&&s.actual!=s.expected;
        let change=if mismatch(s)&&(!mismatch(prior)||s.actual!=prior.actual){1}
            else if mismatch(prior)&&!mismatch(s){2}else{0};
        h.snap=s;(s,change)
    });
    if change!=0{
        forge::log::prelude::info!("23605 HUD {} source={:04x} macro={} pc={} phase={} GU={:04x} expected=M{} actual=M{} frame={}",
            if change==1{"mismatch"}else{"mismatch-resolved"},snap.source,snap.macro_id,snap.pc,snap.phase,snap.action,snap.expected,snap.actual,snap.sample);
    }
    emit(api,snap);
}
pub fn clear(actor:u32){
    let api=HOST.with(|h|if h.checked_actor==actor{
        h.checked_actor=0;h.request=Request::EMPTY;h.snap=Snapshot::EMPTY;h.selected_pending=false;h.api
    }else{None});
    if let Some(api)=api{emit(api,Snapshot::EMPTY);}
}
