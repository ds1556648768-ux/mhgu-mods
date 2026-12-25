//! Original 3:54 deck sweep (10D13300). Root data comes from paired
//! source MOT IDs; optional effects and hitboxes are not approximated here.
use crate::{original_turn::{Delta,Turn},runtime};
#[derive(Clone,Copy)]
enum Leg { Turn{t:Turn,again:bool}, Enter, Forward, Curl, Exit, Select }
#[derive(Clone,Copy)]
pub(super) struct Sweep { leg:Leg, range:f32 }
pub(super) enum Cue { Wait, Facing(u16), Play(u16), Select }
impl Sweep {
 fn turn(self,at:[f32;3],yaw:u16,again:bool)->Option<(Self,u16)>{
  if !at.into_iter().all(f32::is_finite){return None}
  let delta=[7985.-at[0],(if again{9000.}else{0.})-at[2]];
  let t=Turn::new(runtime::heading(delta[0],delta[1]),yaw,1.,0);
  Some((Self{leg:Leg::Turn{t,again},range:if again{self.range}else{libm::hypotf(delta[0],delta[1])}},t.clip))
 }
 pub(super) fn start(at:[f32;3],yaw:u16)->Option<(Self,u16)>{
  Self{leg:Leg::Select,range:0.}.turn(at,yaw,false)
 }
 pub(super) fn next(&mut self,clip:u16,previous:f32,frame:f32,ended:bool,advanced:bool,
                    at:[f32;3],yaw:u16,forward:f32)->Option<Cue>{
  match self.leg {
   Leg::Turn{mut t,again} if clip==t.clip=>{
    let event=t.step(yaw,frame,ended);self.leg=Leg::Turn{t,again};
    Some(match event{
      Delta::Wait=>Cue::Wait,Delta::Facing(a)=>Cue::Facing(a),Delta::Play(k)=>Cue::Play(k),
      Delta::Complete=>if again{self.leg=Leg::Exit;Cue::Play(53)}else{self.leg=Leg::Enter;Cue::Play(105)},
      Delta::Reject=>return None,
    })
   }
   Leg::Enter if clip==105&&frame<=106.=>{
    if ended&&frame==106.{self.leg=Leg::Forward;Some(Cue::Play(106))}else{Some(Cue::Wait)}
   }
   Leg::Forward if clip==106&&frame<=60.=>{
    if advanced{self.range-=forward}
    if self.range<0.{self.leg=Leg::Curl;Some(Cue::Play(107))}else{Some(Cue::Wait)}
   }
   Leg::Curl if clip==107&&frame<=252.=>{
    if ended&&frame==252.{let (next,k)=self.turn(at,yaw,true)?;*self=next;Some(Cue::Play(k))}
    else{
      let ticks=crate::original_turn::source_window_ticks(previous,frame,40.,80.);
      if ticks>0{Some(Cue::Facing(yaw.wrapping_add(0x666u16.wrapping_mul(ticks))))}
      else{Some(Cue::Wait)}
    }
   }
   Leg::Exit if clip==53&&frame<=330.=>{
    if ended&&frame==330.{self.leg=Leg::Select}
    Some(Cue::Wait)
   }
   Leg::Select if clip==53&&frame==330.&&ended=>Some(Cue::Select),
   _=>None,
  }
 }
}


#[cfg(feature="formal-original-deck")]
impl Sweep{
 pub(super) fn checkpoint(self)->Option<[u32;5]>{
  let (leg,t)=match self.leg{Leg::Turn{t,again}=>(u32::from(again),t.formation_checkpoint()?),Leg::Enter=>(2,[0;3]),Leg::Forward=>(3,[0;3]),Leg::Curl=>(4,[0;3]),Leg::Exit=>(5,[0;3]),Leg::Select=>(6,[0;3])};
  self.range.is_finite().then_some([leg,self.range.to_bits(),t[0],t[1],t[2]])
 }
 pub(super) fn restore(w:[u32;5],clip:u16)->Option<Self>{
  let range=f32::from_bits(w[1]);if !range.is_finite(){return None}
  let leg=match w[0]{0|1=>{let t=Turn::formation_restore([w[2],w[3],w[4]])?;if t.clip!=clip{return None}Leg::Turn{t,again:w[0]==1}},
    2 if clip==105=>Leg::Enter,3 if clip==106=>Leg::Forward,4 if clip==107=>Leg::Curl,5 if clip==53=>Leg::Exit,6 if clip==53=>Leg::Select,_=>return None};
  Some(Self{leg,range})
 }
}
