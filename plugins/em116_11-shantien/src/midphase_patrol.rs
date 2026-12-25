//! Original phase-2 3:52 six-point st343 patrol. Pure source state;
 //! position, authentic clip end and damage ownership remain in GU host.
use crate::{midphase_successors::{self as s,Patrol52,PatrolArrival},original_turn::{Turn,Delta},
            runtime::heading};

#[derive(Clone,Copy)]
enum Mode{Turn(Turn),Start,Travel,Reverse,Orbit}
#[derive(Clone,Copy)]
pub(super) struct Patrol{source:Patrol52,mode:Mode,target:[f32;3],remain:f32}
pub(super) struct Step{pub yaw:Option<u16>,pub clip:Option<u16>,pub end:bool}
const HOLD:Step=Step{yaw:None,clip:None,end:false};
fn leg(from:[f32;3],to:[f32;3],yaw:u16)->(u16,f32){
 let (x,z)=(to[0]-from[0],to[2]-from[2]);
 let distance=libm::hypotf(x,z);
 (if distance==0.{yaw}else{heading(x,z)},distance)
}
// PC 10D12C60 follows the shortest ring side with exact carry/snap
// behavior. At 0x8000 the clockwise branch wins.
fn steer(yaw:u16,target:u16)->u16{
 let delta=target.wrapping_sub(yaw);
 if delta<=0x8000{
   if delta<0xb6{target}else{yaw.wrapping_add(0xb6)}
 }else if delta>0xff4a{target}else{yaw.wrapping_sub(0xb6)}
}
impl Patrol{
 pub(super) fn begin(seed:u16,at:[f32;3],yaw:u16)->Option<(Self,u16)>{
  let mut source=Patrol52::new(seed);
  let target=source.next_target();let (aim,remain)=leg(at,target,yaw);
  if !remain.is_finite(){return None}
  let turn=Turn::new(aim,yaw,1.,0);
  let (mode,clip)=if s::patrol_turn_error(aim,yaw)>=s::FIRST_TURN_52{(Mode::Turn(turn),turn.clip)}else{(Mode::Start,165)};
  Some((Self{source,mode,target,remain},clip))
 }
 pub(super) fn step(&mut self,clip:u16,previous:f32,frame:f32,ended:bool,advanced:bool,wrap:bool,at:[f32;3],yaw:u16,dz:f32)->Option<Step>{
  if !at.into_iter().all(f32::is_finite)|| !frame.is_finite()||!dz.is_finite(){return None}
  let shot=|clip|Step{clip:Some(clip),..HOLD};
  match self.mode{
   Mode::Turn(mut t) if clip==t.clip=>{
    let cue=t.step(yaw,frame,ended);
    self.mode=Mode::Turn(t);
    match cue{
     Delta::Facing(a)=>Some(Step{yaw:Some(a),..HOLD}),
     Delta::Complete=>{self.mode=Mode::Start;Some(shot(165))},
     Delta::Play(v)=>Some(shot(v)),Delta::Wait=>Some(HOLD),Delta::Reject=>None,
    }
   }
   Mode::Start if clip==165&&frame<=58.=>{
    if ended&&frame==58.{self.mode=Mode::Travel;Some(shot(166))}else{Some(HOLD)}
   }
   Mode::Travel if clip==166&&frame<=60.=>{
    if !advanced{return Some(HOLD)}
    let (aim,_)=leg(at,self.target,yaw);
    // 10D12C60 turns 0xb6 per original logic update, not every GU
    // motion sample. At a 166 splice consume the outgoing endpoint once.
    let ticks=if wrap{
      crate::original_turn::source_window_ticks(previous,60.,0.,61.)+
      crate::original_turn::source_window_ticks(0.,frame,0.,61.)
    }else{crate::original_turn::source_window_ticks(previous,frame,0.,61.)};
    let mut new_yaw=yaw;
    for _ in 0..ticks {new_yaw=steer(new_yaw,aim);}
    self.remain-=dz;
    let mut out=Step{yaw:Some(new_yaw),..HOLD};
    match self.source.distance_consumed(self.remain){
     PatrolArrival::Wait=>(),
     PatrolArrival::Orbit=>{self.mode=Mode::Orbit;out.clip=Some(171);},
     PatrolArrival::More=>{
      // An original reverse is chosen against the previous leg BEFORE
      // the new target draw. Do not spend the two random draws early.
      if s::patrol_turn_error(aim,new_yaw)>=s::BETWEEN_LEGS_TURN_52 {
       self.mode=Mode::Reverse;out.clip=Some(168);
      }else{
       self.target=self.source.next_target();self.remain=leg(at,self.target,new_yaw).1;
      }
     }
    };
    Some(out)
   }
   Mode::Reverse if clip==168&&frame<=120.=>{
    let ticks=crate::original_turn::source_window_ticks(previous,frame,s::REVERSE_FRAMES_52[0],s::REVERSE_FRAMES_52[1]);
    let yaw=if ticks>0{Some(yaw.wrapping_add(s::REVERSE_STEP_52.wrapping_mul(ticks)))}else{None};
    if ended&&frame==120.{
     self.target=self.source.next_target();self.remain=leg(at,self.target,yaw.unwrap_or(0)).1;
     self.mode=Mode::Travel;
     Some(Step{yaw,clip:Some(166),..HOLD})
    }else{Some(Step{yaw,..HOLD})}
   }
   Mode::Orbit if clip==171&&frame<=160.=>{
     if ended&&frame==160.{return Some(Step{end:true,..HOLD})}
     let ticks=crate::original_turn::source_window_ticks(previous,frame,s::ORBIT_FRAMES[0],s::ORBIT_FRAMES[1]);
     let yaw=if ticks>0{Some(yaw.wrapping_add(s::ORBIT_STEP.wrapping_mul(ticks)))}else{None};
     Some(Step{yaw,..HOLD})
   }
   _=>None
  }
 }
}


#[cfg(feature="formal-original-deck")]
impl Patrol{
 pub(super) fn checkpoint(self)->Option<[u32;10]>{
  let [seed,legs]=self.source.checkpoint();let (mode,t)=match self.mode{Mode::Turn(t)=>(0,t.formation_checkpoint()?),Mode::Start=>(1,[0;3]),Mode::Travel=>(2,[0;3]),Mode::Reverse=>(3,[0;3]),Mode::Orbit=>(4,[0;3])};
  if !self.target.into_iter().all(f32::is_finite)||!self.remain.is_finite(){return None}
  Some([mode,seed,legs,self.target[0].to_bits(),self.target[1].to_bits(),self.target[2].to_bits(),self.remain.to_bits(),t[0],t[1],t[2]])
 }
 pub(super) fn restore(w:[u32;10],clip:u16)->Option<Self>{
  let source=Patrol52::restore([w[1],w[2]])?;let target=[w[3],w[4],w[5]].map(f32::from_bits);let remain=f32::from_bits(w[6]);
  if !target.into_iter().all(f32::is_finite)||!remain.is_finite(){return None}
  let mode=match w[0]{0=>{let t=Turn::formation_restore([w[7],w[8],w[9]])?;if t.clip!=clip{return None}Mode::Turn(t)},
    1 if clip==165=>Mode::Start,2 if clip==166=>Mode::Travel,3 if clip==168=>Mode::Reverse,4 if clip==171=>Mode::Orbit,_=>return None};
  Some(Self{source,mode,target,remain})
 }
}
