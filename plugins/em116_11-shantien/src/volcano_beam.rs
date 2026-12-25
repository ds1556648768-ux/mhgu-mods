//! Original M135 / Class5B row 21 live beam. The other row named 55 is
//! not a hit here: 55 is the muzzle joint in the seven-argument source call.
use mhgu_sdk::{geometry::Angle,monster::{context::MonsterContext,world::WorldAttack}};
use crate::runtime;

#[derive(Clone,Copy)]
pub(super) struct Beam {
 handle:u32,episode:Option<[u32;2]>,phase_issued:bool,started:bool,late:bool,hit:bool,complete:bool,
 damage_complete:bool,visual_started:bool,visual_late:bool,visual_mid:bool,visual:[u32;3],
}
impl Beam {
 pub(super) const EMPTY:Self=Self{handle:0,episode:None,phase_issued:false,started:false,late:false,hit:false,complete:false,
   damage_complete:false,visual_started:false,visual_late:false,visual_mid:false,visual:[0;3]};
 pub(super) fn close(&mut self,ctx:&MonsterContext<'_>){
   self.retire(ctx);*self=Self::EMPTY;
 }
 fn retire(&mut self,ctx:&MonsterContext<'_>){
   self.stop(ctx);
   for v in &mut self.visual{crate::volcano_fx::stop(*v);*v=0;}
   self.complete=true;
 }
 fn stop(&mut self,ctx:&MonsterContext<'_>){
   if self.handle!=0{crate::ds_sdk::world::cancel_world_attack(ctx,self.handle);self.handle=0}
 }
 pub(super) fn update(&mut self,ctx:&mut MonsterContext<'_>,f:f32,next:f32,dt:f32) {
   if next<f||dt<=0.||self.complete{return}
   if !self.started {
     // 10D1F7AC: F138, muzzle 55, actual Class5B21, pitch 0x11c7.
     if f>138.||next<=138.{return}
     self.started=true;
   }
   let age=(next.max(138.)-138.)/1.5;
   // FZ type0 112F5B14: two 10-tick phases plus floor(151/B20).
   // This private st344 original phase's B20 is 1.5. Advance with the
   // actual M135 clock, never stale/repeated scene callback counts.
   if age>=120. {
     self.retire(ctx);return
   }
   let Some(m)=ctx.character().joint_transform(55)else{self.retire(ctx);return};
   let start=[m[12],m[13],m[14]];
   if !start.into_iter().all(f32::is_finite)||!m[8].is_finite()||!m[10].is_finite()
      ||libm::hypotf(m[8],m[10])<f32::EPSILON{
     self.retire(ctx);return
   }
   #[cfg(feature="formal-original-deck")]
   let multiplayer=crate::stationary_world_network::network_party();
   #[cfg(not(feature="formal-original-deck"))]
   let multiplayer=false;
   if !multiplayer&&self.handle!=0&&ctx.world_attack_contact(self.handle).is_some_and(|x|x!=255){self.hit=true}
   let late=next>290.;
   if late!=self.late{
     self.stop(ctx);self.late=late;self.phase_issued=false;
     // It was one FZ hit identity. GU needs a new HDE row to change
     // radius/element. A confirmed hunter receipt may not be awarded twice.
     if self.hit{self.damage_complete=true}
   }
   let pitch=0x11c7u16.wrapping_sub(if late{
      (1+(libm::floorf((next-290.)/1.5) as u16)).saturating_mul(45)
   }else{0});
   let yaw=runtime::heading(m[8],m[10]);
   let (sy,cy)=Angle::from_units(yaw).sin_cos();
   let (sp,cp)=Angle::from_units(pitch).sin_cos();
   let len=4000.; // 0x11627270 original axial extent data, base and widened.
   let end=[start[0]+len*sy*cp,start[1]-len*sp,start[2]+len*cy*cp];
   if self.handle==0&&!self.damage_complete&&(!multiplayer||!self.phase_issued){
     self.phase_issued=true;
     let row=if late{30}else{29};
     if let Some((id,episode))=crate::stationary_world_network::beam_spawn_episode(ctx,&WorldAttack{row,yaw,position:start,scale:1.,
          delay:0.,elapsed:0.,damage_flags:0},self.episode.filter(|_|late)){
       self.handle=id;self.episode=Some(episode);
     }
   }
   // Original Class5B21 source owner's actual lifecycle is independent
   // of whether contact has already damaged the hunter.
   // 112ED64C/112ED658 on construction emits 0x412:1 (existing route12).
   // 112F5C2C/112F5C38 at F290 emits 0x411:12 (existing route9).
   // Source virtual table 119FAEA4 position = projectile+44/48/4C,
   // 112EC0D0 sets it to bone55 + [0,0,0], scale1, rotation explicitly zero.
   // 112F5BFA..C06 F200 also emits 0x412:3 from this same projectile.
   // Recovered route31/32 child clock uses original two bank-frame interval.
   if !self.visual_started&&self.handle!=0 {
     self.visual_started=true;
     self.visual[0]=crate::volcano_fx::moving(12,start,0,0);
     forge::log::prelude::info!("T156 R75 source5B21 M135 412:1 actual owner={} at F138 route12 fx={}",self.handle,self.visual[0]);
   }
   if self.visual_started&&!self.visual_mid&&f<=200.&&next>200. {
     self.visual_mid=true;
     self.visual[2]=crate::volcano_fx::start_recovered_beam(start);
     forge::log::prelude::info!("T156 R79 source5B21 M135 412:3 F200 owner={}",self.visual[2]);
   }
   if self.visual_mid&&next>200.&&next>f {
     // FZ phase tempo B20=1.5 native source motion units/update. Each
     // update advances 2 bank frames; duplicate motion sample advances none.
     let bank_delta=((next-f.max(200.)).max(0.)/1.5)*2.;
     crate::volcano_fx::pulse_recovered_beam(self.visual[2],start,bank_delta);
   }
   if self.visual_started&&!self.visual_late&&f<=290.&&next>290. {
     self.visual_late=true;
     self.visual[1]=crate::volcano_fx::moving(9,start,0,0);
     forge::log::prelude::info!("T156 R75 source5B21 M135 411:12 F290 route9 fx={} damage_retired={}",self.visual[1],self.damage_complete);
   }
   for &v in &self.visual{crate::volcano_fx::follow(v,start);}
   if self.handle!=0 {
     // Team service: non-swept move clears earlier segments, then the
     // swept move makes exactly this gun-joint-to-tip capsule for this
     // collision pass. No sweeping one tip position into the next.
     if !crate::stationary_world_network::beam_segment(ctx,self.handle,start,end,age,120.){self.stop(ctx);}
   }
 }
}

