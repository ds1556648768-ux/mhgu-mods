//! Original HD em116 PAC 5/7 motion-event dispatch. The generated rows keep
//! original order, source MOT frames, FSKL tag, bank selector and all offsets.
//! No behavior / damage / action-selection authority.
extern crate alloc;
use alloc::vec::Vec;
use mhgu_sdk::{geometry::Angle,monster::{ActionId,context::MonsterContext},particle::{self,Anchor},sync::Shared};
use crate::ds_sdk::media::Units;
const ROWS:&[[u8;24]]=include_bytes!("original_motion_fx_rows.bin").as_chunks::<24>().0;
const DYNAMIC:&[[u8;6]]=include_bytes!("dynamic_motion_fx_windows.bin").as_chunks::<6>().0;
const SHAPES:&[[u8;6]]=include_bytes!("primary_voice_shape.bin").as_chunks::<6>().0;
#[inline] fn u16at(r:&[u8],i:usize)->u16{u16::from_le_bytes([r[i],r[i+1]])}
#[inline] fn f32at(r:&[u8],i:usize)->f32{f32::from_le_bytes([r[i],r[i+1],r[i+2],r[i+3]])}
type Owner=(u32,u32,u8);
type Key=(Owner,u32,u16);
#[derive(Clone,Copy)]
pub(super) struct Probe{key:Key,driver:(u8,u8),frame:f32,next:f32,end:f32,ended:bool,restart:u16,samples:u16,phase:u8}
struct Clock{key:Key,driver:(u8,u8),until:f32,last:f32,ended:bool,wrap:bool}
struct State{owner:Option<Owner>,clock:Option<Clock>,dynamic_tick:Option<u16>,ambient_tick:Option<u16>,stage_tick:Option<u16>,units:Vec<Units>}
static STATE:Shared<State>=Shared::new(State{owner:None,clock:None,dynamic_tick:None,ambient_tick:None,stage_tick:None,units:Vec::new()});
#[inline] fn driver(a:ActionId)->(u8,u8){(a.group,if a.group==0&&a.slot<=1{0}else{a.slot})}
#[path="motion_visual_peer.rs"] pub(super) mod peer;
pub(super) fn reset(){peer::clear_source();STATE.with(|s|{s.clock=None;s.dynamic_tick=None;s.ambient_tick=None;s.stage_tick=None;s.owner=None;s.units.clear();});}
/// The source binder may replay M154 without a driver/clip change. Its real
/// accepted stage_film call is the only owner allowed to rearm that attempt.
/// Preserve existing particles: their native layer lifetime is independent.
pub(super) fn restart_binder_film(ctx:&MonsterContext<'_>,lease:u32,clip:u16){
 if lease==0||!matches!(clip,154|155|156)||!ctx.locally_owned()||!ctx.in_active_area()||ctx.character().packed_motion()!=clip{return}
 let owner=(ctx.actor_address(),lease,ctx.character().area());
 STATE.with(|s|if s.owner==Some(owner){s.clock=None;});
}
pub(super) fn capture(ctx:&MonsterContext<'_>,lease:u32,action:ActionId,phase:u8)->Option<Probe>{
 let c=ctx.character();let actor=ctx.actor_address();
 if lease==0||!ctx.locally_owned()||!ctx.in_active_area()||!crate::volcano_fx::recovered_ready(){reset();return None}
 let owner=(actor,lease,c.area());
 STATE.with(|s|{
   if s.owner!=Some(owner){s.units.clear();s.clock=None;s.dynamic_tick=None;s.ambient_tick=None;s.stage_tick=None;s.owner=Some(owner);}
   // Native FX retirement may occur between frames. Keep only units still owned by FRT1.
   s.units.retain(Units::live);
 });
 let clip=c.packed_motion();let bank=unsafe{crate::rd::<u32>(actor+0xf04)};
 let key=(owner,bank,clip);
 let i=ROWS.partition_point(|r|u16at(r,0)<clip);
 let dyn_i=DYNAMIC.partition_point(|r|u16at(r,0)<clip);
 if bank==0||(ROWS.get(i).is_none_or(|r|u16at(r,0)!=clip)&&DYNAMIC.get(dyn_i).is_none_or(|r|u16at(r,0)!=clip)){STATE.with(|s|s.clock=None);return None}
 let shape=SHAPES.get(usize::from(clip))?;
 let tracks=u16at(shape,0);let samples=u16at(shape,2);let restart=u16at(shape,4);
 let q=c.motion_frame();let dt=c.scene_frames();let d=driver(action);
 if samples==0||tracks==0||!dt.is_finite()||dt<=0.||!q.frame.is_finite()||!q.next.is_finite()
    ||!q.end.is_finite()||!q.blend.is_finite()||q.blend>0.||q.frame<0.||q.next<0.
    ||q.frame>=f32::from(samples)||q.next>f32::from(samples)||q.next>q.end+1.||driver(ctx.current_action())!=d{return None}
 if q.next<q.frame&&(restart==u16::MAX||q.restart!=f32::from(restart)||q.next<q.restart){return None}
 if STATE.with(|s|s.clock.as_ref().is_none_or(|old|old.key!=key))
   &&!crate::runtime::primary_voice_shape(bank,clip,tracks,samples,restart){return None}
 Some(Probe{key,driver:d,frame:q.frame,next:q.next,end:q.end,ended:q.ended,restart,samples,phase})
}
fn anchor(ctx:&MonsterContext<'_>,joint:u16,flags:u16,offset:[f32;3])->Option<Anchor>{
 // PC 113CD130..244: bit 0 transforms the local displacement; otherwise
 // the coordinates are world XYZ added to the bone origin. Bit 3 snaps Y.
 // 113CED5F: bit 1 resamples the bone; 113CD260: bit 5 derives pitch/yaw.
 let c=ctx.character();let m=c.joint_transform(joint)?;
 if !m.iter().all(|x|x.is_finite())||!offset.iter().all(|x|x.is_finite()){return None}
 if flags&2!=0{
   let parent=c.particle_parent()?;
   // Original 81F4D5F6 bit1 resamples the live joint. 81F480A2 and
   // 81F4CB80 bit4 use the complete evaluated joint basis, not yaw alone.
   return Some(if flags&0x10!=0{Anchor::JointPose{parent,joint:joint as i16,offset:Some(offset)}}
    else if flags&0x20!=0{
      // 81F48AD2: birth-time forward-vector pitch/yaw, roll zero.
      // All admitted 0x23 film banks have independent native EFL birth delay 0.
      let [x,y,z]=[m[8],m[9],m[10]];let flat=libm::hypotf(x,z);
      if flat<=f32::EPSILON&&y.abs()<=f32::EPSILON{return None}
      let angles=[libm::atan2f(-y,flat),libm::atan2f(x,z),0.].map(|r|Angle::from_radians(r).units());
      Anchor::JointAngles{parent,joint:joint as i16,offset:Some(offset),angles}
    }else{Anchor::Joint{parent,joint:joint as i16,offset:Some(offset)}});
 }
 let mut p=if flags&1!=0{particle::transform_offset(&m,offset)}
           else{core::array::from_fn(|i|m[12+i]+offset[i])};
 if flags&8!=0{p[1]=c.floor_at(p)?;}
 if !p.iter().all(|v|v.is_finite()){return None}
 if flags&0x20!=0{
   let [x,y,z]=[m[8],m[9],m[10]];let flat=libm::hypotf(x,z);
   if flat<=f32::EPSILON&&y.abs()<=f32::EPSILON{return None}
   let a=[libm::atan2f(-y,flat),libm::atan2f(x,z),0.].map(|r|Angle::from_radians(r).units());
   Some(Anchor::RotatedWorld(p,a))
 }else{Some(Anchor::World(p,0))}
}
pub(super) fn consume(ctx:&MonsterContext<'_>,p:Probe,phase:u8){
 let c=ctx.character();let q=c.motion_frame();let (owner,bank,clip)=p.key;
 if phase!=p.phase||ctx.actor_address()!=owner.0||!ctx.locally_owned()||!ctx.in_active_area()||c.area()!=owner.2
   ||c.packed_motion()!=clip||unsafe{crate::rd::<u32>(owner.0+0xf04)}!=bank
   ||driver(ctx.current_action())!=p.driver||q.frame!=p.frame||q.next!=p.next||q.end!=p.end
   ||q.ended!=p.ended||!q.blend.is_finite()||q.blend>0.{return}
 // PC +0x204 == 0 is the non-blending motion slot. Dynamic callbacks
 // run at the actual source tick even when the discrete pose window is held.
 dynamic(ctx,p);
 stage_program(ctx,p);
 let window=STATE.with(|s|{
   if s.owner!=Some(owner){return None}
   if s.clock.as_ref().is_none_or(|v|v.key!=p.key){
      s.clock=Some(Clock{key:p.key,driver:p.driver,until:p.frame,last:p.frame,ended:false,wrap:false});
   }
   let v=s.clock.as_mut()?;
   if p.frame<v.last{
     // Only native loop seam or authentic terminal/restart; do not replay
     // events after an artificial idle flash or held duplicate sample.
     if (v.wrap&&p.restart!=u16::MAX&&p.frame>=f32::from(p.restart))||
        ((v.ended||v.driver!=p.driver)&&p.frame==0.){v.until=p.frame}else{return None}
   }
   v.last=p.frame;v.ended=p.ended;v.driver=p.driver;v.wrap=p.next<p.frame;
   let to=if v.wrap{(p.end+1.).min(f32::from(p.samples))}else{p.next};
   let from=p.frame.max(v.until);if to<=from{return None}v.until=to;Some((from,to))
 });
 let Some((from,to))=window else{return};
 let i=ROWS.partition_point(|r|u16at(r,0)<clip);
 for (j,r) in ROWS[i..].iter().take_while(|r|u16at(*r,0)==clip).enumerate(){
   let frame=f32::from(u16at(r,2));if frame<from||frame>=to{continue}
   let joint=u16at(r,4);let route=usize::from(u16at(r,6));let flags=u16at(r,8);
   let offset=[f32at(r,12),f32at(r,16),f32at(r,20)];
   let stage=u16at(r,10)==1;if stage&&owner.2!=2{continue}
   let Some(a)=anchor(ctx,joint,flags,offset) else{continue};
   let units=unsafe{Units::track_for(owner.0,|cb|if stage{crate::volcano_fx::emit_stage_motion(route,a,cb)}else{crate::volcano_fx::emit_motion(route,a,cb)})};
   if let Some(u)=units{
      STATE.with(|s|if s.owner==Some(owner){s.units.push(u)});
      peer::source(ctx,owner.1,phase,(i+j)as u16,route as u8,frame,a);
   }
 }
}



