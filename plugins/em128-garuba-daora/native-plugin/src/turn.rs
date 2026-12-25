//! Actual source controllers 81AA9C46/81AA9D88 (target/reverse yaw),
//! 81AAA448/81693272 (fixed 90-degree source sweep).
//! Original motion samples are 60Hz, source updates are 30Hz. The source
//! unmodified source actor factor 1.0 is used (816A12B0; 8173D710); no guessed
//! exotic source speed modifiers or custom secondary reactions are enabled.
use mhgu_sdk::{geometry::Angle,monster::context::MonsterContext};
use garuba_native_control::{Action,source_turn_motion};
#[derive(Clone,Copy)]
pub struct Turn {row:u16,kind:Kind,target:u16,sign:i16,step:u16,start:f32,end:f32,next:Option<f32>,finished:bool,seen:bool,last:f32}
#[derive(Clone,Copy,PartialEq,Eq)]enum Kind{Target,Fixed}
impl Turn {
 pub fn target(ctx:&MonsterContext<'_>,action:Action,speed:f32)->Option<Self>{
  let yaw=ctx.yaw();let actual=ctx.target_yaw()?.units();let reverse=action==Action(1,4);
  let target=actual.wrapping_add(if reverse{0x8000}else{0});let diff=target.wrapping_sub(yaw);
  let magnitude=if diff>0x8000{0u16.wrapping_sub(diff)}else{diff};
  let step=(f32::from(magnitude)/19.0*speed) as u16;
  Some(Self{row:u16::from(source_turn_motion(yaw,actual,reverse)),kind:Kind::Target,target,sign:if diff>=0x8000{-1}else{1},step,start:16.,end:54.,next:None,finished:false,seen:false,last:-1.})
 }
 pub fn fixed(action:Action,row:u16)->Option<Self>{
  let sign=if action==Action(3,1){1}else if action==Action(3,2){-1}else{return None};
  Some(Self{row,kind:Kind::Fixed,target:0,sign,step:0,start:40.,end:60.,next:None,finished:false,seen:false,last:-1.})
 }
 pub fn row(self)->u16{self.row}
 pub fn done(self)->bool{self.finished}
 /// Native frame interval is actual readback and remains bound to the selected
 /// source controller. Repeated/rewound or blend-blocked samples never turn twice.
 pub fn tick(&mut self,ctx:&mut MonsterContext<'_>,speed:f32)->bool{
  let ch=ctx.character();let f=ch.motion_frame();if ch.packed_motion()!=self.row{return !self.seen}
  let yaw=ctx.yaw();self.seen=true;if ![f.frame,f.next,f.end,f.blend,speed].iter().all(|x|x.is_finite())||speed<=0.||f.frame<self.last||f.next<f.frame{return false}self.last=f.frame;
  if self.finished||f.blend!=0.{return true}
  if self.next.is_none(){
   // 81733142 fixed branch: one real crossing captures yaw at the start.
   // Target branch uses 8173331C (threshold reached), with target already snapshotted.
   if self.kind==Kind::Fixed{
    if !(f.frame<=self.start&&f.next>self.start){return f.frame<=self.start;}
    // Source negative angle uses float +0.5 then VCVT truncates toward zero.
    self.target=yaw.wrapping_add(if self.sign>0{16384}else{(-16383i16) as u16});
   }else if f.next<=self.start{return true}
   self.next=Some(self.start.max(f.frame));
  }
  let Some(mut p)=self.next else{return false};let mut yaw=yaw;
  let stride=2.*speed;let mut count=0;
  while p<f.next&&!self.finished{
   count+=1;if count>256{return false}
   let diff=self.target.wrapping_sub(yaw);
   match self.kind{
    Kind::Target=>{
     // Source target controller uses unsigned diff<step, then at F54 snaps exactly.
     if diff<self.step||p>=self.end{yaw=self.target;self.finished=true;}
     else{yaw=yaw.wrapping_add((i32::from(self.sign)*i32::from(self.step)) as u16);}
    }
    Kind::Fixed=>{
     let angle=if self.sign>0{16384.}else{16383.};let step=(angle/10.*speed) as u16;
     // 81693396 retains first captured target; stops at source F62, and clamps
     // the shortest remaining distance only when it is strictly smaller than step.
     let left=if diff>0x8000{0u16.wrapping_sub(diff)}else{diff};
     if p>=self.end+2.{self.finished=true;}
     else if left<step{yaw=self.target;self.finished=true;}
     else{yaw=yaw.wrapping_add((i32::from(self.sign)*i32::from(step)) as u16);if yaw==self.target{self.finished=true;}}
    }
   }
   p+=stride;
  }
  self.next=Some(p);ctx.set_yaw(Angle::from_units(yaw));true
 }
}
