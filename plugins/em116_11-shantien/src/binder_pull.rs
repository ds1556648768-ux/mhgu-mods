//! Original st343 class-95 -> 6:4/5/6 -> landing / flight behavior,
//! confined to the armed cloud fixture. The read-only native quest HUD
//! and camera both derive from the same receipt without owning its clock.
use mhgu_sdk::{geometry::Angle,monster::{ActionId,TransitionMode,context::MonsterContext},
    service::on_game_thread,sync::Shared,weapon::style::input::Buttons};
use crate::{binder,binder_pouch,landing,native,rd,SESSION_MAGIC};

#[cfg(feature="formal-original-deck")] #[path="binder_pull_network.rs"] pub(crate) mod net;
const DRAG_CLOCK:i32=176;
const SUCCESS_DURATION:i32=181;
const FAILURE_DURATION:i32=191;
const SOLO_TARGET:u32=32;
const LAND_HOLD:i32=120; // 10D152F6 stores 0x78; 10D15294..9B decrements each original 30-Hz update.
// Literally the loaded body bank's quantizer and 351 u16x4 encodings, copied
// unchanged from M154/bone255. Never sample arbitrary native resource memory.
const DRAG_ROOT:&[u8;2840]=include_bytes!("binder_drag154.root");
const DRAG_ORIGIN:[f32;3]=[4869.,0.,4309.];
const WIN_ORIGIN:[f32;3]=[7882.,0.,3823.];
const FAIL_ORIGIN:[f32;3]=[1920.,0.,3044.];
const SUCCESS_POINT:[f32;3]=[7963.,0.,9630.]; // read original 4:7 room descriptor
const FAIL_BORN:[f32;3]=[7950.,0.,8960.]; // original 6:6 release point
const IDLE:ActionId=ActionId::new(0,0);
#[derive(Clone,Copy,PartialEq,Eq)]
#[repr(u8)]
enum State { Empty,Pull,WantWin,WantFail,Success,Failure,Land,Down,Grounded,Escaped,Release,Cancelled,Rise }
#[derive(Clone,Copy)]
struct Track { lease:u32,actor:u32,hunter:u32,serial:u32,state:State,
    carry:f32,clock:i32,gauge:u32,retry:u32,stage_tick:u32,last_input:u32,
    pending_input:Option<bool>,previous_held:u16,previous_axes:u8,using_native:bool,phase:u8,floor:f32,playback:u16,last_pose:f32,land_committed:bool }
const EMPTY:Track=Track{lease:0,actor:0,hunter:0,serial:0,state:State::Empty,carry:0.,clock:0,gauge:0,retry:0,stage_tick:0,
 last_input:0,pending_input:None,previous_held:0,previous_axes:0,using_native:false,phase:0,floor:0.,playback:0,last_pose:0.,land_committed:false};
static PULL:Shared<Track>=Shared::new(EMPTY);

