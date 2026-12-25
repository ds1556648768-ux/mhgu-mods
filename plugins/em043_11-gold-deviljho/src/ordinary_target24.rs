//! Shared retail owner for em155 v156/v226 and their source-negative v158/v228.
//! A632's candidate is NOT equivalent to a successful hold. A native grounded
//! census can exclude 2:158 for every possible target without inventing +520.
//! Sticky CC4.2 stays explicitly unknown while needed; the accepted child's
//! original clear-and-publish resolves it, not the decision or the request.
use super::*;
use crate::directional::{HunterPointReceipt,original_plane,turn_profile};
use crate::native_motion::{apply_named_root24,play_carry23,source_key};
use crate::target_action::{TargetAction,TargetFrame,TargetSequence,TargetTurn,PlaybackEvent};
use mhgu_sdk::{geometry::Angle,monster::TransitionMode};
#[derive(Clone,Copy,PartialEq,Eq)] enum Phase { Entry,Issued,Playing,Decision,Child }
#[derive(Clone,Copy)] pub(super) struct Job{
  a:ActionId,issuer:Option<ActionId>,seed:u16,pc:(u8,u8,u32),attempt:NonZeroU64,area:u8,
  kind:TargetAction,clip:u8,epoch:u64,until:u64,phase:Phase,root_frame:f32,turn:TargetTurn,
  point:Option<HunterPointReceipt>,last_turn:Option<u64>,scanned:bool,hit:bool
}
fn state(c:&MonsterContext<'_>)->Option<Job>{with_admitted_controller(c,|h,i,_|h.live[i]?.opening.target24).flatten()}
fn cas(c:&MonsterContext<'_>,old:Option<Job>,new:Option<Job>)->bool{
 let k=|j:Job|(j.a,j.seed,j.pc,j.attempt,j.area,j.epoch,j.phase,j.clip,j.root_frame.to_bits(),j.last_turn,j.scanned,j.hit);
 with_admitted_controller(c,|h,i,_|{let Some(l)=h.live[i].as_mut()else{return false};
   if l.opening.target24.map(k)!=old.map(k){return false}l.opening.target24=new;true}).unwrap_or(false)
}
fn scope(c:&MonsterContext<'_>,j:Job)->bool{permit(c)&&admitted_attempt(c)==Some(j.attempt)&&c.character().area()==j.area&&c.emc_position()==Some(j.pc)}
fn same(c:&MonsterContext<'_>,j:Job)->bool{scope(c,j)&&c.current_action()==j.a&&c.action_seed()==j.seed}
pub(super) fn linked(c:&MonsterContext<'_>,a:ActionId)->bool{state(c).is_some_and(|j|j.a==a&&j.clip==139&&same(c,j))}
pub(super) fn observed_issuer(c:&MonsterContext<'_>,a:ActionId)->Option<ActionId>{
 let j=state(c)?;(j.a==a&&j.clip==139&&same(c,j)&&j.phase==Phase::Entry&&c.entering_action()).then_some(j.issuer).flatten()
}
fn marks(c:&MonsterContext<'_>,t:u64)->Option<(u8,bool)>{
 with_admitted_controller(c,|h,i,e|{let l=h.live[i]?;
  (e==t&&l.epoch==t&&h.targets[i].tracking_open()&&h.targets[i].retail_reader().is_some()&&h.receipts[i].sampled_owner26())
   .then_some((l.flags,l.rage.flag_2726()!=0))
 }).flatten()
}
fn open(c:&MonsterContext<'_>)->bool{
 c.in_battle()&&c.trap_frames()==0.&&c.ailment_frames()==0.&&admission::verified_rows(c).is_some()
}
#[inline(never)]fn admit(c:&mut MonsterContext<'_>,a:ActionId,t:u64)->Option<Job>{
 if !c.entering_action()||!admission::direct_source_site(c,a)||!open(c){return None}
 let kind=TargetAction::from_slot(a.slot)?;
 if source_key(a)!=Some((3,match kind{TargetAction::M137=>6,TargetAction::M165=>76})){return None}
 marks(c,t)?;
 let p=original_yaw_point(c).or_else(||retained_regular_b24(c)).or_else(||{source_yaw_relative(c,true)?;original_yaw_point(c)});
 let start=match kind{TargetAction::M137=>Some((original_plane(c,p?)?.1.wrapping_sub(0x4000),c.yaw())),_=>None};
 let turn=TargetSequence::new(kind,start)?.entered_turn();
 Some(Job{a,issuer:None,seed:c.action_seed(),pc:c.emc_position()?,attempt:admitted_attempt(c)?,area:c.character().area(),
       kind,clip:kind.motion(),epoch:t,until:t,phase:Phase::Entry,root_frame:-1.,turn,point:p,last_turn:None,scanned:false,hit:false})
}
#[inline(never)]fn begin(c:&mut MonsterContext<'_>,j:Job,t:u64)->bool{
 if !same(c,j)||!c.entering_action()||!open(c){return false}
 let (Some((flags,active)),Some((base,_)))=(marks(c,t),crate::native_motion::carry_profile23(j.clip))else{return false};
 if crate::native_motion::previous_source_outgoing36(c).is_none(){return false}
 let rate=base*turn_profile::MODE_RATES[usize::from(flags&8!=0)+2*usize::from(flags&0x20!=0)]*if active{turn_profile::ACTIVE_RAGE_RATE}else{1.};
 if !(rate.is_finite()&&rate>0.)||!c.take_action_entry(){return false}
 let Some(until)=play_carry23(c,j.clip,t,rate)else{return false};
 // +530 for the parent, +520/+524/+528, lock and v693 for the child
 // are owned by on_native_source_update at actual entry. Never publish on request.
 with_admitted_controller(c,|h,i,e|if e==t{if let Some(l)=h.live[i].as_mut(){
   if j.clip==139{l.flags&=!3;l.pursuit_side_effect=None;}else{l.flags|=1;}
 }});
 cas(c,Some(j),Some(Job{until,epoch:t,phase:Phase::Issued,..j}))
}
#[inline(never)]fn steer(c:&mut MonsterContext<'_>,j:Job){
 let Some(p)=j.point else{return};let Some((_,raw))=original_plane(c,p)else{return};
 let (aim,cap)=match j.turn{
  TargetTurn::TowardCachedPoint{rate}=>(raw.wrapping_sub(0x8000),rate),
  // A cached point alone does not prove source +C8D. Retain full native root;
  // extra 0x222 steering is gated pending its genuine incoming owner.
  TargetTurn::NativeAdvance=>return
 };
 let cur=c.yaw();let d=aim.wrapping_sub(cur);
 let s=if d<0x8000{i32::from(d.min(cap))}else{-i32::from(d.wrapping_neg().min(cap))};
 c.set_yaw(Angle::from_units(cur).offset(s));
}
#[inline(never)]fn issue_child(c:&mut MonsterContext<'_>,j:Job,t:u64)->bool{
 if !same(c,j)||!open(c)||marks(c,t).is_none()||receipts::inhibition(c,Some(false))!=Some(false){return false}
 // No donor restriction or generic hit constitutes the source (2,158).
 if !carry23::all_ordinary_ground24(c,t,true){return false}
 let dest=j.kind.negative_slot();let Some(&(slot,_,_))=crate::species::ROUTES.iter().find(|row|row.1==(3,dest))else{return false};
 let a=ActionId::new(3,slot);
 if !c.request_action(a,TransitionMode::Interrupt)||!scope(c,j)||c.current_action()!=a||!c.entering_action(){return false}
 cas(c,Some(j),Some(Job{a,issuer:Some(j.a),seed:c.action_seed(),clip:139,epoch:t,until:t,phase:Phase::Entry,root_frame:-1.,..j}))
}
#[inline(never)]pub(super) fn advance(c:&mut MonsterContext<'_>,a:ActionId)->bool{
 let Some(t)=source_clock_epoch(c)else{return false};let mut s=state(c);
 if let Some(j)=s&&(!same(c,j)||j.a!=a){cas(c,Some(j),None);s=None}
 let mut j=if let Some(j)=s{j}else{let Some(j)=admit(c,a,t)else{return false};if !cas(c,None,Some(j)){return false}j};
 if !open(c){cas(c,Some(j),None);return false}
 if j.phase==Phase::Entry{return {begin(c,j,t);true}}
 if c.character().packed_motion()!=crate::species::motion(j.clip.into()){
  if j.phase!=Phase::Issued{cas(c,Some(j),None);return false}return true
 }
 let old=j;
 if matches!(j.phase,Phase::Playing|Phase::Child|Phase::Decision) && t>=j.until {
  admission::joined_pose25(c,a,j.clip.into());
 }
 if j.phase==Phase::Issued{j.phase=if j.clip==139{Phase::Child}else{Phase::Playing};}
 apply_named_root24(c,j.clip,&mut j.root_frame);
 let m=c.character().motion_frame();
 if ![m.frame,m.next,m.end,m.blend].into_iter().all(f32::is_finite)||m.frame<0.||m.blend<0.{
  cas(c,Some(old),Some(j));return true
 }
 let enabled=t>=j.until&&m.blend==0.;
 let f=TargetFrame{epoch:t,motion:j.clip,current:m.frame,advance:(m.next-m.frame).max(0.),loop_start:None,end:m.end,controls_open:enabled};
 let mut emit=None;
 let mut first=false;
 if j.phase==Phase::Playing{
  if !j.scanned&&source_clock_advanced(c)&&t>j.epoch&&receipts::inhibition(c,Some(false))!=Some(true){
    j.scanned=true;first=true;
  }
  if enabled&&source_clock_advanced(c)&&j.last_turn!=Some(t)&&(90. ..142.).contains(&m.frame){steer(c,j);j.last_turn=Some(t);}
  if !j.hit {
    emit=j.kind.playback_events(f).into_iter().flatten().find(|ev|matches!(ev,PlaybackEvent::M137At150|PlaybackEvent::M165At168));
    if emit.is_some(){j.hit=true;}
  }
  if j.kind.decision_crossed(f){j.phase=Phase::Decision;}
 }
 j.epoch=t;
 if !cas(c,Some(old),Some(j)){return true}
 if first{with_admitted_controller(c,|h,i,e|if e==t{h.tables[i].unobserved_selection24();});}
 if let Some(ev)=emit&&let Some(rows)=admission::verified_rows(c){
   let mark=match ev{PlaybackEvent::M137At150=>150.,PlaybackEvent::M165At168=>168.,_=>return true};
   let late=(m.next.min(m.end)-mark).max(0.);
   with_body_contact(c,|c,b|match ev{PlaybackEvent::M137At150=>b.world.emit_bound66(c,rows,late),PlaybackEvent::M165At168=>b.world.emit_target77(c,rows,late),_=>{}});
 }
 if j.phase==Phase::Decision&&source_clock_advanced(c){issue_child(c,j,t);}
 if j.phase==Phase::Child&&enabled&&m.ended&&admission::queue_ordinary(c,a){cas(c,Some(j),None);}
 true
}
