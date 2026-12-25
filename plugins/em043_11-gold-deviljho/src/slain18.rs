//! Original form11 6:1 (v301) uses M108. GU, not this module, kills the monster and counts the hunt.
use super::*;
use mhgu_sdk::monster::context::MotionSegment;
include!("slain_data18.rs");
#[derive(Clone,Copy,PartialEq)]
struct Job{attempt:NonZeroU64,area:u8,action:ActionId,seed:u16,finished:bool}
#[derive(Clone,Copy)]
pub(super) struct State{alive_area:Option<u8>,job:Option<Job>}
impl State{pub(super) const BIRTH:Self=Self{alive_area:None,job:None};}
pub(in crate::pair_spawn_host) fn observed_living(c:&MonsterContext<'_>){
 let hp=c.health();if hp.0==0||hp.0>hp.1||!c.in_active_area()||!c.locally_owned(){return}
 let area=c.character().area();
 let _=with_admitted_controller(c,|h,i,_|if let Some(l)=h.live[i].as_mut(){
   if l.opening.slain.job.is_none(){l.opening.slain.alive_area=Some(area);}
 });
}
pub(in crate::pair_spawn_host) fn normal_terminal(o:&Opening,attempt:NonZeroU64)->bool{
 o.slain.job.is_some_and(|j|j.attempt==attempt && j.finished && j.action.group==11)
}
pub(in crate::pair_spawn_host) fn area_changed(c:&MonsterContext<'_>){
 let _=with_admitted_controller(c,|h,i,_|if let Some(l)=h.live[i].as_mut(){l.opening.slain.alive_area=None;});
}
#[inline(never)]
fn native_slain_kind(reader:predation::Reader,c:&MonsterContext<'_>)->bool{
 // Read the same GU 1.4 query as the pinned SDK's A134C/finish_slain_motion;
 // must be Slay=0 *before* taking control of the pose, not merely when making a body point.
 let Some(a)=reader.0.checked_add(0x81640) else{return false};
 if reader.0==0||reader.0&3!=0{return false}
 let query:unsafe extern "C" fn(u32)->u32=unsafe{core::mem::transmute(a as usize)};
 unsafe{query(c.actor_address())==0}
}
fn previous_blend(c:&MonsterContext<'_>)->Option<f32>{
 let out=crate::native_motion::previous_source_outgoing36(c)?;
 let n=if INCOMING!=0{INCOMING}else{out};if n<0{return None}
 let half=n as u16/2;Some(if half==0{0.}else{f32::from(2*(half+1))})
}
fn update(c:&MonsterContext<'_>,expected:Option<Job>,new:Job)->bool{
 with_admitted_controller(c,|h,i,_|{
    if h.plan.attempt!=new.attempt{return false}let Some(l)=h.live[i].as_mut()else{return false};
    let s=&mut l.opening.slain;
    if s.job!=expected||s.alive_area!=Some(new.area){return false}s.job=Some(new);true
 }).unwrap_or(false)
}
#[cfg(feature="common-large")]
static BODY_CARVE_OBSERVER68:mhgu_sdk::sync::Shared<Option<fn(u32,u8,bool)>>=mhgu_sdk::sync::Shared::new(None);
#[cfg(feature="common-large")]
pub(in crate::pair_spawn_host) fn set_body_observer68(observer:fn(u32,u8,bool)){BODY_CARVE_OBSERVER68.with(|o|*o=Some(observer));}
// Native actor body gather is local on each console. Its tracked entry returns
// Some only for a real new native sItemGather node; never roll or award here.
#[inline(never)]
fn finish_body68(c:&mut MonsterContext<'_>){
 #[cfg(feature="common-large")]
 {
   let created=c.finish_slain_motion_tracked().is_some();
   if let Some(observer)=BODY_CARVE_OBSERVER68.with(|o|*o){observer(c.actor_address(),c.character().area(),created);}
 }
 #[cfg(not(feature="common-large"))]
 c.finish_slain_motion();
}
#[inline(never)]
fn settle_native_body(c:&mut MonsterContext<'_>,j:Job,reader:predation::Reader){
 if !native_slain_kind(reader,c)||!c.character().motion_ended()||c.character().packed_motion()!=crate::species::motion(CLIP){return}
 let frame=c.character().motion_frame();
 if !frame.end.is_finite()||!frame.frame.is_finite()||frame.frame<0.||frame.frame>FRAMES as f32+1.{return}
 if c.current_action()!=j.action||c.action_seed()!=j.seed{return}
 // The native completion API returns void. Phase zero declines and phase
 // 255 is already consumed. Only actual post-call terminal phase may make
 // this actor a completed corpse for the dual-source roster.
 if native_phase58(c)!=Some(255){finish_body68(c);}
 if native_phase58(c)==Some(255)&&c.current_action()==j.action&&c.action_seed()==j.seed{
   let _=update(c,Some(j),Job{finished:true,..j});
 }
}
#[inline(never)]
pub(in crate::pair_spawn_host) fn tick(c:&mut MonsterContext<'_>,a:ActionId)->bool{
 use crate::short_lane_trial::{SOLO_QUEST,PAIR_TRIAL_QUEST};
 if a.group!=11{return false}
 let (hp,max)=c.health();let area=c.character().area();
 if c.current_action()!=a||hp!=0||max==0||!c.in_active_area()||!receipts::retail_owned(c){return false}
 let Some((attempt,reader,before))=with_admitted_controller(c,|h,i,_|{
   if !matches!((h.plan.quest_id,h.plan.native_count),(SOLO_QUEST,1)|(PAIR_TRIAL_QUEST,2)) || !matches!(h.plan.layout,SourceLayout::Ruins97Daylight) || i>=h.plan.native_count{return None}
   let l=h.live[i]?;if l.resource_root.is_none()||!l.opening.mount_tried||!l.opening.rows.is_some_and(|r|r.admitted())||l.opening.slain.alive_area!=Some(area){return None}
   Some((h.plan.attempt,h.targets[i].retail_reader()?,l.opening.slain.job))
 }).flatten() else{return false};
 if !native_slain_kind(reader,c){return false}
 let j=Job{attempt,area,action:a,seed:c.action_seed(),finished:false};
 let phase=native_phase58(c);
 let clip=crate::species::motion(CLIP);
 let b=if let Some(t)=before {
     if t.finished{return t.attempt==attempt&&t.area==area&&t.action==a&&t.seed==j.seed}
     if t!=j{return false}
     // SDK advances its cursor before the void native clip request, which
     // may refuse. Never interpret that cursor as a motion receipt. Reissue
     // only this same source death clip while the same native action is live.
     if phase==Some(1)&&c.character().packed_motion()!=clip {
       let Some(blend)=previous_blend(c)else{return true};
       c.play_clip_blended(clip,0,blend);
       if c.current_action()!=j.action||c.action_seed()!=j.seed||c.character().packed_motion()!=clip{return true}
       c.set_motion_speed(RATE);return true
     }
     0.
 }else{
     // Only the transition from this confirmed living admission may replace
     // a pose at phase zero. A native M108 already in progress is adopted
     // without rewind; native terminal phase is never reset.
     let b=match phase{
       Some(0)=>{let Some(b)=previous_blend(c)else{return false};b},
       Some(1|255) if c.character().packed_motion()==clip=>0.,
       _=>return false,
     };
     if !update(c,None,j){return false}
     retire_admitted_contact(c);c.end_enrage();c.close_attacks();b
 };
 if native_phase58(c)==Some(255){
   settle_native_body(c,j,reader);return true
 }
 let ended=c.tick_motion_sequence_local(0,&[MotionSegment{clip,markers:&[],transition:MotionSegment::ON_END}],|_,_|b,|_,_,_,_|{});
 if c.character().packed_motion()==clip{c.set_motion_speed(RATE);}
 if ended {settle_native_body(c,j,reader);}
 true
}