/// Original PC 10D1C663 dispatch table -> 53 calls of 10D1B750.
/// Two adjacent calls in M178 have identical windows and both consume
/// the shared stream; do not deduplicate. Draw only the current evaluated
/// pose on a true source-world tick; never replay stale bone matrices.
#[inline(never)] fn dynamic(ctx:&MonsterContext<'_>,p:Probe){
 let (owner,_,clip)=p.key;
 let Some(stamp)=crate::source_visual_clock::native_clock()else{return};
 if p.phase>3{return}
 let phase2=p.phase==2;
 let i=DYNAMIC.partition_point(|r|u16at(r,0)<clip);
 if DYNAMIC.get(i).is_none_or(|r|u16at(r,0)!=clip){return}
 if !(if phase2{stamp.1%2==0}else{stamp.1%4==0}){return}
 let fresh=STATE.with(|s|{
  if s.owner!=Some(owner)||s.dynamic_tick==Some(stamp.1){false}
  else{s.dynamic_tick=Some(stamp.1);true}
 });
 if !fresh{return}
 crate::source_visual_clock::synchronise(stamp);
 for (j,r) in DYNAMIC[i..].iter().take_while(|r|u16at(*r,0)==clip).enumerate(){
  let from=f32::from(u16at(r,2));let to=f32::from(u16at(r,4));
  if !(from..to).contains(&p.frame){continue}
  // FSKL logical tags 0..60 are exactly GU native skeleton ordinals.
  // Source world emit, identity scale/orientation, no retained bone.
  let (bone,route)=if phase2 {
     let Some([b,r])=crate::source_visual_clock::draw::<2>()else{return};
     (b%61,if r&1!=0{8}else{9}) // original 1041:17 / 18
  }else{
     let Some([b])=crate::source_visual_clock::draw::<1>()else{return};
     (b%61,27) // original 1045:5
  };
  let Some(at)=ctx.character().joint_position(bone)else{continue};
  if !at.iter().all(|v|v.is_finite()){continue}
  let unit=unsafe{Units::track_for(owner.0,|cb|crate::volcano_fx::emit_motion(route,Anchor::World(at,0),cb))};
  if let Some(u)=unit{STATE.with(|s|if s.owner==Some(owner){s.units.push(u)});peer::source(ctx,owner.1,p.phase,0x400|(i+j)as u16,route as u8,p.frame,Anchor::World(at,0));}
 }
}


