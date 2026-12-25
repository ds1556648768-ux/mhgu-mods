//! st343 propeller source events. This module never writes stage memory.
use mhgu_sdk::{monster::context::MonsterContext,sync::Shared};
#[derive(Clone,Copy,PartialEq,Eq)]
pub(super) struct Request {
 pub actor:u32,pub lease:u32,pub scene:u32,pub descriptor:u32,
 pub serial:u32,pub event:u8,
}
#[derive(Clone,Copy)]
struct Clock { active:Option<Request>, source_left:f32, room_live:bool }
const EMPTY:Clock=Clock{active:None,source_left:0.,room_live:false};
static STATE:Shared<Clock>=Shared::new(EMPTY);

/// Only from the accepted, actual M81:F192 or M146:F360 crossing.
/// The caller marks the action event consumed before entering here.
pub(super) fn from_ground_marker(ctx:&MonsterContext<'_>,lease:u32,clip:u16){
 if !matches!(clip,81|146) || ctx.character().packed_motion()!=clip ||
    !crate::deck_ground::scope(ctx,lease){return}
 let actor=ctx.actor_address();
 let Some((_,id,scene,descriptor,..))=crate::native::source_identity(actor)else{return};
 if id!=lease{return}
 let out=STATE.with(|s|{
   let serial=s.active.filter(|r|(r.actor,r.lease,r.scene,r.descriptor)==(actor,lease,scene,descriptor))
       .map_or(1,|r|r.serial.wrapping_add(1).max(1));
   let out=Request{actor,lease,scene,descriptor,serial,event:8};
   *s=Clock{active:Some(out),source_left:60.,room_live:true};
   out
 });
 log(out);
 drive(actor,lease);
}

/// Original 10D1C612 decreases once at the start of each live actor update.
/// Match the existing FZ/GU scene delta translation, 30 vs 60 logic Hz.
/// Motion speed, current action, and presence of a target do not enter it.
pub(super) fn on_actor_tick(actor:u32,lease:u32,scene_frames:f32){
 if !scene_frames.is_finite()||scene_frames<=0.{return}
 let current_deck=crate::formal_deck::actual_hunt(Some(crate::formal_deck::DECK));
 let expired=STATE.with(|s|{
    let mut req=s.active?;
    if (req.actor,req.lease)!=(actor,lease)||req.event!=8{return None}
    s.source_left=(s.source_left-scene_frames*0.5).max(0.);
    if s.source_left>0.{return None}
    req.serial=req.serial.wrapping_add(1).max(1);
    req.event=9;s.active=Some(req);s.room_live=current_deck;Some(req)
 });
 if let Some(out)=expired{log(out)}
 drive(actor,lease);
}

pub(super) fn retire(actor:u32,lease:u32){
 STATE.with(|s|if s.active.is_some_and(|r|(r.actor,r.lease)==(actor,lease)){*s=EMPTY});
}

/// Only the matching live st343 SDL owner should consume this. Each serial
/// is stable; do not restart the track every scene frame.
pub(super) fn request(actor:u32,lease:u32)->Option<Request>{
 let (_,id,scene,descriptor,..)=crate::native::source_identity(actor)?;
 if id!=lease{return None}
 STATE.with(|s|if s.room_live{s.active.filter(|r|(r.actor,r.lease,r.scene,r.descriptor)==(actor,lease,scene,descriptor))}else{None})
}
fn log(r:Request){
 forge::log::prelude::info!("T156 st343 propeller source event={} actor={} lease={} serial={}",r.event,r.actor,r.lease,r.serial);
}

// The source action callback publishes event 8 immediately; the live actor
// clock publishes 9 independently. Retry only a not-yet accepted genuine event.
pub(super) fn observe_room(area:u8){
 if area!=crate::formal_deck::DECK{STATE.with(|s|s.room_live=false);}
}
fn drive(actor:u32,lease:u32){
 if !crate::formal_deck::actual_hunt(Some(crate::formal_deck::DECK)){STATE.with(|s|s.room_live=false);return}
 let Some(req)=request(actor,lease)else{return};
 let Some(scope)=crate::private_host::ambient_session()else{return};
 if (req.scene,req.descriptor)!=(scope.0,scope.1){return}
 if matches!(req.event,8|9){
   let _=crate::deck_propeller_rate::apply(scope,(actor,lease),req.serial,req.event==8);
 }
}

pub(super) fn checkpoint_idle()->bool{STATE.with(|s|s.source_left==0.)}
