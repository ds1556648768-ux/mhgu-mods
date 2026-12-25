//! SDT41/42 independent world trajectory and SDT43 true ground successor.
//! Native object acceptance is not a hit result. Source initializer clears flag2;
//! retain across own action changes, retire on identity changes.
use crate::{ObjectAdmission,Action,native_attached};
use mhgu_sdk::{monster::{context::MonsterContext,world::WorldAttack},geometry::Angle,entity::MonsterSpawn,service};
#[derive(Clone,Copy)]
pub struct Projectile {id:u32,spawn:MonsterSpawn,controller:Option<u8>,owner:u32,area:u8,row:u16,origin:[f32;3],velocity:[f32;3],phase:f32,yaw:u16}
#[derive(Clone,Copy,Debug,PartialEq)]
pub enum Step{Live,Expired,Ground{handle:u32,position:[f32;3]},Interrupted}
fn finite(v:[f32;3])->bool{v.iter().all(|x|x.is_finite())}
fn pitch(origin:[f32;3],target:[f32;3])->u16{
 let d=libm::hypotf(origin[0]-target[0],origin[2]-target[2]);
 let a=libm::atan2f(origin[1]-target[1],d)*(65536./core::f32::consts::TAU)+0.5;
 ((a as i32)as u16).min(0x2000)
}
fn rotated(yaw:u16,v:[f32;3])->[f32;3]{let(s,c)=Angle::from_units(yaw).sin_cos();[v[0]*c+v[2]*s,v[1],v[2]*c-v[0]*s]}
impl Projectile {
 /// 81DEB060/81DEB10A actual initializers. The producer must supply exact
 /// source bone38+rotated150 origin (row42) or original row46 origin (41).
 /// No original pose fallbacks, no arbitrary native row IDs.
 pub fn start(ctx:&mut MonsterContext<'_>,a:ObjectAdmission,target:Option<[f32;3]>)->Option<Self>{
  if !service::on_game_thread()||!ctx.locally_owned()||!ctx.in_active_area()||ctx.health().0==0||a.producer.owner!=ctx.actor_address()||!finite(a.origin){return None}
  let row=a.event.row;let yaw=if row==9{ctx.yaw().wrapping_add(0x9555)}else{ctx.yaw()};let velocity=match (row,a.producer.action,a.native_motion,a.event.address){
   (9,Action(3,7),82,0x81ab0a18)=>rotated(yaw,[0.,-10.,100.]),
   (41,Action(3,8),46,0x81ab1a84)=>rotated(yaw,[0.,-12.,120.]),
   (42,Action(3,14),51,0x81ab18b8)=>{
    let theta=if let Some(t)=target{if !finite(t){return None}pitch(a.origin,t)}else{0x2000};
    let(s,c)=Angle::from_units(theta).sin_cos();rotated(yaw,[0.,-70.*s,70.*c])
   },
   _=>return None
  };
  if !finite(velocity){return None}
  let index=native_attached::world_source_row(ctx,row)?;
  let id=ctx.spawn_world_attack(&WorldAttack{row:index,yaw,position:a.origin,scale:2.,delay:0.,elapsed:0.,damage_flags:0})?;
  // Native MWD1 must return retained checked object; the collision engine alone
  // produces hit/guard results.
  if ctx.world_motion_sample(id).is_none(){ctx.cancel_world_attack(id);return None}
  Some(Self{id,spawn:ctx.spawn(),controller:ctx.network_controller(),owner:ctx.actor_address(),area:ctx.character().area(),row,origin:a.origin,velocity,phase:0.,yaw})
 }
 fn own(&self,ctx:&MonsterContext<'_>)->bool{self.owner==ctx.actor_address()&&self.spawn==ctx.spawn()&&self.controller==ctx.network_controller()&&self.area==ctx.character().area()&&ctx.locally_owned()&&ctx.in_active_area()}
 pub fn handle(&self)->u32{self.id}
 pub fn yaw(&self)->u16{self.yaw}
 pub fn cancel(&self,ctx:&MonsterContext<'_>){if self.owner==ctx.actor_address()&&self.spawn==ctx.spawn(){ctx.cancel_world_attack(self.id)}}
 /// Each 2 native scene samples equals one original 30Hz source update.
 /// Retains the existing native handle/serial, no repeated replacement on move.
 pub fn tick(&mut self,ctx:&mut MonsterContext<'_>,scene_frames:f32)->Step{
  if !self.own(ctx)||!scene_frames.is_finite()||scene_frames<0.{self.cancel(ctx);return Step::Interrupted}
  if ctx.world_motion_sample(self.id).is_none(){return Step::Expired}
  self.phase+=scene_frames;let mut steps=0;
  while self.phase>=2.{
   if steps>=256{self.cancel(ctx);return Step::Interrupted}steps+=1;self.phase-=2.;
   if self.row==42{
    let Some((floor,_))=ctx.character().ground_heights(self.origin)else{self.cancel(ctx);return Step::Interrupted};
    if !floor.is_finite(){self.cancel(ctx);return Step::Interrupted}
    if self.origin[1]<=floor{
     // 81DEB819: source ground query at projected point +4*horizontal velocity.
     let mut p=[self.origin[0]+4.*self.velocity[0],self.origin[1],self.origin[2]+4.*self.velocity[2]];
     let Some((h,_))=ctx.character().ground_heights(p)else{self.cancel(ctx);return Step::Interrupted};p[1]=h;
     if !finite(p){self.cancel(ctx);return Step::Interrupted}
     let Some(row)=native_attached::world_source_row(ctx,43)else{self.cancel(ctx);return Step::Interrupted};
     let handle=ctx.spawn_world_attack(&WorldAttack{row,yaw:self.yaw,position:p,scale:1.,delay:0.,elapsed:0.,damage_flags:0});
     self.cancel(ctx);
     return match handle{Some(id) if ctx.world_motion_sample(id).is_some()=>Step::Ground{handle:id,position:p},Some(id)=>{ctx.cancel_world_attack(id);Step::Interrupted},None=>Step::Interrupted}
    }
   }
   let p=core::array::from_fn(|i|self.origin[i]+self.velocity[i]);
   if !finite(p)||ctx.move_world_checked(self.id,p).is_none(){self.cancel(ctx);return Step::Interrupted}
   self.origin=p;
  }
  Step::Live
 }
}

/// 81AB1BA8 -> 81DEB358 source stationary sphere: base scale1 * 1.2.
pub fn stationary50(ctx:&mut MonsterContext<'_>,a:ObjectAdmission)->Option<u32>{
 if !service::on_game_thread()||!ctx.locally_owned()||!ctx.in_active_area()||a.producer.owner!=ctx.actor_address()||!finite(a.origin){return None}
 let (scale,yaw)=match(a.producer.action,a.event.row,a.event.address,a.native_motion){(Action(3,8),50,0x81ab1ba8,46)=>(1.2,ctx.yaw()),(Action(3,7),10,0x81ab0b44,82)=>(1.3,ctx.yaw().wrapping_add(0x9555)),_=>return None};
 let row=native_attached::world_source_row(ctx,a.event.row)?;
 let id=ctx.spawn_world_attack(&WorldAttack{row,yaw,position:a.origin,scale,delay:0.,elapsed:0.,damage_flags:0})?;
 if ctx.world_motion_sample(id).is_none(){ctx.cancel_world_attack(id);return None}Some(id)
}

/// Original SDT44 pseudo joint126 resolves a dynamic capsule, not a sphere.
/// 816F2F1E case '~' -> 8183B0B2(object+56, object+68), and 81DEB949
/// generates near=bone38+150*forward36, far=near+800*forward36.
pub struct Beam{pub handle:u32,spawn:MonsterSpawn,owner:u32,controller:Option<u8>,area:u8,serial:u16,native_row:u16,radius:f32,age:f32,ticks:u16}
#[derive(Clone,Copy,Debug,PartialEq)]
pub enum BeamStep{Live,Expired,GroundFx{position:[f32;3],first_remaining:u16,count:u16},Interrupted}
impl Beam{
 pub fn start(ctx:&mut MonsterContext<'_>,a:ObjectAdmission)->Option<Self>{
  if !service::on_game_thread()||!ctx.locally_owned()||!ctx.in_active_area()||a.producer.owner!=ctx.actor_address()||a.producer.action!=Action(3,15)||a.event.row!=44||a.event.address!=0x81ab18f0||a.native_motion!=50||!finite(a.origin){return None}
  let scale=ctx.character().scale();if !finite(scale)||scale[2]<=0.||scale[0]!=scale[2]||scale[1]!=scale[2]{return None}
  let row=native_attached::world_source_row(ctx,44)?;
  let handle=ctx.spawn_world_attack(&WorldAttack{row,yaw:ctx.yaw(),position:a.origin,scale:scale[2],delay:0.,elapsed:0.,damage_flags:0})?;
  let Some(s)=ctx.world_segment_sample(handle)else{ctx.cancel_world_attack(handle);return None};
  if s.row!=row||s.from!=a.origin||s.to!=a.origin||(s.radius-225.*scale[2]).abs()>0.01{ctx.cancel_world_attack(handle);return None}
  Some(Self{handle,owner:ctx.actor_address(),spawn:ctx.spawn(),controller:ctx.network_controller(),area:ctx.character().area(),serial:s.serial,native_row:row,radius:s.radius,age:0.,ticks:0})
 }
 pub fn cancel(&self,ctx:&MonsterContext<'_>){if self.owner==ctx.actor_address()&&self.spawn==ctx.spawn(){ctx.cancel_world_attack(self.handle)}}
 pub fn tick(&mut self,ctx:&mut MonsterContext<'_>,dt:f32)->BeamStep{
  if !ctx.locally_owned()||!ctx.in_active_area()||ctx.actor_address()!=self.owner||ctx.spawn()!=self.spawn||ctx.network_controller()!=self.controller||ctx.character().area()!=self.area||!dt.is_finite()||dt<0.{self.cancel(ctx);return BeamStep::Interrupted}
  self.age+=dt;
  let Some(s)=ctx.world_segment_sample(self.handle)else{return if self.age>=238.{BeamStep::Expired}else{BeamStep::Interrupted}};
  if s.row!=self.native_row||s.serial!=self.serial||(s.radius-self.radius).abs()>0.01{return BeamStep::Interrupted}
  let wanted=(self.age/2.) as u16;if wanted<=self.ticks{return BeamStep::Live}
  if wanted>120{return BeamStep::Expired}
  let ch=ctx.character();let Some(m)=ch.joint_transform(36)else{return BeamStep::Interrupted};let Some(p)=ch.joint_position(38)else{return BeamStep::Interrupted};
  let len=libm::sqrtf(m[8]*m[8]+m[9]*m[9]+m[10]*m[10]);if !len.is_finite()||len<=0.||!finite(p){return BeamStep::Interrupted}
  let axis=[m[8]/len,m[9]/len,m[10]/len];
  let near=core::array::from_fn(|i|p[i]+150.*axis[i]);let far=core::array::from_fn(|i|near[i]+800.*axis[i]);
  if !finite(near)||!finite(far){return BeamStep::Interrupted}
  let Some(after)=ctx.set_world_segment_checked(self.handle,far,near)else{return BeamStep::Interrupted};
  if after.serial!=s.serial||after.row!=self.native_row||after.from!=far||after.to!=near||after.radius!=s.radius{return BeamStep::Interrupted}
  let before=self.ticks;self.ticks=wanted;
  // Original 30Hz countdown starts at raw duration240/2, and 81DEB949
  // emits 1131:20 only where remaining %8==0. Do not emit after native age expires.
  let mut first_remaining=0;let mut count=0;
  for tick in before+1..=wanted{
   let remaining=120-tick;
   if remaining!=0&&remaining%8==0{if count==0{first_remaining=remaining}count+=1;}
  }
  if count!=0{
   let Some((floor,_))=ctx.character().ground_heights(far)else{return BeamStep::Interrupted};let ground=[far[0],floor,far[2]];
   return if finite(ground){BeamStep::GroundFx{position:ground,first_remaining,count}}else{BeamStep::Interrupted}
  }
  BeamStep::Live
 }
}
