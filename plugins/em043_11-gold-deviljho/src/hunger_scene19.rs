//! Scope for relative original clock samples. No new hook and no clock zero is synthesized.
//! GU 1.4 3DA8FC -> 3F8080: increment sScene+0x44 once per unpaused scene iteration.
//! Scene modes, paused/frozen simulation and two independent actors are never conflated.
use super::*;
use crate::source_meter::WorldFrame;
use core::sync::atomic::{AtomicU32,Ordering};
static BASE:AtomicU32=AtomicU32::new(0);
#[inline(always)] unsafe fn w(base:u32,offset:u32)->u32{
    unsafe{((base+offset) as *const u32).read_volatile()}
}
#[inline(always)] unsafe fn b(base:u32,offset:u32)->u8{
    unsafe{((base+offset) as *const u8).read_volatile()}
}
/// Called only after the registered host's successful GU SDK startup.
#[inline(never)]
pub fn bind_low_world_clock(base:u32){
    if base==0||!mhgu_sdk::service::on_game_thread(){return}
    let ok=unsafe{w(base,0x3f8088)==0xe5d4007b && w(base,0x3f808c)==0xe3500000
       && w(base,0x3f80d4)==0xe5940044 && w(base,0x3f80d8)==0xe2800001 && w(base,0x3f80dc)==0xe5840044};
    if ok {BASE.store(base,Ordering::Release);}
}
/// Called on every **native monster simulation** update, not only on each 30 Hz source prelude.
/// Returns no sample outside an actually observed all-Gold roster. This excludes the separate
/// original species 93/121/149 scene-clock reset callbacks; no inference from elapsed wall time.
#[inline(never)]
pub(super) fn observe(c:&MonsterContext<'_>){
    let Some((id,attempt,roster,actors,i,count,removed))=with_controller(c,|h,i,_|{
        let (ids,actors,removed)=peer_absent::observed_pair58(h,i);(h.source_meter[i]?.mode8.is_some()).then_some((h.plan.quest_id,h.plan.attempt,ids,actors,i,h.plan.native_count,removed))
    }).flatten()else{return};
    let get=||{
        let base=BASE.load(Ordering::Acquire);
        if base==0||!mhgu_sdk::service::on_game_thread()||!c.locally_owned()||!c.in_active_area(){return None}
        if !matches!((id,count),(crate::short_lane_trial::SOLO_QUEST,1)|(crate::short_lane_trial::PAIR_TRIAL_QUEST,2))
           || i>=count||roster[i]!=Some(c.spawn())||actors[i]!=Some(c.actor_address()){return None}
        let Scene::Quest(q)=Scene::current()? else{return None};
        if q.number()!=id{return None}
        let mut seen=0u8;
        for m in q.monsters(){
            let s=m.spawn();if s.kind!=GOLD{return None}
            let n=roster[..count].iter().position(|k|*k==Some(s))?;
            if seen&(1u8<<n)!=0||n==i&&!m.locally_owned(){return None}seen|=1u8<<n;
        }
        if seen!=(1u8<<count)-1 {
            // Confirm same real dual roster even though Scene filters all HP0.
            // Neither the still-registered corpse nor its confirmed removal
            // can introduce another species' original global-clock writers.
            if count!=2||seen!=(1u8<<i){return None}
            let known=if removed[1-i].is_some(){peer_absent::only_live_member(c,attempt,i,roster,actors,removed)}else{
                peer_absent::classify_live_roster(c,base,roster,actors,i).is_some()};
            if !known{return None}
        }
        let (scene,system,owner)=unsafe{(w(base,0x188ca48),w(base,0x2126764),w(base,0x188ad90))};
        if scene==0||system==0||owner==0{return None}
        let area=c.character().area();let dt=c.character().scene_frames();
        if dt!=1. && dt!=2.{return None}
        // Keep only native unpaused quest simulation: current source tick rate equals the GU
        // global unscaled simulation step. No overall FPS or render counters are consumed.
        let (serial,step)=unsafe{
            if b(scene,123)!=0||b(scene,73)!=area||!matches!(w(scene,28),5|6|8)
              || w(owner,76)!=1||b(owner,80)!=2||b(owner,85)!=0
              || f32::from_bits(w(system,104))!=dt {return None}
            (w(scene,68),dt as u8)
        };
        Some(WorldFrame{scene,owner,attempt:attempt.get(),area,serial,step})
    };
    let sample=get();
    with_controller(c,|h,n,_|{if n==i&&h.plan.attempt==attempt&&let Some(r)=h.source_meter[i].as_mut()
       &&let Some(s)=r.mode8.as_mut(){s.note_scene(sample);}});
}
