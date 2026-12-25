//! Exact original st343 4:5, anchored to the locally owned accepted 10:8.
use mhgu_sdk::monster::{ActionId, context::MonsterContext};
use crate::{landing, rd, runtime};
include!("stagger_motion.rs");
#[derive(Clone,Copy)]
pub(super) struct Stagger {pub(super) lease:u32, time:f32, previous:f32, pose:[f32;3], yaw:u16,phase:u8}
pub(super) fn arm(ctx:&mut MonsterContext<'_>,lease:u32,p:[f32;3])->Option<Stagger>{
 if !p.into_iter().all(f32::is_finite)||!runtime::stagger_shape(ctx.actor_address()){
   return None
 }
 let st=unsafe{rd::<u32>(ctx.actor_address()+0x1428)};
 let phase=crate::native::source_phase(ctx.actor_address(),lease,st)?;
 if !landing::admit_neutral(ctx){return None}
 ctx.play_clip(92,0);
 (ctx.character().packed_motion()==92).then_some(Stagger{lease,time:0.,previous:0.,pose:p,yaw:ctx.yaw(),phase})
}
impl Stagger {
 pub(super) fn step(&mut self,ctx:&mut MonsterContext<'_>)->bool{
  let st=unsafe{rd::<u32>(ctx.actor_address()+0x1428)};
  let c=ctx.character();let q=c.motion_frame();let dt=c.scene_frames();
  if st==0||unsafe{rd::<u8>(st+442)}!=1||crate::native::source_phase(ctx.actor_address(),self.lease,st)!=Some(self.phase)||
     ctx.yaw()!=self.yaw||!crate::native::same_driver(ctx.current_action(),ActionId::new(0,0))||
     c.packed_motion()!=92||!dt.is_finite()||!q.frame.is_finite()||!q.next.is_finite()||
     q.frame>q.next||q.next<self.previous||q.next>248.||self.time>=250.{return false}
  if dt<=0.{return true}
  if q.next>self.previous {
     // Normal advancement follows the actual native animator interval, not
     // the number of times damage/dispatch notifications reach this observer.
     self.time=q.next;self.previous=q.next;
  } else {
     let prior_end=unsafe{rd::<u8>(ctx.actor_address()+0x4b8)}&4!=0;
     if !q.ended||q.frame!=248.||q.next!=248.||!prior_end{return true}
     // Native engine's two post-sample hold intervals, after the proven
     // previous-ended bit. The effect dispatch calls this once per live tick.
     self.time=(self.time+dt).min(250.);
  }
  let i=self.time as usize;
  let t=self.time-i as f32;
  let [a,b]=STEPS[i];
  let [aa,bb]=STEPS[(i+1).min(250)];
  let x=a+(aa-a)*t;
  let z=b+(bb-b)*t;
  // Exact original quarter-turn comparison uses a stock 16-bit turn. Carrier
  // translation is already stripped from just this clip in the matched LMT.
  let yaw=f32::from(self.yaw)*(core::f32::consts::TAU/65536.);
  let (sin,cos)=(libm::sinf(yaw),libm::cosf(yaw));
  let mut p=[self.pose[0]+(cos*x+sin*z),self.pose[1],self.pose[2]+(cos*z-sin*x)];
  if self.time>=250.&&q.ended&&q.next==248. {
    // Source ground check belongs to the first 2:2 update, not to clip 92.
    // Do not decrement outside the strict box or if the deck cannot be found.
    if landing::in_box(p){
       if let Some(y)=landing::floor(ctx,p) {
          if p[1]>y {p[1]=(p[1]-10.).max(y);}
       }
    }
    ctx.set_motion_position(p);
    ctx.play_clip(11,0);
    return ctx.character().packed_motion()==11
  }
  ctx.set_motion_position(p);
  true
 }
 pub(super) fn active(&self)->bool {self.time<250.}
}