/// Source PC 10D1C5FB -> 10D1ABA0, normal live state branch.
/// The original group6:0 private actor clock and 822/842 window are
/// intentionally NOT treated as ordinary. Only the accepted normal owner
/// reaches this path. No catch-up on held/stale actor poses.
#[inline(never)]
pub(super) fn ordinary_ambient(ctx:&MonsterContext<'_>,lease:u32,phase:u8){
 let c=ctx.character();let owner=(ctx.actor_address(),lease,c.area());
 if phase>3||lease==0||ctx.health().0==0||!ctx.locally_owned()||!ctx.in_active_area()
    ||ctx.roster_slot().is_none()||!crate::formal_deck::actual_hunt(Some(c.area()))
    ||!crate::volcano_fx::recovered_ready()||!crate::runtime::ordinary_fx_owns(ctx,lease){return}
 let Some((_,tick))=crate::source_visual_clock::native_clock()else{return};
 if tick%15!=0&&!(phase==2&&tick%4==0){return}
 let fresh=STATE.with(|s|{if s.owner!=Some(owner)||s.ambient_tick==Some(tick){false}
   else{s.ambient_tick=Some(tick);true}});
 if !fresh{return}
 let Some(at)=c.joint_position(2)else{return};
 if !at.iter().all(|x|x.is_finite()){return}
 let routes=[(phase==2&&tick%4==0,71+usize::from((tick>>2)%3)),(tick%15==0,23)];
 for (enabled,route) in routes{
   if !enabled{continue}
   let unit=unsafe{Units::track_for(owner.0,|cb|crate::volcano_fx::emit_motion(route,Anchor::World(at,0),cb))};
   if let Some(u)=unit{STATE.with(|s|if s.owner==Some(owner){s.units.push(u)});peer::source(ctx,lease,phase,0x800|route as u16,route as u8,c.motion_frame().frame,Anchor::World(at,0));}
 }
}

