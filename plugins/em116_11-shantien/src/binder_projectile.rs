//! Render the actual original NSO585 mesh5, independent of binder hit settlement.
//! The native GU type5 carrier does not simulate a second projectile.
use super::Shot;
use core::sync::atomic::{AtomicBool,Ordering::{Acquire,Release}};
use mhgu_sdk::{archive,particle::{Anchor,Bank},sync::Shared};
use crate::ds_sdk::media::Units;
static BANK:Bank=Bank::new(cr"effect\shantien_binder_projectile\particles", &[0,0,1,0]);
static BOUND:AtomicBool=AtomicBool::new(false);
static LOADED:AtomicBool=AtomicBool::new(false);
struct Visual{serial:u32,unit:Option<Units>,last_attempt:u32}
impl Visual{const EMPTY:Self=Self{serial:0,unit:None,last_attempt:u32::MAX};}
struct State{actor:u32,lease:u32,slots:[Visual;3]}
static VIS:Shared<State>=Shared::new(State{actor:0,lease:0,slots:[const{Visual::EMPTY};3]});
fn clear(s:&mut State){s.slots=[const{Visual::EMPTY};3];s.actor=0;s.lease=0;}
pub(super) fn retire(lease:u32){VIS.with(|s|if s.lease==lease{clear(s)});}
fn angles(v:[f32;3])->Option<[u16;3]>{
 if !v.into_iter().all(f32::is_finite){return None}
 let h=libm::hypotf(v[0],v[2]);if h==0.&&v[1]==0.{return None}
 // HD 108E4AD0: atan2(vx,vz), -atan2(vy,hypot(vx,vz)),
 // multiply by 65536/(2pi), add 0.5, truncate to u16; no roll.
 let q=|a:f32|((a*65536.*0.15915493667125702+0.5) as i32) as u16;
 Some([q(-libm::atan2f(v[1],h)),q(libm::atan2f(v[0],v[2])),0])
}
fn prepare()->bool{
 if !BOUND.load(Acquire){
  if !archive::bind(archive::Route{namespace:c"shantien_binder_projectile",archive:cr"effect\shantien_binder_projectile\carrier",dependency:None}){return false}
  BOUND.store(true,Release);
  unsafe{BANK.preload()};
  forge::log::prelude::info!("T156 R61 binder original model ARC registered");
 }
 let ready=unsafe{BANK.resource()!=0};
 if ready&&!LOADED.swap(true,core::sync::atomic::Ordering::AcqRel){forge::log::prelude::info!("T156 R61 binder original model carrier PEL loaded");}
 ready
}
pub(super) fn sync(actor:u32,lease:u32,shots:[Option<Shot>;3]){
 if actor==0||lease==0{return}
 let ready=prepare();
 VIS.with(|s|{
  if s.actor!=actor || s.lease!=lease{clear(s);s.actor=actor;s.lease=lease;}
  for (i,(slot,shot)) in s.slots.iter_mut().zip(shots).enumerate(){
   let Some(q)=shot else{*slot=Visual::EMPTY;continue};
   if !q.position.into_iter().all(f32::is_finite){*slot=Visual::EMPTY;continue}
   let Some(rot)=angles(q.velocity)else{*slot=Visual::EMPTY;continue};
   if q.serial!=slot.serial{
    // Native model emission is a once-per-real-shot transaction. A failed
    // resource load is not a rendering receipt, and no unit means no draw.
    *slot=Visual::EMPTY;
    slot.serial=q.serial;
   }
   // The old code stored the serial even when the native visual request
   // returned no unit; every later update then skipped the actual model.
   // Once per authored source tick retry only INITIAL rejection, never
   // respawn an admitted carrier after its own lifecycle ends.
   if ready&&slot.unit.is_none()&&slot.last_attempt!=q.tick{
    slot.last_attempt=q.tick;
    slot.unit=unsafe{Units::track_for(actor,|emit|BANK.emit_tracked(0,Anchor::RotatedWorld(q.position,rot),emit))};
    if slot.unit.is_some()||q.tick<=1||q.tick%8==0{
     forge::log::prelude::info!("T156 R64 binder model serial={} slot={} tick={} native_unit_accepted={}",q.serial,i,q.tick,slot.unit.is_some());
    }
   }
   if let Some(unit)=&slot.unit{
    // FRT1 calls GU's authoritative world move/pose setters for this live
    // instance, including deferred emitter overrides, on the same game tick.
    if unit.live(){unit.move_to(q.position,rot);}
   }
  }
 });
}
