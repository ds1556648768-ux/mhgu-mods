//! 81AB2616(1:5..9) -> 816A2C1E -> 81AA9E86 -> child 3:3.
//! Original state 0:3 opcode13 writes targeting type1, mode0, selected hunter
//! slot; opcode81 and the actual ordinary selector dispatch via 8169918E,
//! which snapshots 2852 and sets type3231 in 81696E72 before controller entry.
//! Target coordinates and source size are captured once, never continually chased.
use mhgu_sdk::{geometry::{Angle,Bearing},monster::context::MonsterContext,sync::Shared,entity::MonsterSpawn};
use alloc::collections::BTreeMap;
use garuba_native_control::Action;
include!("travel_roots.rs");
#[derive(Copy,Clone)] enum Target{None,Hunter{position:[f32;3]}}
#[derive(Copy,Clone)]pub struct Travel{row:u16,remaining:f32,target:Target,step:i16,scale:f32,seen:bool,last:Option<f32>,substep:f32}
#[derive(Copy,Clone,Eq,PartialEq)]pub enum Result{Moving,Child,Invalid}
fn sample(row:u16,t:f32)->Option<f32>{
 let p=match row{21=>Z21,22=>Z22,23=>Z23,24=>Z24,84=>Z84,_=>return None};if !t.is_finite()||t<0.||t>p.len() as f32-1.{return None}
 let i=t as usize;if i+1>=p.len(){return Some(p[i])}Some(p[i]+(p[i+1]-p[i])*(t-i as f32))
}
fn distance(a:[f32;3],b:[f32;3])->f32{let x=b[0]-a[0];let y=b[1]-a[1];let z=b[2]-a[2];libm::sqrtf(x*x+y*y+z*z)}
fn steer(yaw:u16,target:u16,step:u16)->u16{let d=target.wrapping_sub(yaw);if d>0x8000{if d<=0u16.wrapping_sub(step){yaw.wrapping_sub(step)}else{target}}else if d>=step{yaw.wrapping_add(step)}else{target}}
fn bearing(a:[f32;3],b:[f32;3])->u16{Bearing::between_xz((a[0],a[2]),(b[0],b[2])).yaw.units()}
impl Travel{
 // Real admitted normal-table target only; no arbitrary source type arising from absent GU actor.
 // Target::None is original type0 / exact source missing slot and remains separate.
 fn budget(target:Target,p:[f32;3],scale:f32,source_status2:bool)->f32{
  let base=match target{Target::None=>1000.*scale,Target::Hunter{position}=>distance(p,position)+700.*scale};
  base-if source_status2{500.}else{0.}
 }
 /// Diagnostic admission checks target/mode before the original turn or motion starts.
 pub fn qualifies(ctx:&MonsterContext<'_>)->bool{
  if ctx.rule_state().move_mode!=0||ctx.ailment_frames()>0.||ctx.primary_hunter().is_none(){return false}
  let Some(position)=ctx.primary_target_position()else{return false};let p=ctx.simulation_position();let sc=ctx.character().scale();
  position.iter().chain(p.iter()).chain(sc.iter()).all(|x|x.is_finite())&&sc[2]>0.&&sc[0]==sc[2]&&sc[1]==sc[2]&&Self::budget(Target::Hunter{position},p,sc[2],false)>0.
 }
 #[inline(never)]
 pub fn start(ctx:&mut MonsterContext<'_>,a:Action)->Option<Self>{
  if a.0!=1||!(5..=9).contains(&a.1)||ctx.rule_state().move_mode!=0||ctx.ailment_frames()>0.{return None}
  // All ordinary source macros are reached after opcode13 selected hunter.
  let _slot=ctx.primary_hunter()?;let position=ctx.primary_target_position()?;
  let p=ctx.simulation_position();let sc=ctx.character().scale();
  if !position.iter().chain(p.iter()).chain(sc.iter()).all(|x|x.is_finite())||sc[2]<=0.||sc[0]!=sc[2]||sc[1]!=sc[2]{return None}
  let ch=ctx.character(); if !matches!(ch.packed_motion(),1|7|8|9|31)&&!ch.motion_ended(){return None}
  let target=Target::Hunter{position};
  let diff=bearing(p,position).wrapping_sub(ctx.yaw());
  // Source transition reselects 6..9 by signed angle, irrespective of chosen macro.
  let step=if a.1==5{0}else if diff<0x8000{if diff>0x1555{227}else{91}}else if diff<0xeaab{-227}else{-91};
  let remaining=Self::budget(target,p,sc[2],false);
  if !remaining.is_finite()||remaining<=0.{return None}
  ctx.play_clip_blended(21,0,2.);
  Some(Self{row:21,remaining,target,step,scale:sc[2],seen:false,last:None,substep:0.})
 }
 fn switch(&mut self,ctx:&mut MonsterContext<'_>,row:u16,blend:f32){self.row=row;self.seen=false;self.last=None;self.substep=0.;ctx.play_clip_blended(row,0,blend);}
 #[inline(never)]
 pub fn tick(&mut self,ctx:&mut MonsterContext<'_>)->Result{
  let ch=ctx.character();let f=ch.motion_frame();
  if ch.packed_motion()!=self.row{return if self.seen{Result::Invalid}else{Result::Moving}};
  self.seen=true;
  if ![f.frame,f.next,f.end,f.blend].iter().all(|x|x.is_finite())||f.frame<0.||ctx.rule_state().move_mode!=0{return Result::Invalid}
  if self.row==24{
   if f.ended&&f.blend==0.{ctx.play_clip_blended(31,0,0.);return Result::Child}
   return Result::Moving
  }
  if !matches!(self.row,21|22|23){return Result::Invalid}
  let expected=match self.row{21=>60.,22|23=>38.,_=>return Result::Invalid};
  if (f.end-expected).abs()>0.01{return Result::Invalid}
  // Original 30Hz controller applies one signed turn and root Z debit per original
  // update. Native render samples may repeat; only a new sample interval advances.
  // Team ordinary root track is consumed by GU primary playback (do not apply twice).
  if self.last==Some(f.frame){return Result::Moving}
  if let Some(prior)=self.last{if f.frame<prior&&self.row!=23{return Result::Invalid}}
  self.last=Some(f.frame);
  if ctx.character().scene_frames()>0. {
   let end=f.next.min(expected);let start=f.frame.min(expected);
   let Some(a)=sample(self.row,start)else{return Result::Invalid};let Some(z)=sample(self.row,end)else{return Result::Invalid};
   // At a native loop boundary the remaining tail followed by restart samples
   // is one forward distance, not a negative jump from end to zero.
   let delta=if f.next<start&&self.row==23{
    let Some(last)=sample(23,expected)else{return Result::Invalid};let Some(first)=sample(23,0.)else{return Result::Invalid};
    (last-a)+(z-first)
   }else if f.next>=start{z-a}else{return Result::Invalid};
   // The old root is zero for the verified idle/turn/terminal predecessor;
   // original 81695980 blend2 -> 817315F8 one 30Hz update at weight 1/2.
   let debit=if self.row==21&&start<2.{let cap=end.min(2.);let Some(m)=sample(21,cap)else{return Result::Invalid};delta-(m-a)*0.5}else{delta};
   self.remaining-=debit*self.scale;
   // Two source samples per logic tick. Accumulate actual sampled interval to
   // retain original angular step at normal 60Hz / lower frame rate.
   let stride=if f.next>=start{end-start}else{(expected-start)+f.next};
   self.substep+=stride;
   let mut yaw=ctx.yaw();let mut n=0;
   while self.substep>=2.{
    n+=1;if n>256{return Result::Invalid}self.substep-=2.;
    yaw=yaw.wrapping_add(self.step as u16);
    if let Target::Hunter{position}=self.target{
     let target=bearing(ctx.simulation_position(),position);
     let diff=target.wrapping_sub(yaw); // 816A2DDE: unsigned 0x8000 uses + direction
     yaw=if diff>0x8000{if diff<=0xffc0{yaw.wrapping_sub(64)}else{target}}else{if diff>=64{yaw.wrapping_add(64)}else{target}};
    }
   }
   ctx.set_yaw(Angle::from_units(yaw));
  }
  if self.remaining<=0.{self.switch(ctx,24,2.);return Result::Moving}
  if f.ended&&f.blend==0.{if self.row==21{self.switch(ctx,22,0.)}else if self.row==22{self.switch(ctx,23,0.)}else{return Result::Invalid}}
  Result::Moving
 }
}


// The live 3213 source steering latch is persisted only from a source transition
// after a real qualified Travel. An unknown birth/owner/special transition never
// turns a 3:6 attack for free.
#[derive(Clone,Copy)]struct Latch{spawn:MonsterSpawn,control:Option<u8>,remaining:f32}
static LATCH:Shared<BTreeMap<u32,Latch>>=Shared::new(BTreeMap::new());
pub fn forget(actor:u32){LATCH.with(|v|{v.remove(&actor);});}
impl Travel {pub fn remaining(&self)->f32{self.remaining}}
pub fn commit(ctx:&MonsterContext<'_>,remaining:f32){
 if !remaining.is_finite(){return}
 LATCH.with(|v|{v.insert(ctx.actor_address(),Latch{spawn:ctx.spawn(),control:ctx.network_controller(),remaining});});
}
pub struct TimedSteer{position:[f32;3],next:f32,remaining:f32,scale:f32}
impl TimedSteer{
 #[inline(never)]
 pub fn new(ctx:&MonsterContext<'_>)->Option<Self>{
  let l=LATCH.with(|v|v.get(&ctx.actor_address()).copied())?;
  if l.spawn!=ctx.spawn()||l.control!=ctx.network_controller(){return None}
  let _slot=ctx.primary_hunter()?;let p=ctx.primary_target_position()?;let s=ctx.character().scale();
  if !p.iter().chain(s.iter()).all(|v|v.is_finite())||s[2]<=0.||s[0]!=s[2]||s[1]!=s[2]{return None}
  Some(Self{position:p,next:128.,remaining:l.remaining,scale:s[2]})
 }
 #[inline(never)]
 pub fn tick(&mut self,ctx:&mut MonsterContext<'_>)->bool{
  let ch=ctx.character();let f=ch.motion_frame();
  if ch.packed_motion()!=84||!f.frame.is_finite()||!f.next.is_finite()||f.next<f.frame{return false}
  if f.frame>self.next&&self.next<160.{return false}
  let mut yaw=ctx.yaw();
  while self.next<160.&&self.next<f.next{
   let Some(a)=sample(84,self.next)else{return false};let Some(b)=sample(84,self.next+2.)else{return false};
   self.remaining-=(b-a)*self.scale;
   yaw=steer(yaw,bearing(ctx.simulation_position(),self.position),512);self.next+=2.;
  }
  ctx.set_yaw(Angle::from_units(yaw));true
 }
 pub fn finish(self,ctx:&MonsterContext<'_>)->bool{if self.next!=160.{return false}commit(ctx,self.remaining);true}
}

/// Source 816A2FEA with flags0 requires established source 3213.
pub fn aerial_target(ctx:&MonsterContext<'_>)->Option<[f32;3]>{
 let l=LATCH.with(|v|v.get(&ctx.actor_address()).copied())?;
 if l.spawn!=ctx.spawn()||l.control!=ctx.network_controller(){return None}
 let _=ctx.primary_hunter()?;let p=ctx.primary_target_position()?;
 p.iter().all(|n|n.is_finite()).then_some(p)
}
pub fn aerial_steer(ctx:&mut MonsterContext<'_>,position:[f32;3],cap:u16){
 if cap>0{ctx.set_yaw(Angle::from_units(steer(ctx.yaw(),bearing(ctx.simulation_position(),position),cap)));}
}