// Original M1134 stage-local 5033:7/8. Source helper consumes the
// independent visual stream1 even if the stage bank is not registered.
// The rendered stage path is only st344. Native motion/source clock only.
#[inline(never)]
fn stage_program(ctx:&MonsterContext<'_>,p:Probe){
 if p.key.2!=134{return}
 let route=if (0.0..234.0).contains(&p.frame){15}
      else if (240.0..402.0).contains(&p.frame){16}else{return};
 let Some(stamp)=crate::source_visual_clock::native_clock()else{return};
 if stamp.1%6!=0{return}
 let owner=p.key.0;
 let fresh=STATE.with(|s|if s.owner==Some(owner)&&s.stage_tick!=Some(stamp.1){s.stage_tick=Some(stamp.1);true}else{false});
 if !fresh{return}
 crate::source_visual_clock::synchronise(stamp);
 let Some([r])=crate::source_visual_clock::draw::<1>()else{return};
 if owner.2!=2{return}
 let joint=if r&1==0{5}else{50};
 let Some(at)=ctx.character().joint_position(joint)else{return};
 if !at.iter().all(|x|x.is_finite()){return}
 let unit=unsafe{Units::track_for(owner.0,|cb|crate::volcano_fx::emit_stage_motion(route,Anchor::World(at,0),cb))};
 if let Some(u)=unit{STATE.with(|s|if s.owner==Some(owner){s.units.push(u)});peer::source(ctx,owner.1,p.phase,0xc00|route as u16,route as u8,p.frame,Anchor::World(at,0));}
}

