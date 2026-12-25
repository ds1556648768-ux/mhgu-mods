//! Shantien's proven rank-independent phase-0 low-health source route.
use mhgu_sdk::{geometry::Angle,monster::{ActionId,TransitionMode,context::MonsterContext},sync::Shared};
use crate::{landing,native,rd,runtime};
include!("phase_motion.rs");
#[derive(Clone,Copy)]
struct Phase{owner:u32,lease:u32,state:u8,last:f32,tick:f32,floor:f32}
const EMPTY:Phase=Phase{owner:0,lease:0,state:0,last:0.,tick:0.,floor:0.};
static STATE:Shared<Phase>=Shared::new(EMPTY);
#[cfg(feature="original-collapse-development")]
pub(super) fn camera_sample(observer:u32)->Option<(usize,usize)>{
 let s=STATE.with(|q|*q);
 if s.state!=1||s.tick>=398.||s.owner==0||s.lease==0{return None}
 let (_,lease,quest,desc,..)=crate::native::source_identity(s.owner)?;
 if lease!=s.lease||!crate::private_host::exact_armed(quest,desc){return None}
 let hunter=unsafe{mhgu_sdk::hunter::Hunter::local()}?;
 if hunter.actor_address()!=observer||hunter.area()!=1||!hunter.in_displayed_area()||
    unsafe{rd::<u8>(s.owner+0x1054)}!=1{return None}
 // Source 6:1 starts event camera #1 (201 poses), releases at count-2.
 // GU actor timeline samples the 30 Hz camera at half the motion clock.
 Some((1,(s.tick*0.5) as usize))
}
pub(super) fn reset(){STATE.with(|s|*s=EMPTY)}
pub(super) fn running(owner:u32,lease:u32)->bool{STATE.with(|s|s.owner==owner&&s.lease==lease&&matches!(s.state,1|2))}
pub(super) fn cancel(owner:u32,lease:u32){
 STATE.with(|s|if s.owner==owner&&s.lease==lease&&matches!(s.state,1|2){s.state=3;});
}
#[cfg(feature="formal-original-deck")]
pub(super) fn completed_entry(ctx:&MonsterContext<'_>,lease:u32)->bool{
 // Discovery and the end of the native EMC script can trail M57.
 // Leave the return pending until the selector can actually resume.
 if !native::selector_ready(ctx){return false}
 STATE.with(|s|{
   if (s.owner,s.lease,s.state)==(ctx.actor_address(),lease,4)&&ctx.character().packed_motion()==11 {
     s.state=3;true
   }else{false}
 })
}
fn position(time:f32,y:f32)->[f32;3]{
 let t=time.clamp(0.,164.);let n=t as usize;let a=EXIT_XZ[n];let b=EXIT_XZ[(n+1).min(164)];let f=t-n as f32;
 [a[0]+f*(b[0]-a[0]),y,a[1]+f*(b[1]-a[1])]
}
pub(super) fn tick(ctx:&mut MonsterContext<'_>,action:ActionId,lease:u32)->bool{
 let actor=ctx.actor_address();
 if !landing::profile(ctx,lease){return false}
 let mut s=STATE.with(|s|*s);
 if s.owner!=actor||s.lease!=lease{s=Phase{owner:actor,lease,..EMPTY}}
 let st=unsafe{rd::<u32>(actor+0x1428)};
 if st==0{return false}
 if s.state==0 {
   let(h,m)=ctx.health();
   // Source integer percent: 4050/5000 ==81, 4049/5000 ==80.
   if crate::midphase_core::target_phase(h,m).is_none_or(|next|next==0)||action.group>=10||
       unsafe{rd::<u8>(st+442)}!=0||native::source_phase(actor,lease,st)!=Some(0)||!runtime::phase_resources(actor){return false}
   let from=[7990.,0.,8750.];
   let Some(floor)=landing::floor(ctx,from) else{return false};
   if !ctx.request_action(ActionId::new(0,0),TransitionMode::Interrupt)||
      ctx.current_action()!=ActionId::new(0,0)||!ctx.set_flying(true){return false}
   ctx.set_yaw(Angle::from_units(0));ctx.set_simulation_position(from);ctx.play_clip(158,0);
   if ctx.character().packed_motion()!=158{return false}
   if !native::accept_source_entry(ctx,lease,st,native::SourceEntry::Takeoff80){return false}
   #[cfg(feature="original-collapse-development")]
   {crate::ambient_music::accepted(actor,lease,1);crate::binder_camera::install();}
   s.state=1;s.floor=floor;STATE.with(|out|*out=s);return true
 }
 if !matches!(s.state,1|2){return false}
 let c=ctx.character();let m=c.motion_frame();let d=c.scene_frames();
 if c.packed_motion()!=(if s.state==1{158}else{57})||unsafe{rd::<u8>(st+442)}!=1||
    !native::same_driver(action,ActionId::new(0,0))||!m.next.is_finite()||m.next<s.last||!d.is_finite(){
   cancel(actor,lease);return false
 }
 if d<=0.{return true}
 if s.state==1 {
   s.tick=(s.tick+d).min(402.);
   let flags=unsafe{rd::<u8>(actor+0x4b8)};
   if m.ended&&m.frame==400.&&m.next==400.&&flags&4!=0&&s.tick>=402. {
     ctx.set_motion_position(position(0.,s.floor));ctx.play_clip(57,0);
     if ctx.character().packed_motion()!=57{cancel(actor,lease);return false}
     s.state=2;s.last=0.;s.tick=0.;
   }else{s.last=m.next;}
 } else {
   // Callback is GU once-per-active simulation tick. The 164 authored
   // intervals include pre-roll, the 160 clip frames, and terminal motion.
   s.tick=(s.tick+d).min(164.);
   ctx.set_motion_position(position(s.tick,s.floor));s.last=m.next;
   if s.tick>=164.&&m.ended&&m.frame==160.&&m.next==m.frame {
     ctx.play_clip(11,0);
     if ctx.character().packed_motion()!=11{cancel(actor,lease);return false}
     s.state=if cfg!(feature="formal-original-deck"){4}else{3};
   }
 }
 STATE.with(|out|*out=s);true
}
