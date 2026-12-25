//! Natural em155 v207/v210, shared M25 -> negative normal descendants.
//! Real GU body, individual, quest/EMC cursor and native hunter states. A
//! missing/remote/suspended hunter or unknown source qualification is not a miss.
use super::*;
use crate::native_motion::{CarryArc23,carry_arc23,carry_walk23,carry_profile23,CarryLaunch67,source_key};
use crate::directional::{ordinary_distance,original_plane,turn_profile};
use mhgu_sdk::{geometry::Angle,monster::TransitionMode,hunter::party::{Roster,Role},weapon::style::{action as ha,movement}};
mod stock25 {include!("stock_ground25.rs");}
mod area26 {include!("ordinary_area26.rs");}
pub(super) use area26::Past as AreaWitness26;
#[derive(Clone,Copy,PartialEq,Eq)] enum Stage { Entry,Issued,Playing,Transfer,Qualification }
#[derive(Clone,Copy)] pub(super) struct Job{
 a:ActionId,seed:u16,pc:(u8,u8,u32),area:u8,attempt:NonZeroU64,tag:u8,clip:u8,
 root_sample:f32,issuer:Option<ActionId>,t:u64,stage:Stage,until:u64,heading:u16,rate:f32,dst:u8,arc:CarryArc23,launch:Option<CarryLaunch67>
}
fn job(c:&MonsterContext<'_>)->Option<Job>{with_admitted_controller(c,|h,i,_|h.live[i]?.opening.carry23).flatten()}
fn put(c:&MonsterContext<'_>,old:Option<Job>,v:Option<Job>)->bool{
 let key=|j:Job|(j.a,j.seed,j.pc,j.area,j.attempt,j.t,j.stage,j.clip,j.dst,j.root_sample.to_bits(),j.launch.map(|p|(p.last_request,p.accepted_until)));
 with_admitted_controller(c,|h,i,_|{let Some(l)=h.live[i].as_mut()else{return false};
    if l.opening.carry23.map(key)!=old.map(key){return false}l.opening.carry23=v;true}).unwrap_or(false)
}
fn scoped(c:&MonsterContext<'_>,j:Job)->bool{
 permit(c)&&c.character().area()==j.area&&c.emc_position()==Some(j.pc)&&admitted_attempt(c)==Some(j.attempt)
}
fn same(c:&MonsterContext<'_>,j:Job)->bool{scoped(c,j)&&c.current_action()==j.a&&c.action_seed()==j.seed}
pub(super) fn linked(c:&MonsterContext<'_>,a:ActionId)->bool{
 job(c).is_some_and(|j|j.a==a&&same(c,j)&&matches!(j.tag,5|13|59))
}
/// The immediate issuer was retained only after original F160/F96 and the
/// corresponding native request both accepted. Do not reconstruct it from an action number.
pub(super) fn observed_issuer(c:&MonsterContext<'_>,a:ActionId)->Option<ActionId>{
 let j=job(c)?;(same(c,j)&&j.a==a&&j.stage==Stage::Entry&&c.entering_action()
   &&matches!(j.tag,5|13|59)).then_some(j.issuer).flatten()
}
fn stamp(c:&MonsterContext<'_>,epoch:u64)->Option<(u8,u8)>{
 with_admitted_controller(c,|h,i,e|{let l=h.live[i]?;
    (e==epoch&&l.epoch==e&&h.receipts[i].sampled_owner26()&&h.targets[i].retail_reader().is_some()
      && h.targets[i].tracking_open()&&h.tables[i].known_bit4()==Some(false)).then_some((l.flags,l.rage.flag_2726()))
 }).flatten()
}
fn speed(c:&MonsterContext<'_>,clip:u8,t:u64)->Option<f32>{
 let (flags,rage)=stamp(c,t)?;
 let mult=turn_profile::MODE_RATES[usize::from(flags&8!=0)+2*usize::from(flags&0x20!=0)];
 let v=carry_profile23(clip)?.0*mult*if c.in_battle()&&rage!=0 {turn_profile::ACTIVE_RAGE_RATE}else{1.};
 (v.is_finite()&&v>0.).then_some(v)
}
fn accountable(c:&MonsterContext<'_>)->bool{
 c.in_battle()&&c.trap_frames()==0.&&c.ailment_frames()==0.&&admission::verified_rows(c).is_some()
}
/// This is universal elimination of all candidate hunters, not an assignment
/// of original +520 from the primary GU hunter. A632 may select any eligible
/// hunter; if each is demonstrably playing an incompatible ordinary action,
/// its subsequent original (2,157) predicate is false whichever one it chose.
/// No writes to the original lock/cached candidate or successful hold receipt.
#[inline(never)]
fn no_held_target23(c:&MonsterContext<'_>,t:u64)->bool{all_ordinary_ground24(c,t,false)}
#[inline(never)]
pub(super) fn all_ordinary_ground24(c:&MonsterContext<'_>,t:u64,projected:bool)->bool{
 let Some((base,session))=with_admitted_controller(c,|h,i,e|{
   let l=h.live[i]?;if l.epoch!=e||e!=t||!h.targets[i].tracking_open()||(!projected&&h.tables[i].known_bit4()!=Some(false)){return None}
   Some((h.targets[i].retail_reader()?.0,h.hunter_session?))
 }).flatten()else{return false};
 let Some(roster)=(unsafe{Roster::current()})else{return false};
 if roster.local()==0||!roster.iter().any(|m|m.actor==roster.local()&&m.role==Role::Player){return false}
 let mut outside_ready=true;
 for m in roster.iter(){
    if m.role==Role::Remote || !m.current(){return false}
    let Some(h)=(unsafe{m.hunter()})else{return false};
    if !h.is_quest()||!unsafe{h.is_alive()}||h.airborne()||unsafe{h.is_restrained()||ha::forced(m.actor)||ha::waiting_to_start(m.actor)} {return false}
    if !matches!(h.equipped_weapon(),Some(0..=4|6..=14)){return false}
    let Some(life)=area26::life(c,base,session,m)else{return false};
    if life.hunter!=m.actor{return false}
    if h.area()!=c.character().area(){
       // Source does not exclude another room. Need affirmative advancing ordinary
       // pose evidence for this controlled hunter; never compare cross-map XYZ.
       // Sample every such member in this census even when the first has no history.
       let ok=area26::outside(c,t,base,session,m,h,life);
       outside_ready &= ok;continue
    }
    let Some(o)=(unsafe{crate::ds_sdk::predation::observe(base,c,life,m.slot)})else{return false};
    let current=h.current_action();let motion=h.character().packed_motion();let mf=h.character().motion_frame();
    if current!=o.action||o.holder_set_id!=u16::MAX||!mf.frame.is_finite()||!mf.end.is_finite()||!mf.blend.is_finite()||
       mf.frame<0.||mf.end<=mf.frame||mf.blend!=0.||motion>>8>=8{return false} // SDK dynamic hunter banks 8..15 are not ordinary retail poses.
    let ordinary=movement::ground_idle(current)||(!unsafe{ha::weapon_drawn(m.actor)}&&movement::sheathed_movement(current));
    // A weapon-command destination is admissible only when the current live member,
    // current weapon and action still agree after the original native observation.
    let stock=if ordinary{None}else{let Some(b)=stock25::observe(m,h,current,motion)else{return false};Some(b)};
    if !m.current()||h.current_action()!=current||h.character().packed_motion()!=motion||
       unsafe{crate::ds_sdk::predation::life_at(base,session,m.slot)}!=Some(life){return false}
    if let Some(b)=stock{
       if stock25::observe(m,h,current,motion)!=Some(b)||h.airborne()||
          unsafe{h.is_restrained()||ha::forced(m.actor)||ha::waiting_to_start(m.actor)}{return false}
       let Some(again)=(unsafe{crate::ds_sdk::predation::observe(base,c,life,m.slot)})else{return false};
       if again.holder_set_id!=u16::MAX||again.action!=current||
          h.character().packed_motion()!=motion||!m.current(){return false}
    }
 }
 outside_ready && unsafe{Roster::current()}.is_some_and(|r|r.slots==roster.slots&&r.local()==roster.local())
}
#[inline(never)]
pub(crate) fn pursuit_miss24(c:&mut MonsterContext<'_>,parent:ActionId,attempt:NonZeroU64,pc:(u8,u8,u32),seed:u16,area:u8,
 t:u64,arc:CarryArc23,observed:Option<crate::ordinary_branch::TargetOutcome>)->bool{
 use crate::ordinary_branch::TargetOutcome;
 if !matches!(source_key(parent),Some((3,83..=85)))||c.current_action()!=parent||c.entering_action()||c.action_seed()!=seed
   ||c.character().area()!=area||c.emc_position()!=Some(pc)||admitted_attempt(c)!=Some(attempt)||!scoped_pursuit24(c,t)||!accountable(c)||job(c).is_some()
   ||c.character().packed_motion()!=crate::species::motion(25)||receipts::inhibition(c,Some(false))!=Some(false){return false}
 // An actual positive from the source 2:157 qualifier has priority. If the bridge is absent,
 // only a fresh roster-wide incompatible native action for every hunter can establish failure.
 if observed==Some(TargetOutcome::Committed)||observed.is_none()&&!no_held_target23(c,t){return false}
 let Some(&(s,_,_))=crate::species::ROUTES.iter().find(|r|r.1==(3,59))else{return false};
 let to=ActionId::new(3,s);let Some(rate)=speed(c,54,t)else{return false};
 if source_key(to)!=Some((3,59)){return false}
 let old_heading=c.yaw();
 let sent=if target_host::target_hooks24(c){crate::pair_spawn_host::pursuit_submit(c,(3,59,4))==Some(to)}
    else {c.request_action(to,TransitionMode::Interrupt)};
 if !sent||c.current_action()!=to||!c.entering_action()||c.character().area()!=area||c.emc_position()!=Some(pc)||admitted_attempt(c)!=Some(attempt){return false}
 put(c,None,Some(Job{a:to,seed:c.action_seed(),pc,area,attempt,tag:59,clip:54,root_sample:-1.,issuer:Some(parent),
   t,stage:Stage::Entry,until:t,heading:old_heading,rate,dst:0,arc,launch:None}))
}
fn scoped_pursuit24(c:&MonsterContext<'_>,epoch:u64)->bool{
 with_admitted_controller(c,|h,i,t|{
   let l=h.live[i]?;let e=l.pursuit_side_effect?;Some(t==epoch&&l.epoch==t&&l.flags&1!=0
    &&e.spawn==c.spawn()&&e.action==c.current_action()&&e.seed==c.action_seed()&&Some(e.pc)==c.emc_position()
    &&e.area==c.character().area()&&e.cleared_source_530==0&&e.or_418==0x20000)
 }).flatten()==Some(true)
}
fn root(c:&mut MonsterContext<'_>,a:ActionId,t:u64)->Option<Job>{
 let (_,tag @ (57|60))=source_key(a)? else{return None};
 if !c.entering_action()||!admission::direct_source_site(c,a)||!accountable(c)||stamp(c,t).is_none(){return None}
 // Strongest priority is the previously committed B24 from this macro/actor. A direct 0x05
 // may admit the current source point only via the existing native hunter-route producer.
 let p=original_yaw_point(c).or_else(||retained_regular_b24(c)).or_else(||{
     source_yaw_relative(c,true)?;original_yaw_point(c)
 })?;
 let d=ordinary_distance(c,p)?;let heading=original_plane(c,p)?.1.wrapping_sub(0x4000);
 let arc=carry_arc23(c,d)?;
 Some(Job{a,seed:c.action_seed(),pc:c.emc_position()?,area:c.character().area(),attempt:admitted_attempt(c)?,
   tag,clip:25,root_sample:-1.,issuer:None,t,stage:Stage::Entry,until:t,heading,rate:speed(c,25,t)?,dst:0,arc,launch:None})
}
#[inline(never)]
fn start(c:&mut MonsterContext<'_>,j:Job,clip:u8,t:u64,take:bool)->bool{
 if !same(c,j)||!accountable(c){return false}
 let Some(rate)=speed(c,clip,t)else{return false};
 let Some(launch)=CarryLaunch67::prepare(c,clip,rate)else{return false};
 if take&&(!c.entering_action()||!c.take_action_entry()){return false}
 // Entry is consumed exactly once, while the same source job persists.
 // Preserve the exact request before calling GU; flags and root movement
 // remain entirely uncommitted until the actual motion readback.
 let awaiting=Job{clip,root_sample:-1.,rate,until:t,t,stage:Stage::Issued,launch:Some(launch),..j};
 if !put(c,Some(j),Some(awaiting)){return false}
 progress_launch67(c,awaiting,t);true
}
#[inline(never)]
fn progress_launch67(c:&mut MonsterContext<'_>,j:Job,t:u64){
 if !same(c,j)||!accountable(c){return}
 let Some(mut launch)=j.launch else{return};
 let accepted=launch.step(c,t);
 if !same(c,j){return}
 let pending=Job{launch:Some(launch),..j};
 if !put(c,Some(j),Some(pending)){return}
 let Some(until)=accepted else{return};
 // Actual source v207/v210 M25 and v209/v155 reset only on accepted clip.
 // One controller transaction publishes flags and releases this exact job.
 let _=with_admitted_controller(c,|h,i,e|{
   let Some(l)=h.live[i].as_mut()else{return false};if e!=t||l.epoch!=e{return false}
   if !l.opening.carry23.is_some_and(|p|p.a==j.a&&p.seed==j.seed&&p.pc==j.pc&&p.attempt==j.attempt&&p.area==j.area&&p.stage==Stage::Issued&&p.clip==j.clip){return false}
   match (j.tag,j.clip){
     (57|60,25)|(13,144)=>{l.flags|=1;},
     (59,54)|(5,141)=>{l.flags&=!3;h.tables[i].establish_target(None);h.targets[i].clear_lock();l.pursuit_side_effect=None;},
     (13,133)=>{},_=>return false,
   }
   l.opening.carry23=Some(Job{until,t,stage:Stage::Playing,launch:None,..pending});true
 });
}
#[inline(never)]
fn transfer(c:&mut MonsterContext<'_>,j:Job,t:u64)->bool{
 if !same(c,j)||!matches!((j.tag,j.dst),(57,59)|(60,13)|(13,5)){return false}
 let Some(&(slot,_,_))=crate::species::ROUTES.iter().find(|x|x.1==(3,j.dst))else{return false};
 let to=ActionId::new(3,slot);
 if !accountable(c)||source_key(to)!=Some((3,j.dst))||receipts::inhibition(c,Some(false))!=Some(false){return false}
 if !c.request_action(to,TransitionMode::Interrupt)||!scoped(c,j)||c.current_action()!=to||!c.entering_action(){return false}
 let clip=match j.dst{59=>54,13=>144,5=>141,_=>return false};
 put(c,Some(j),Some(Job{a:to,tag:j.dst,issuer:Some(j.a),clip,t,stage:Stage::Entry,dst:0,seed:c.action_seed(),..j}))
}
#[inline(never)]
fn branch(c:&mut MonsterContext<'_>,j:Job,t:u64,frame:f32)->bool{
 if receipts::inhibition(c,Some(false))!=Some(false){return false}
 let retry=j.stage==Stage::Qualification;
 let ready=retry||match j.tag{57|60=>frame>=160.,13 if j.clip==133=>frame>=96.,_=>false};
 if !ready{return false}
 // Source writes phase 2 (or M133 phase 3) BEFORE attempting v655. If this host
 // cannot authorize that first request, submit nothing. While the exact original
 // parent remains live, its original retry reads the retained candidate, not
 // a fresh selection. A later universal-negative census proves THIS retry only.
 if !no_held_target23(c,t) {
    put(c,Some(j),Some(Job{t,stage:Stage::Qualification,..j}));return true;
 }
 let dest=if j.tag==13{5}else{
   let Some((3,s,4))=crate::ordinary_branch::target_continuation((3,j.tag),if retry{2}else{1},true,frame,false,Some(crate::ordinary_branch::TargetOutcome::Ineligible))else{return false};s
 };
 let next=Job{stage:Stage::Transfer,t,dst:dest,..j};
 if put(c,Some(j),Some(next)){transfer(c,next,t);}true
}
#[inline(never)]
fn airborne(c:&mut MonsterContext<'_>,j:&mut Job,frame:f32)->bool{
 if (10. ..60.).contains(&frame){
   let cap=((32768./25.)*j.rate)as u16;
   let yaw=c.yaw();let d=j.heading.wrapping_sub(yaw);
   let step=if d<0x8000{i32::from(d.min(cap))}else{-i32::from(d.wrapping_neg().min(cap))};
   c.set_yaw(Angle::from_units(yaw).offset(step));
 }
 carry_walk23(c,&mut j.arc,frame,j.rate)
}
#[inline(never)]
pub(super) fn advance(c:&mut MonsterContext<'_>,a:ActionId)->bool{
 let Some(t)=source_clock_epoch(c)else{return false};
 let mut q=job(c);
 if let Some(old)=q && (old.a!=a||!same(c,old)){
    put(c,Some(old),None);q=None;
 }
 let mut j=if let Some(j)=q{j}else{
   let Some(n)=root(c,a,t)else{return false};
   if !put(c,None,Some(n)){return false}n
 };
 if !same(c,j){return false}
 // The mesh can have a perfect root track and still leave the entity in place if its
 // owner never consumes it. Cover every *real native motion sample* (also during
 // qualification/recovery waits), separate from the original fixed-step airborne travel.
 if matches!(j.stage,Stage::Playing|Stage::Qualification) && c.character().packed_motion()==crate::species::motion(j.clip.into()){
   if matches!(j.stage,Stage::Playing|Stage::Qualification) && t>=j.until {
     admission::joined_pose25(c,a,j.clip.into());
   }
   let old=j;if crate::native_motion::apply_named_root24(c,j.clip,&mut j.root_sample) && !put(c,Some(old),Some(j)){return true}
 }
 match j.stage{
   Stage::Entry=>{start(c,j,j.clip,t,true);},
   Stage::Transfer=>{transfer(c,j,t);},
   Stage::Issued=>{if !accountable(c){put(c,Some(j),None);return false}progress_launch67(c,j,t);},
   Stage::Playing=>{
      if c.character().packed_motion()!=crate::species::motion(j.clip.into()) {put(c,Some(j),None);return false}
      let m=c.character().motion_frame();if !m.frame.is_finite()||!m.blend.is_finite()||m.frame<0.||m.blend<0.{return true}
      if !source_clock_advanced(c)||j.t==t{return true}
      let mut u=Job{t,..j};let open=t>=j.until&&m.blend==0.;
      if !accountable(c){put(c,Some(j),None);return false}
      // Unknown floor tags block only unverified displacement. The negative (2,157)
      // test precedes distance, so missing terrain cannot invalidate a proven all-free census.
      if open&&j.clip==25{let _=airborne(c,&mut u,m.frame);}
      if !put(c,Some(j),Some(u)){return true}
      if !open{return true}
      if matches!(u.clip,25|133){branch(c,u,t,m.frame);}
      else if c.character().motion_ended(){
        if u.clip==144{start(c,u,133,t,false);}else if matches!(u.clip,54|141)&&admission::queue_ordinary(c,a){put(c,Some(u),None);}
      }
   },
   Stage::Qualification=>{
      if source_clock_advanced(c)&&t>j.t&&accountable(c)&&c.character().packed_motion()==crate::species::motion(j.clip.into()){
        branch(c,j,t,c.character().motion_frame().frame);
      }
   },
 }
 true
}