pub(super) fn checkpoint_idle()->bool{STATE.with(|s|s.units.iter().all(|u|!u.live()))}


pub(super) fn checkpoint_for(ctx:&MonsterContext<'_>,lease:u32,room:u8)->Option<[u32;3]>{
 let owner=(ctx.actor_address(),lease,room);let key=(owner,unsafe{crate::rd::<u32>(owner.0+0xf04)},ctx.character().packed_motion());
 let (_,tick)=crate::source_visual_clock::native_clock()?;
 STATE.with(|s|{
  if s.units.iter().any(Units::live)||s.owner!=Some(owner){return None}
  let mut mask=u32::from(s.dynamic_tick==Some(tick))<<3|u32::from(s.ambient_tick==Some(tick))<<4|u32::from(s.stage_tick==Some(tick))<<5;
  if let Some(c)=s.clock.as_ref().filter(|c|c.key==key){
   if !c.until.is_finite()||!c.last.is_finite(){return None}
   mask|=1|u32::from(c.ended)<<1|u32::from(c.wrap)<<2;Some([mask,c.until.to_bits(),c.last.to_bits()])
  }else{Some([mask,0,0])}
 })
}
pub(super) fn resume_for(ctx:&MonsterContext<'_>,lease:u32,room:u8,w:[u32;3])->bool{
 let owner=(ctx.actor_address(),lease,room);let key=(owner,unsafe{crate::rd::<u32>(owner.0+0xf04)},ctx.character().packed_motion());
 let (_,tick)=match crate::source_visual_clock::native_clock(){Some(t)=>t,None=>return false};let [until,last]=[w[1],w[2]].map(f32::from_bits);
 if w[0]&!63!=0||!until.is_finite()||!last.is_finite()||until<0.||last<0.{return false}
 STATE.with(|s|{
  if s.units.iter().any(Units::live){return false}
  s.owner=Some(owner);s.clock=(w[0]&1!=0).then_some(Clock{key,driver:driver(ctx.current_action()),until,last,ended:w[0]&2!=0,wrap:w[0]&4!=0});
  s.dynamic_tick=(w[0]&8!=0).then_some(tick);s.ambient_tick=(w[0]&16!=0).then_some(tick);s.stage_tick=(w[0]&32!=0).then_some(tick);true
 })
}


pub(super) fn formation_checkpoint(ctx:&MonsterContext<'_>,lease:u32)->Option<[u32;3]>{checkpoint_for(ctx,lease,1)}
pub(super) fn formation_resume(ctx:&MonsterContext<'_>,lease:u32,w:[u32;3])->bool{resume_for(ctx,lease,1,w)}