pub(super) fn clear(lease:u32){ #[cfg(feature="formal-original-deck")] net::clear_owner(lease);PULL.with(|v|if v.lease==lease{*v=EMPTY}); }
pub(super) fn interrupted(actor:u32,lease:u32)->bool {
 let s=PULL.with(|v|*v);
 if s.lease==lease&&s.actor==actor&&matches!(s.state,State::Pull|State::WantWin|State::WantFail|State::Success|State::Failure|State::Land|State::Down|State::Release|State::Rise){
    binder::finish_pull(lease,s.serial);
    PULL.with(|v|{v.pending_input=None;v.state=State::Cancelled;});
    return true
 }
 false
}
#[derive(Clone,Copy,PartialEq,Eq)]
enum Admission{Accepted,Pending,Lost}
// R141 confirmed native GU AFF40 -> AFDA4 refusal before restart. A matching
// packed slot alone is NOT a fresh playback, particularly original M154 retry.
#[inline(never)]
fn play(ctx:&mut MonsterContext<'_>,s:&mut Track,clip:u16,speed:f32)->Admission{
 let before=ctx.character().packed_motion();let q=ctx.character().motion_frame();
 ctx.play_clip(clip,0);
 let now=ctx.character().packed_motion();let next=ctx.character().motion_frame();
 if now!=clip {return if now==before{Admission::Pending}else{Admission::Lost}}
 if !next.frame.is_finite()||!next.next.is_finite()||next.frame<0.{return Admission::Lost}
 if now==before&&(!q.frame.is_finite()||next.frame>=q.frame&&!(q.ended&&!next.ended)){
   return Admission::Pending
 }
 ctx.set_motion_speed(speed);
 s.playback=clip;s.last_pose=next.frame;Admission::Accepted
}
// Readable Frontier HD 10D172FE/10D17621/10D1783B: the event camera and
// all three animation channels use the same fixed world origin and zero yaw.
// Select the real clip before moving. This is never evaluated for a missed shot.
fn stage_film(ctx:&mut MonsterContext<'_>,s:&mut Track,clip:u16,origin:[f32;3])->Admission{
 let accepted=play(ctx,s,clip,if clip==154&&s.clock<0{0.}else{1.});
 if accepted!=Admission::Accepted{return accepted}
 ctx.set_yaw(Angle::from_units(0));
 ctx.set_motion_position(origin);
 let p=ctx.simulation_position();
 let accepted=p==origin&&ctx.yaw()==0;
 #[cfg(feature="formal-original-deck")]
 if accepted{crate::original_motion_fx::restart_binder_film(ctx,s.lease,clip);}
 forge::log::prelude::info!("T156 R142 binder film actor clip={} serial={} origin={:?} accepted={}",clip,s.serial,p,accepted);
 if accepted{Admission::Accepted}else{Admission::Lost}
}
// Do not advance source age, burn a retry or consume a latched input while
// the genuine native motion request remains unaccepted. The next actual
// callback may retry while the same owner/clip and collision receipt live.
fn defer_tick(s:&mut Track,edge:bool){
 s.stage_tick=s.stage_tick.saturating_sub(1);
 s.carry=0.;
 if s.state==State::Pull{s.pending_input=Some(s.pending_input==Some(true)||edge);}
}
// The team converter neutralizes the root child and emits world displacement
// on bone255. M154 moves >8,000 world units here; M155/156 have constant
// zero bone255 and must retain their ordinary animated skeletal translation.
fn drag_root(component:usize,frame:usize)->f32{
 let at=32+8*frame+2*component;
 f32::from(u16::from_le_bytes([DRAG_ROOT[at],DRAG_ROOT[at+1]]))
}
fn drag_pose(ctx:&mut MonsterContext<'_>)->bool{
 let f=ctx.character().motion_sample();
 if !f.is_finite()||!(0. ..=350.).contains(&f){return false}
 let i=f as usize;let next=(i+1).min(350);let fraction=f-i as f32;
 let mut p=DRAG_ORIGIN;
 for j in [0,2]{
  let o=4*j;
  let range=f32::from_le_bytes([DRAG_ROOT[o],DRAG_ROOT[o+1],DRAG_ROOT[o+2],DRAG_ROOT[o+3]]);
  let a=drag_root(j,i);let b=drag_root(j,next);
  // Differences relative to key zero cancel the encoded minimum and preserve
  // the exact original anchor even when quantization represents zero inexactly.
  p[j]+=((a-drag_root(j,0))+(b-a)*fraction)*(range/65535.);
 }
 ctx.set_motion_position(p);
 ctx.simulation_position()==p
}
fn rise_facing(ctx:&mut MonsterContext<'_>){
 // 10D15229 -> 1084D3C0 (60,120,-0x4000,0), unmodified B20=1:
 // truncate 16384 / ((120-60)*0.5) = 546 units per source tick,
 // then clamp to native target. Independent of duplicate GU callbacks.
 let f=ctx.character().motion_sample();
 if !f.is_finite()||f<60.{return}
 let n=((f-60.)*0.5) as u32+1;
 let moved=(n.min(31)*546).min(16384);
 ctx.set_yaw(Angle::from_units(0u16.wrapping_sub(moved as u16)));
}
fn take_input(t:&mut Track)->Option<bool>{ t.pending_input.take() }

/// Cloud input-dispatch seam: once per logical tick, using GU's existing
/// native button banks. No hardcoded physical button or in-game registration.
/// Multiple newly pressed buttons count as one aggregate edge as in 108f5460.
#[unsafe(no_mangle)]
pub extern "C" fn shantien_binder_lab_input(actor:u32,abi:u32,tick:u32)->u32 {
 if !on_game_thread()||abi!=SESSION_MAGIC||!binder_pouch::in_use(actor){return 0}
 let Some((lease,hunter,_))=native::binder_scope(actor)else{return 0};
 let d=unsafe{rd::<f32>(actor+28)};
 if d!=1.0{return 0} // authored logical-tick fixture; GU real pacing not yet bound
 PULL.with(|s|{
  if s.actor!=actor||s.lease!=lease||s.hunter!=hunter||s.pending_input.is_some()||
      !matches!(s.state,State::Pull|State::WantWin|State::WantFail|State::Success|State::Failure|State::Land|State::Down|State::Release|State::Rise)||
      s.using_native||s.last_input.checked_add(1)!=Some(tick){return 0}
  let pad=unsafe{Buttons::native(hunter)};
  s.pending_input=Some(pad.pressed&pad.held&!s.previous_held!=0);
  s.previous_held=pad.held;
  s.last_input=tick;1
 })
}

fn direction_mask(angle:u16,strength:i16)->u8{
 if strength<=0{return 0}
 let f=f32::from(angle)*(core::f32::consts::TAU/65536.);
 let m=f32::from(strength);
 let x=libm::roundf(libm::cosf(f)*m) as i32;
 let y=libm::roundf(libm::sinf(f)*m) as i32;
 // Authored HD accepts either Cartesian magnitude >= 64, then raises
 // sign bits for both axes; it is not an eight-way-sector switch.
 if x.abs().max(y.abs())<64{return 0}
 u8::from(x>0)|u8::from(x<0)<<1|u8::from(y<0)<<2|u8::from(y>0)<<3
}
fn axes_now(hunter:u32)->u8{
 let a0=unsafe{rd::<u16>(hunter+0x140c)};
 let a1=unsafe{rd::<u16>(hunter+0x140e)};
 let m0=unsafe{rd::<i16>(hunter+0x1410)};
 let m1=unsafe{rd::<i16>(hunter+0x1412)};
 direction_mask(a0,m0)|direction_mask(a1,m1)<<4
}
pub(super) fn native_input(actor:u32,hunter:u32,lease:u32){

 let pad=unsafe{Buttons::native(hunter)};
 let axes=axes_now(hunter);
 PULL.with(|s|{
  if s.actor!=actor||s.lease!=lease||s.hunter!=hunter||
     !matches!(s.state,State::Pull|State::WantWin|State::WantFail|State::Success|State::Failure|State::Land|State::Down|State::Release|State::Rise){return}
  s.pending_input=Some(s.pending_input==Some(true)||(pad.pressed&pad.held&!s.previous_held)!=0||(axes&!s.previous_axes)!=0);
  s.previous_held=pad.held;s.previous_axes=axes;s.using_native=true;
  s.last_input=s.last_input.saturating_add(1);
 });
}
#[unsafe(no_mangle)]
pub extern "C" fn shantien_binder_lab_pull_read(actor:u32,abi:u32,what:u32)->u32{
 if !on_game_thread()||abi!=SESSION_MAGIC{return 0}
 let Some((lease,hunter,_))=native::binder_scope(actor)else{return 0};
 PULL.with(|s|if s.actor!=actor||s.lease!=lease||s.hunter!=hunter{0}else{match what{
  0=>s.state as u32,1=>s.gauge,2=>s.retry,3=>s.clock as u32,4=>s.stage_tick,5=>s.serial,6=>s.playback.into(),7=>s.phase.into(),
  _=>0,
 }})
}
/// Read-only HUD source. Zero means no current meter; other values encode
/// a visible meter in bit 31, then target and accumulated source count.
#[unsafe(no_mangle)]
pub extern "C" fn shantien_binder_hud_value(actor:u32,abi:u32)->u32{
 if !on_game_thread()||abi!=SESSION_MAGIC{return 0}
 hud_sample(actor,None).map_or(0,|(count,total)|0x8000_0000|(u32::from(total)<<16)|u32::from(count))
}
pub(super) fn hud_sample_for(observer:u32)->Option<(u16,u16)>{
 #[cfg(feature="formal-original-deck")] if let Some(v)=net::hud(observer){return Some(v)}
 let actor=PULL.with(|s|s.actor);
 hud_sample(actor,Some(observer))
}
fn hud_sample(actor:u32,observer:Option<u32>)->Option<(u16,u16)>{
 let (lease,hunter,_)=native::binder_scope(actor)?;
 let s=PULL.with(|v|*v);
 if observer.is_some_and(|p|p!=hunter)||s.actor!=actor||s.lease!=lease||s.hunter!=hunter||
    s.state!=State::Pull||binder::pull_receipt(lease).is_none_or(|(_,serial)|serial!=s.serial){return None}
 Some((s.gauge.min(SOLO_TARGET) as u16,SOLO_TARGET as u16))
}
/// Pure presentation: no ticking, pending input, action or receipt changes.
pub(super) fn camera_sample_for(observer:u32)->Option<(usize,usize)>{
 #[cfg(feature="formal-original-deck")] if let Some(v)=net::camera(observer){return Some(v)}
 let s=PULL.with(|v|*v);
 let (lease,hunter,_)=native::binder_scope(s.actor)?;
 if hunter!=observer||s.hunter!=hunter||s.lease!=lease||
     binder::pull_receipt(lease).is_none_or(|(_,serial)|serial!=s.serial){return None}
 let clock=s.clock.max(0);
 match s.state {
  State::Pull|State::WantWin|State::WantFail=>Some((5,clock.min(DRAG_CLOCK-1) as usize)),
  // The original film controller relinquishes view at duration minus two;
  // control is left to R40's unchanged independently evaluated gameplay clock.
  State::Success if clock<SUCCESS_DURATION-2=>Some((6,clock as usize)),
  State::Failure if clock<FAILURE_DURATION-2=>Some((7,clock as usize)),
  _=>None,
 }
}
/// Same accepted grounded clip, same native owner, no rewind. Only used with
/// native 10:7 to let GU finish a real hit that did not replace presentation.
pub(super) fn same_ground_follow(ctx:&MonsterContext<'_>,lease:u32)->bool{
 let s=PULL.with(|v|*v);let c=ctx.character();let frame=c.motion_sample();
 let st=unsafe{rd::<u32>(ctx.actor_address()+0x1428)};
 s.actor==ctx.actor_address()&&s.lease==lease&&s.serial!=0&&
   matches!((s.state,s.playback),(State::Down,63)|(State::Rise,64))&&st!=0&&unsafe{rd::<u8>(st+442)}==0&&
   binder::pull_receipt(lease).is_some_and(|(_,serial)|serial==s.serial)&&
   c.packed_motion()==s.playback&&frame.is_finite()&&frame>=s.last_pose&&
   frame<=if s.playback==63{122.}else{278.}
}
#[cfg(feature="formal-original-deck")]
static EVENT_VIEW:Shared<(u32,u32,u32,u8,usize)>=Shared::new((0,0,0,0,0));
#[cfg(feature="formal-original-deck")]
pub(super) fn observed_view(film:usize,frame:usize){
 let s=PULL.with(|v|*v);
 if matches!((s.state,film),(State::Success,6)|(State::Failure,7))&&
    binder::pull_receipt(s.lease).is_some_and(|(_,n)|n==s.serial){
  EVENT_VIEW.with(|v|*v=(s.actor,s.lease,s.serial,film as u8,frame));
 }
}
fn film_released(s:&Track,film:u8,duration:i32)->bool{
 if s.clock<duration-2{return false}
 #[cfg(feature="formal-original-deck")]
 {EVENT_VIEW.with(|v|(v.0,v.1,v.2,v.3)==(s.actor,s.lease,s.serial,film)&&v.4 as i32>=duration-3)}
 #[cfg(not(feature="formal-original-deck"))]
 {let _=film;false}
}
pub(super) fn running(actor:u32,lease:u32)->bool{
 let s=PULL.with(|q|*q);
 (s.actor,s.lease)==(actor,lease)&&matches!(s.state,State::Pull|State::WantWin|State::WantFail|
   State::Success|State::Failure|State::Release|State::Land|State::Down|State::Rise)
}
pub(super) fn step(ctx:&mut MonsterContext<'_>,lease:u32)->bool{
 let actor=ctx.actor_address();
 if !cfg!(feature="formal-original-deck")&&!binder_pouch::in_use(actor){return false}
 #[cfg(feature="formal-original-deck")]
 let multiplayer=net::authority_hunter(ctx,lease);
 #[cfg(not(feature="formal-original-deck"))]
 let multiplayer:Option<u32>=None;
 let Some((k,hunter,_))=multiplayer.map(|h|(lease,h,1)).or_else(||native::binder_scope(actor))else{return false};
 if k!=lease{return false}
 let Some((_,serial))=binder::pull_receipt(lease)else{return false};
 let st=unsafe{rd::<u32>(actor+0x1428)};
 if st==0{return false}
 let mut s=PULL.with(|v|*v);
 let flying=unsafe{rd::<u8>(st+442)}==1;
 let Some(phase)=native::source_phase(actor,lease,st)else{return false};
 if s.serial!=serial||s.lease!=lease{
   if !matches!(phase,1|2)||!flying||!native::same_driver(ctx.current_action(),IDLE){
     binder::finish_pull(lease,serial);return false
   }
   let Some(y)=landing::floor(ctx,SUCCESS_POINT)else{binder::finish_pull(lease,serial);return false};
   if landing::floor(ctx,FAIL_BORN).is_none(){binder::finish_pull(lease,serial);return false}
   let request=ctx.request_action(IDLE,TransitionMode::Interrupt);
   if !native::same_driver(ctx.current_action(),IDLE){binder::finish_pull(lease,serial);return false}
   if !request{return true} // genuine receipt remains live; no successful start yet
   s=Track{lease,actor,hunter,serial,state:State::Pull,clock:-2,retry:2,phase,floor:y,
     previous_axes:axes_now(hunter),previous_held:unsafe{Buttons::native(hunter)}.held,..EMPTY};
   match stage_film(ctx,&mut s,154,DRAG_ORIGIN){
     Admission::Accepted=>{},
     Admission::Pending=>return true,
     Admission::Lost=>{binder::finish_pull(lease,serial);return false}
   }
   #[cfg(feature="formal-original-deck")]
   unsafe{crate::shantien_pilot_accepted_reaction(actor,lease);}
   forge::log::prelude::info!("T156 R47 pull start phase={} serial={}",phase,serial);
   crate::midphase_live::cancel(ctx,lease);
   // Scene/carrier choreography is separate from the read-only camera and
   // original success/failure handoff coordinates.
   PULL.with(|v|*v=s);
   #[cfg(feature="formal-original-deck")] if multiplayer.is_some(){net::publish(ctx,&s);}
   return true
 }
 let neutral=native::same_driver(ctx.current_action(),IDLE);
 let body_unchanged=ctx.current_action()==ActionId::new(10,7)&&same_ground_follow(ctx,lease);
 if (!neutral&&!body_unchanged)||phase!=s.phase||
    (!matches!(s.state,State::Down|State::Rise)&&!(s.state==State::Land&&s.land_committed)&&!flying)||ctx.character().packed_motion()!=s.playback {
    ctx.set_motion_speed(1.);
    interrupted(actor,lease);
    #[cfg(feature="formal-original-deck")] if multiplayer.is_some(){let t=PULL.with(|v|*v);net::publish(ctx,&t);}
    return false
 }
 if s.state==State::Pull&&s.playback==154&&!drag_pose(ctx){
    ctx.set_motion_speed(1.);interrupted(actor,lease);
    #[cfg(feature="formal-original-deck")] if multiplayer.is_some(){let t=PULL.with(|v|*v);net::publish(ctx,&t);}
    return false
 }
 if let Some(origin)=match (s.state,s.playback){
    (State::Success,155)=>Some(WIN_ORIGIN),(State::Failure,156)=>Some(FAIL_ORIGIN),_=>None
 }{
    // These two packed root tracks are constant-zero. Preserve authored
    // position through neutral-driver drift; facial/body pose still runs.
    ctx.set_yaw(Angle::from_units(0));ctx.set_motion_position(origin);
 }
 if s.state==State::Rise {rise_facing(ctx);}
 let dt=ctx.character().scene_frames();
 if !dt.is_finite()||dt<=0.{return true}
 #[cfg(feature="formal-original-deck")]
 {
   native_input(actor,hunter,lease);
   s=PULL.with(|v|*v);
 }
 // Frontier advances evcam / gauge / the grounded 4:7 timer on its 30-Hz
 // actor tick; GU scene_frames are 60-Hz pose units (two per source update).
 // native_input OR-latches BOTH GU samples until the source consumes once.
 s.last_pose=ctx.character().motion_sample();
 s.carry+=dt.min(4.)*0.5;
 let mut result=true;
 while s.carry>=1.{
 s.carry-=1.;
 let edge=take_input(&mut s).unwrap_or(false);
 s.stage_tick+=1;
 #[cfg(feature="formal-original-deck")] let target=if multiplayer.is_some(){net::target(ctx)}else{SOLO_TARGET};
 #[cfg(not(feature="formal-original-deck"))] let target=SOLO_TARGET;

 result=match s.state{
  State::Pull=>{
   s.clock=(s.clock+1).min(DRAG_CLOCK-1);
   if s.clock==0{ctx.set_motion_speed(1.);}
   if s.gauge>=target {s.retry=0;s.state=State::WantWin;}
   else if s.clock+1>=DRAG_CLOCK{
    if s.retry==0{s.state=State::WantFail;}
    else{
      // Original 6:4 replay uses the same M154 packed slot. A stale
      // terminal match must not spend one of the two original retry counts.
      let mut next=s;next.clock=0;next.retry-=1;
      match stage_film(ctx,&mut next,154,DRAG_ORIGIN){
       Admission::Accepted=>s=next,
       Admission::Pending=>{defer_tick(&mut s,edge);break},
       Admission::Lost=>{s=next;s.state=State::Cancelled;}
      }
    }
   }
   if multiplayer.is_none()&&s.state==State::Pull&&edge{s.gauge=(s.gauge+1).min(SOLO_TARGET);}
   #[cfg(feature="formal-original-deck")] if multiplayer.is_some()&&s.state==State::Pull{s.gauge=net::owner_input(ctx,&s,edge).min(target);}
   true
  },
  State::WantWin|State::WantFail=>{
    let win=s.state==State::WantWin;
    let mut next=s;next.clock=-2;next.state=if win{State::Success}else{State::Failure};
    let (k,origin)=if win{(155,WIN_ORIGIN)}else{(156,FAIL_ORIGIN)};
    match stage_film(ctx,&mut next,k,origin){
     Admission::Accepted=>s=next,
     Admission::Pending=>{defer_tick(&mut s,edge);break},
     Admission::Lost=>{s=next;s.state=State::Cancelled;}
    }
    true
  },
  State::Success|State::Failure=>{
    let win=s.state==State::Success;
    let duration=if win{SUCCESS_DURATION}else{FAILURE_DURATION};
    s.clock+=1;
    // Original success/failure ends on the first genuine motion completion
    // OR its native event film release after at least ten source updates.
    let updates=s.clock+2;
    if updates>=10&&(ctx.character().motion_ended()||film_released(&s,if win{6}else{7},duration)){
      if win {s.state=State::Land;}
      else{
       let pos=FAIL_BORN; // 10D17767 explicitly resets the original flight Y to zero.
       if landing::floor(ctx,pos).is_none(){s.state=State::Cancelled;}
       else{ctx.set_motion_position(pos);s.state=State::Release;}
      }
    }
    true
  },
  State::Release=>{
    // Native source changes action at tick 719. On tick 720 source 2:2
    // requests clip 11, 3:52 requests 50. Preserve the one-step handoff
    // rather than claiming the immediate final pose from the previous cut.
    if s.phase==2{
      ctx.set_motion_speed(1.);
      if crate::midphase_live::resume_formation(ctx,lease){s.state=State::Escaped;}
      else if ctx.character().packed_motion()==s.playback&&crate::midphase_live::binder_resume_pending(ctx,lease){defer_tick(&mut s,edge);break}
      else{s.state=State::Cancelled;}
    }else{
      match play(ctx,&mut s,11,1.){
       Admission::Accepted=>{s.state=State::Escaped;#[cfg(feature="formal-original-deck")] native::queue_deck(ctx);},
       Admission::Pending=>{defer_tick(&mut s,edge);break},
       Admission::Lost=>s.state=State::Cancelled,
      }
    }
    true
  },
  State::Land=>{
    // Re-evaluate the native deck at handoff, not a guessed floor. Contact
    // never lands the body earlier, and the failure branch never lands it.
    if !s.land_committed{
     if let Some(y)=landing::floor(ctx,SUCCESS_POINT){
      if (y-s.floor).abs()<0.01{
       if landing::native_mode_transition(ctx,st,false){
        ctx.set_yaw(Angle::from_units(0));ctx.set_motion_position([SUCCESS_POINT[0],y,SUCCESS_POINT[2]]);
        s.land_committed=ctx.simulation_position()==[SUCCESS_POINT[0],y,SUCCESS_POINT[2]]&&ctx.yaw()==0;
        if !s.land_committed{s.state=State::Cancelled;}
       }else if ctx.character().packed_motion()==s.playback&&unsafe{rd::<u32>(actor+0x1428)}==st&&unsafe{rd::<u8>(st+442)}==1{
        defer_tick(&mut s,edge);break
       }else{s.state=State::Cancelled;}
      }else{s.state=State::Cancelled;}
     }else{s.state=State::Cancelled;}
    }
    if s.land_committed&&s.state==State::Land{
     // Already accepted genuine native floor and mode; do not overwrite the
     // committed landing pose again while native M63 admission is pending.
     if unsafe{rd::<u32>(actor+0x1428)}!=st||unsafe{rd::<u8>(st+442)}!=0{s.state=State::Cancelled;}
     else{match play(ctx,&mut s,63,1.){
      Admission::Accepted=>{s.clock=0;s.state=State::Down;forge::log::prelude::info!("T156 R142 binder real deck contact serial={} source_hold=120",serial);},
      Admission::Pending=>{defer_tick(&mut s,edge);break},
      Admission::Lost=>s.state=State::Cancelled,
     }}
    }
    true
  },
  State::Down=>{
    s.clock=(s.clock+1).min(LAND_HOLD);
    if s.clock>=LAND_HOLD&&neutral {
      match play(ctx,&mut s,64,1.){
       Admission::Accepted=>{s.state=State::Rise;forge::log::prelude::info!("T156 R142 binder rise accepted serial={} source_ticks={}",serial,s.clock);},
       Admission::Pending=>{defer_tick(&mut s,edge);break},
       Admission::Lost=>s.state=State::Cancelled,
      }
    }
    true
  },
  State::Rise=>{
    // 10D1525F..10D1528B, original 4:7 remains owner through the M64
    // completion, not just its start; the native deck selector runs afterwards.
    if neutral&&ctx.character().motion_ended(){s.state=State::Grounded;}
    true
  },
  _=>false,
 };
 if matches!(s.state,State::Grounded|State::Escaped|State::Cancelled){
  forge::log::prelude::info!("T156 R47 pull end state={} gauge={} phase={}",s.state as u8,s.gauge,s.phase);
  binder::finish_pull(lease,serial);
  #[cfg(feature="formal-original-deck")]
  if s.state==State::Grounded{
    crate::midphase_live::binder_returned_to_ground(ctx,lease);
    if !native::selector_ready(ctx)&&ctx.emc_position().is_none(){ctx.resume_emc_at_state(0);}
    native::queue_deck(ctx);
  }
  if s.state==State::Cancelled{
    ctx.set_motion_speed(1.);
    let returned=landing::return_to_native_mode(ctx,lease,st,&[s.playback]);
    forge::log::prelude::warn!("T156 R71 binder cancelled actual recovery={} serial={}",returned,serial);
  }
  break
 }
 }
 PULL.with(|v|*v=s);
 #[cfg(feature="formal-original-deck")] if multiplayer.is_some(){net::publish(ctx,&s);}
 result
}

#[cfg(feature="formal-original-deck")]
pub(super) fn checkpoint_idle()->bool{PULL.with(|p|p.state==State::Empty)&&net::checkpoint_idle()}

#[cfg(feature="formal-original-deck")]
pub(super) fn settled_peer()->bool{PULL.with(|p|matches!(p.state,State::Empty|State::Grounded|State::Escaped|State::Cancelled)&&p.pending_input.is_none())&&net::settled_peer()}
