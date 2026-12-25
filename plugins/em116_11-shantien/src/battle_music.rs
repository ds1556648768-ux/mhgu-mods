//! Four battle loops and two zero-loop scene cues, scheduled by BBG1.
use mhgu_sdk::{monster::{MonsterKind,context::MonsterContext},sound::bgm};
use crate::{final_live,handoff,native,phase,rd};

const BANK:&core::ffi::CStr=cr"sound\bgm\em\bgm_em116_11";
// Retain the STQR on the game thread before BBG1's first synchronous lookup.
// BBG1 remains the sole writer of the battle bank and owns playback.
use core::sync::atomic::{AtomicU32,Ordering};
static STREAM:AtomicU32=AtomicU32::new(0);
fn preload(){
 if STREAM.load(Ordering::Acquire)!=0{return}
 unsafe{
   let base=forge::mem::text_addr();
   let manager=rd::<u32>(base+0x2126a64);
   if manager==0{return}
   let table=rd::<u32>(manager);
   if table==0{return}
   let load:unsafe extern "C" fn(u32,u32,*const core::ffi::c_char,u32)->u32=
       core::mem::transmute(rd::<u32>(table+48));
   let resource=load(manager,base+0x2125d40,BANK.as_ptr(),2);
   STREAM.store(resource,Ordering::Release);
 }
}
fn has_track(cue:u32)->bool{
 let resource=STREAM.load(Ordering::Acquire);
 if resource==0||cue==bgm::NO_OVERRIDE{return false}
 unsafe{
   if AtomicU32::from_ptr((resource+80)as *mut u32).load(Ordering::Acquire)&0x51!=1{return false}
   let find:unsafe extern "C" fn(u32,u32)->u32=core::mem::transmute(crate::runtime::entry(0xb6d72c));
   find(resource,cue)!=0
 }
}
pub(super) fn prepare(kind:u16){
 let ok=bgm::register(MonsterKind::new(kind),BANK,select);
 if ok{preload();}
 forge::log::prelude::info!("T156 BBG1 registered={} preload={}",ok,STREAM.load(Ordering::Acquire)!=0);
}
extern "C" fn select(set_id:u16)->u32{
 static LAST:mhgu_sdk::sync::Shared<Option<(u32,bool)>>=mhgu_sdk::sync::Shared::new(None);
 let cue=route(set_id).map_or(bgm::NO_OVERRIDE,u32::from);
 let ready=has_track(cue);
 if LAST.with(|last|last.replace((cue,ready)))!=Some((cue,ready)){
   forge::log::prelude::info!("T156 BBG1 set={} cue={} track_ready={}",set_id,cue,ready);
 }
 cue
}
fn route(set_id:u16)->Option<u16>{
 #[cfg(feature="formal-original-deck")]
 if !native::has_attached_actor(){
   // The scheduler may ask before the pilot has accepted this spawn.
   use mhgu_sdk::scene::Scene;
   let Scene::Quest(q)=Scene::current()? else{return None};
   if crate::formal_deck::quest_level(q.number()).is_none()||q.map_id()!=crate::formal_deck::MAP||
      q.is_night()||q.area()!=crate::formal_deck::DECK||set_id==u16::MAX||native::solo().is_none(){return None}
   return q.displayed_monsters().any(|m|m.spawn().kind==crate::private_host::KIND&&
      m.spawn().set_id==set_id&&m.area()==1&&m.health().0>0).then_some(532)
 }
 let (actor,lease,room)=native::bgm_actor(set_id)?;
 let ctx=unsafe{MonsterContext::from_raw(actor)}?;
 if !ctx.locally_owned()||!ctx.in_active_area()||ctx.roster_slot().is_none()||
     ctx.health().0==0||ctx.current_action().group==11{return None}
 let status=unsafe{rd::<u32>(actor+0x1428)};
 if status==0{return None}
 let stage=native::source_phase(actor,lease,status)?;
 // Only the actual cinematic clips own the short, non-looping waves.
 // M57 is the post-takeoff flight and uses the new battle loop.
 if room==1&&stage==1&&phase::running(actor,lease)&&ctx.character().packed_motion()==158{return Some(533)}
 if room==1&&stage==3&&final_live::running(actor,lease)&&ctx.character().packed_motion()==160{return Some(536)}
 let final_commit=if room==2{
    handoff::owned_audit_scope(actor).is_some_and(|l|l.phase==3&&l.lease==lease)
 }else{false};
 use crate::ds_sdk::performance::{Loop,select_loop};
 select_loop(&[
   Loop{room:1,phase:0,committed_only:false,cue:532},
   Loop{room:1,phase:1,committed_only:false,cue:534},
   Loop{room:1,phase:2,committed_only:false,cue:535},
   Loop{room:2,phase:3,committed_only:true,cue:537}
 ],room,stage,final_commit,false)
}