/// M190 Class62/282 from original 10D20688. Collision IDs are independent.
const SIX:[(f32,u16,u16);6]=[
 (550.,0x0889,0),(560.,0x071c,0x1555),(570.,0x07d2,0xeaac),
 (600.,0x0e39,0),(610.,0x0aab,0x1c72),(620.,0x0d83,0xe38f),
];
#[derive(Clone,Copy)]
pub(super) struct Breath {handle:u32,fx:u32,issued:bool,yaw:u16,age:f32,terrain_consumed:bool,terrain_tick:Option<u16>,source_allocated:bool}
const NO_BREATH:Breath=Breath{handle:0,fx:0,issued:false,yaw:0,age:0.,terrain_consumed:false,terrain_tick:None,source_allocated:false};
#[derive(Clone,Copy)]
pub(super) struct Volley([Breath;6]);
impl Breath{
 pub(super) const EMPTY:Self=NO_BREATH;
 pub(super) fn step_deck_133(&mut self,ctx:&mut MonsterContext<'_>,clock:[f32;3]){
   // Vita 81A53774 -> 81A537BA: this is the same Class62 235 as
   // M191, but the original st343 B20=1 gives floor(150/1*.5)=75.
   // Its scoped ground hit is independent from water 233 and from
   // the final scene's shorter 52-tick variant.
   let Some(start)=ctx.character().joint_position(55)else{self.close(ctx);return};
   if !start.into_iter().all(f32::is_finite){self.close(ctx);return}
   self.step(ctx,start,clock,(156.,0x11c7,0),45,76.,0);
 }
 pub(super) fn close_deck(&mut self,ctx:&MonsterContext<'_>){self.close(ctx);*self=NO_BREATH;}
 fn close(&mut self,ctx:&MonsterContext<'_>){
  if self.handle!=0{crate::ds_sdk::world::cancel_world_attack(ctx,self.handle);self.handle=0;}
  crate::volcano_fx::stop(self.fx);self.fx=0;
 }
 fn step(&mut self,ctx:&mut MonsterContext<'_>,start:[f32;3],clock:[f32;3],
         (mark,pitch,local_yaw):(f32,u16,u16),row:u16,limit:f32,lease:u32){
   let [f,next,dt]=clock;
   if !self.issued {
    if f>mark||next<=mark||next==f {return}
    self.issued=true;
    // 1129C500 locks spawn yaw from actor; 1129CDF0 still samples the
    // current world position of mouth joint55 on each subsequent tick.
    self.yaw=ctx.yaw().wrapping_add(local_yaw);
    self.age=(next-mark)/(next-f)*dt*0.5;
    self.handle=crate::stationary_world_network::beam_spawn(ctx,&WorldAttack{row,yaw:self.yaw,position:start,scale:1.,
          delay:0.,elapsed:0.,damage_flags:0}).unwrap_or(0);
    self.source_allocated=self.handle!=0;
    // Source 1129EFB5/1129EF9C particle launch; M190 also emits 7D1:28
    // at the current mouth before allocation (separate anchored flash).
    // PC 10D20731..10D20910 use 113D6500 (zero world angles).
    if row==44{crate::volcano_fx::at(10,start,0);}
    self.fx=match row{45=>crate::volcano_fx::moving(12,start,pitch,self.yaw),
        44=>crate::volcano_fx::moving(11,start,pitch,self.yaw),_=>0};
   }else{self.age+=dt*0.5;}
   if !self.source_allocated&&self.handle==0&&self.fx==0{return}
   // Original M191 passes trunc(158 / phase-3 source tempo 1.5 * .5)=52.
   // M190 passes literal 10. 112B2F90 destroys on the following age.
   if self.age>=limit {self.close(ctx);return}
   crate::volcano_fx::follow(self.fx,start);
   let (sy,cy)=Angle::from_units(self.yaw).sin_cos();
   let (sp,cp)=Angle::from_units(pitch).sin_cos();
   let len=3500.; // Class62 235/282 vector and original axial curve endpoint.
   let end=[start[0]+len*sy*cp,start[1]-len*sp,start[2]+len*cy*cp];
   if self.handle!=0 {
     if !crate::stationary_world_network::beam_segment(ctx,self.handle,start,end,self.age,limit){crate::ds_sdk::world::cancel_world_attack(ctx,self.handle);self.handle=0;}
   }
   #[cfg(feature="formal-original-deck")]
   if row==44&&self.source_allocated&&!self.terrain_consumed&&self.age>=1. {
     if let Some(stamp)=crate::source_visual_clock::native_clock(){
       if self.terrain_tick!=Some(stamp.1){
         self.terrain_tick=Some(stamp.1);
         self.terrain_consumed=crate::terrain_column::floor_callback(ctx,lease,start,end,stamp);
       }
     }
   }
 }
}
impl Volley {
 pub(super) const EMPTY:Self=Self([NO_BREATH;6]);
 pub(super) fn close(&mut self,ctx:&MonsterContext<'_>){
   for b in &mut self.0 {b.close(ctx);}
   *self=Self::EMPTY;
 }
 pub(super) fn update(&mut self,ctx:&mut MonsterContext<'_>,clip:u16,f:f32,next:f32,dt:f32,lease:u32){
   if dt<=0. {return}
   let Some(start)=ctx.character().joint_position(55)else{self.close(ctx);return};
   if !start.into_iter().all(f32::is_finite) {self.close(ctx);return}
   match clip{
    191=>self.0[0].step(ctx,start,[f,next,dt],(322.,0x11c7,0),45,53.,lease),
    // M186 emits before F296 loop start, literal source 99 tick age.
    186=>self.0[0].step(ctx,start,[f,next,dt],(274.,0,0),43,100.,lease),
    190=>for (shot,shot_data) in self.0.iter_mut().zip(SIX){shot.step(ctx,start,[f,next,dt],shot_data,44,11.,lease);},
    _=>{},
   }
 }
}

#[cfg(feature="formal-original-deck")]
impl Breath{
 /// Source branch is transferable only before the original muzzle event.
 pub(super) fn untouched(&self)->bool{
  self.handle==0&&self.fx==0&&!self.issued&&self.yaw==0&&self.age==0.&&!self.terrain_consumed&&self.terrain_tick.is_none()&&!self.source_allocated
 }
}
