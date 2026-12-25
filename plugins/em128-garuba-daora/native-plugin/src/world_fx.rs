//! Exact SDT41/42 attached world FX 1131:15 -> child16. Ground successor
//! 1131:18. SDT44 periodic ground FX 1131:20. This is a source-derived
//! effect controller, not a fake contact trigger or replacement particle.
use mhgu_sdk::{monster::context::MonsterContext,particle::{Anchor,self},sync::Shared,service};
use mhfz_sdk::effects::{ChildClock,ChildEmitter};
use alloc::{vec::Vec,collections::BTreeMap};
use core::sync::atomic::{AtomicU32,Ordering};
include!("world_fx_data.rs");
static LIVE:Shared<BTreeMap<u32,u32>>=Shared::new(BTreeMap::new());
static NEXT:AtomicU32=AtomicU32::new(1);
extern "C" fn released(unit:u32){LIVE.with(|m|{m.remove(&unit);});}
pub fn ready()->bool{
 if !service::on_game_thread(){return false}
 let Some(bank)=(unsafe{EFFECTS.open()})else{return false};
 [FX_1131_15,FX_1131_16,FX_1131_18,FX_1131_20,FX_1132_37,FX_1132_47,FX_1132_48].iter().all(|r|bank.layer_count(*r).is_some())
}
pub struct ProjectileFx {units:Vec<u32>,id:u32,clock:ChildClock,row:u16,yaw:u16}
impl ProjectileFx{
 /// Requires real accepted contact handle before birth.
 pub fn start(ctx:&MonsterContext<'_>,handle:u32,row:u16,yaw:u16)->Option<Self>{
  if !matches!(row,9|10|41|42|50)||!particle::observe_release(released){return None}
  let s=ctx.world_motion_sample(handle)?;
  let bank=unsafe{EFFECTS.open()}?;
  let mut units=Vec::new();let id=NEXT.fetch_add(1,Ordering::Relaxed);
  let (route,anchor)=if matches!(row,10|50){(FX_1132_47,Anchor::ScaledWorld{position:s.position,angles:[0,yaw,0],scale:if row==10{1.3}else{1.2}})}else{(FX_1131_15,Anchor::World(s.position,yaw))};
  unsafe{bank.emit_tracked(route,anchor,|unit|{LIVE.with(|m|{m.insert(unit,id);});units.push(unit);});}
  let mut fx=Self{units,id,clock:ChildClock::default(),row,yaw};if !fx.tick(ctx,handle,0.){return None}Some(fx)
 }
 pub fn finish_natural(&mut self){for unit in self.units.drain(..){LIVE.with(|m|{if m.get(&unit).copied()==Some(self.id){m.remove(&unit);}});}}
 /// Follow only the checked native position; SDK releases ownership on actual
 /// particle lifetime expiration. Children use converter-generated timing.
 pub fn tick(&mut self,ctx:&MonsterContext<'_>,handle:u32,delta:f32)->bool{
  let Some(s)=ctx.world_motion_sample(handle)else{return false};
  if !delta.is_finite()||delta<0.{return false}
  let Some(bank)=(unsafe{EFFECTS.open()})else{return false};
  for &unit in &self.units{if LIVE.with(|m|m.get(&unit).copied())==Some(self.id){unsafe{particle::move_world_unit(unit,s.position)}}}
  let (tracks,limit)=match self.row{9=>(CHILDREN_1131_15,30.),41=>(CHILDREN_1131_15,20.),42=>(CHILDREN_1131_15,200.),10|50=>(CHILDREN_1132_47,50.),_=>return false};
  self.clock.advance(delta,tracks,limit,|track|unsafe{let position=track.world_position(s.position);let anchor=if matches!(self.row,10|50){Anchor::ScaledWorld{position,angles:[0,self.yaw,0],scale:if self.row==10{1.3}else{1.2}}}else{Anchor::World(position,self.yaw)};bank.emit(track.route,anchor)});
  true
 }
}
impl Drop for ProjectileFx{
 fn drop(&mut self){for &unit in &self.units{let owned=LIVE.with(|m|{if m.get(&unit).copied()==Some(self.id){m.remove(&unit);true}else{false}});if owned{unsafe{particle::stop_unit(unit)}}}}
}
pub fn ground(ctx:&MonsterContext<'_>,handle:u32,position:[f32;3])->bool{
 if !ctx.world_motion_sample(handle).is_some_and(|s|s.position==position){return false}
 let Some(bank)=(unsafe{EFFECTS.open()})else{return false};
 unsafe{bank.emit(FX_1131_18,Anchor::World(position,ctx.yaw()))};true
}
pub fn periodic(ctx:&MonsterContext<'_>,original_remaining:u16,position:[f32;3])->bool{
 if !ctx.locally_owned()||!ctx.in_active_area()||original_remaining%8!=0||!position.iter().all(|v|v.is_finite()){return false}
 let Some(bank)=(unsafe{EFFECTS.open()})else{return false};
 unsafe{bank.emit(FX_1131_20,Anchor::World(position,ctx.yaw()))};true
}

pub fn launch(ctx:&MonsterContext<'_>,position:[f32;3],angles:[u16;3])->bool{
 if !ctx.in_active_area()||!position.iter().all(|x|x.is_finite()){return false}
 let Some(bank)=(unsafe{EFFECTS.open()})else{return false};
 unsafe{bank.emit(FX_1132_37,Anchor::RotatedWorld(position,angles))};true
}