impl State{pub(super) fn stable48(self,area:u8)->bool{self.job.is_none()&&self.alive_area==Some(area)}pub(super) fn restore48(area:u8)->Self{Self{alive_area:Some(area),job:None}}}
// A real local native death pose is independent of battle AI ownership.
// Peers may run original M108 and the team's local-native body gather point
// after genuine HP0/group11, without writing quest counters or rewards.
#[derive(Clone,Copy,PartialEq,Eq)]struct ViewJob58{area:u8,action:ActionId,seed:u16,terminal:bool}
#[derive(Clone,Copy)]struct View58{attempt:NonZeroU64,spawn:MonsterSpawn,alive_area:Option<u8>,job:Option<ViewJob58>}
static DEATH_VIEW58:mhgu_sdk::sync::Shared<alloc::collections::BTreeMap<u32,View58>>=mhgu_sdk::sync::Shared::new(alloc::collections::BTreeMap::new());
#[inline(never)]pub(in crate::pair_spawn_host) fn ready58(c:&MonsterContext<'_>){let Some(attempt)=observed_attempt(c)else{return};let actor=c.actor_address();let spawn=c.spawn();DEATH_VIEW58.with(|v|{let x=v.entry(actor).or_insert(View58{attempt,spawn,alive_area:None,job:None});if x.attempt!=attempt||x.spawn!=spawn{*x=View58{attempt,spawn,alive_area:None,job:None};}});}
#[inline(never)]pub(in crate::pair_spawn_host) fn living58(c:&MonsterContext<'_>){let (hp,max)=c.health();if hp==0||hp>max||!c.in_active_area(){return}let Some(attempt)=observed_attempt(c)else{return};DEATH_VIEW58.with(|v|if let Some(x)=v.get_mut(&c.actor_address()).filter(|x|x.attempt==attempt&&x.spawn==c.spawn()&&x.job.is_none()){x.alive_area=Some(c.character().area());});}
pub(in crate::pair_spawn_host) fn forget58(actor:u32){DEATH_VIEW58.with(|v|{v.remove(&actor);});}
pub(in crate::pair_spawn_host) fn terminal58(actor:u32,spawn:MonsterSpawn,attempt:NonZeroU64)->bool{DEATH_VIEW58.with(|v|v.get(&actor).is_some_and(|x|x.attempt==attempt&&x.spawn==spawn&&x.job.is_some_and(|j|j.terminal&&j.action.group==11)))}
fn native_phase58(c:&MonsterContext<'_>)->Option<u8>{if !mhgu_sdk::service::on_game_thread(){return None}let a=c.actor_address().checked_add(5160)?;if a&3!=0{return None}let s=unsafe{(a as *const u32).read_volatile()};if s==0||s&3!=0{return None}Some(unsafe{(s.checked_add(417)? as *const u8).read_volatile()})}
#[inline(never)]pub(in crate::pair_spawn_host) fn local_view58(c:&mut MonsterContext<'_>,a:ActionId,text:u32,pose:Option<(f32,bool)>)->bool{
 let hp=c.health();if hp.0!=0||hp.1==0||a.group!=11||c.current_action()!=a||!c.in_active_area()||!native_slain_kind(predation::Reader(text),c){return false}
 let Some(attempt)=observed_attempt(c)else{return false};let actor=c.actor_address();let spawn=c.spawn();let Some(view)=DEATH_VIEW58.with(|v|v.get(&actor).copied()).filter(|x|x.attempt==attempt&&x.spawn==spawn&&(x.alive_area==Some(c.character().area())||pose.is_some()))else{return false};
 let j=ViewJob58{area:c.character().area(),action:a,seed:c.action_seed(),terminal:false};let phase=native_phase58(c);let clip=c.character().packed_motion();let mut start=0u32;
 let blend=if let Some(old)=view.job{if old.terminal{return old.area==j.area&&old.action==j.action&&old.seed==j.seed}if old!=j{return false}
   if clip!=crate::species::motion(CLIP){
     // A peer's real current death pose may retry an earlier refused
     // presentation request; no local AI, reward, HP or death producer.
     if phase!=Some(1){return false}
     let Some((f,_))=pose.filter(|(f,_)|f.is_finite()&&*f>=0.&&*f<=FRAMES as f32+1.)else{return false};
     c.play_clip_blended(crate::species::motion(CLIP),(f as u32).min(FRAMES-1),0.);
     if c.current_action()!=j.action||c.action_seed()!=j.seed||c.character().packed_motion()!=crate::species::motion(CLIP){return true}
     c.set_motion_speed(RATE);return true
   }0.}else{
   let b=if phase==Some(0){if let Some((f,_terminal))=pose{if !f.is_finite()||f<0.||f>FRAMES as f32+1.{return false}start=(f as u32).min(FRAMES-1);0.}else{let Some(b)=previous_blend(c)else{return false};b}}
   else if matches!(phase,Some(1|255))&&clip==crate::species::motion(CLIP){0.}
   else if phase==Some(1){let Some((f,_))=pose.filter(|(f,_)|f.is_finite()&&*f>=0.&&*f<=FRAMES as f32+1.)else{return false};c.play_clip_blended(crate::species::motion(CLIP),(f as u32).min(FRAMES-1),0.);if c.character().packed_motion()!=crate::species::motion(CLIP){return false}0.}else{return false};
   if !DEATH_VIEW58.with(|v|v.get_mut(&actor).filter(|x|x.attempt==attempt&&x.spawn==spawn&&x.job.is_none()).is_some_and(|x|{x.job=Some(j);true})){return false} b
 };
 if phase==Some(255){if clip!=crate::species::motion(CLIP)||!c.character().motion_ended(){return false}}
 else {let ended=c.tick_motion_sequence_local(start,&[MotionSegment{clip:crate::species::motion(CLIP),markers:&[],transition:MotionSegment::ON_END}],|_,_|blend,|_,_,_,_|{});if c.character().packed_motion()==crate::species::motion(CLIP){c.set_motion_speed(RATE);}if !ended{return true}}
 let m=c.character().motion_frame();if c.current_action()!=a||c.action_seed()!=j.seed||c.character().packed_motion()!=crate::species::motion(CLIP)||!m.ended||!m.frame.is_finite()||m.frame<0.||m.frame>FRAMES as f32+1.{return false}
 // GU A134C's native body gather routine is per console. No local or remote
 // health, kill counters, rewards or QDL completion is ever changed here.
 if native_phase58(c)!=Some(255){finish_body68(c);}
 if native_phase58(c)==Some(255){DEATH_VIEW58.with(|v|if let Some(x)=v.get_mut(&actor).filter(|x|x.attempt==attempt&&x.spawn==spawn&&x.job==Some(j)){x.job=Some(ViewJob58{terminal:true,..j});});}true
}
