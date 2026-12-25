//! 81AAE25C source aerial death slot2; source 81698346 integrates local Y
//! into position then adds acceleration at 30 Hz. GU 60-sample velocity
//! read through SDK status layout (actor+5160, status+20), and real floor.
use mhgu_sdk::monster::context::MonsterContext;
use crate::{exact_end,read,reset_motion};

pub struct AirDeath{velocity:f32,subtick:f32,stage:u8,seen:bool}
impl AirDeath{
 pub fn prepare(ctx:&MonsterContext<'_>)->Option<Self>{
  let status=unsafe{read::<u32>(ctx.actor_address(),5160)}?;
  let vertical=unsafe{read::<f32>(status,20)}?;
  let p=ctx.simulation_position();let floor=ctx.character().floor_at(p)?;
  if ctx.rule_state().move_mode!=1||!vertical.is_finite()||!p.iter().all(|n|n.is_finite())||!floor.is_finite()||p[1]<floor{return None}
  Some(Self{velocity:(2.*vertical).min(-50.),subtick:0.,stage:0,seen:false})
 }
 pub fn start(&mut self,ctx:&mut MonsterContext<'_>)->bool{
  if ctx.rule_state().move_mode!=1{return false}
  reset_motion(ctx);ctx.set_motion_speed(1.);ctx.play_clip_blended(64,0,0.);true
 }
 pub fn tick(&mut self,ctx:&mut MonsterContext<'_>)->bool{
  if self.stage==1{return exact_end(ctx,65)}
  if self.stage!=0||ctx.rule_state().move_mode!=1{return false}
  let ch=ctx.character();if ch.packed_motion()!=64{if self.seen{self.stage=2}return false}self.seen=true;
  let dt=ch.scene_frames();if !dt.is_finite()||dt<0.{return false}
  let mut pos=ctx.simulation_position();let Some(floor)=ch.floor_at(pos)else{return false};
  if !pos.iter().all(|x|x.is_finite())||!floor.is_finite(){return false}
  let n=self.subtick+dt*0.5;if !n.is_finite()||n>u32::MAX as f32{return false}
  let steps=n as u32;self.subtick=n-steps as f32;
  // Arithmetic sum of source velocity then velocity += -10 per tick.
  let count=steps as f32;
  let y=pos[1]+count*self.velocity-5.*count*(count-1.);if !y.is_finite(){return false}
  self.velocity-=10.*count;pos[1]=y.max(floor);
  // Accepted native death pose is local on each console; this does not provide AI ownership.
  ctx.set_motion_position(pos);if ctx.simulation_position()!=pos{return false}
  if y<=floor{
   if !ctx.set_flying(false)||ctx.rule_state().move_mode!=0{return false}
   reset_motion(ctx);ctx.play_clip_blended(65,0,0.);self.stage=1;
  }
  false
 }
}
