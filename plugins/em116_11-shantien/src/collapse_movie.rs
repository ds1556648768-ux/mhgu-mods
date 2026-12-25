//! Actual original source movie 6:3 camera clock on each native deck participant.
//! Film time is explicitly source-authored; never infer it from M160 pose/2.
use crate::{body_network,party_route,quest_party,source_visual_clock};
use mhgu_sdk::{hunter::{Hunter,party::Role},monster::{context::MonsterContext,network::{self,Words,ActionSequence}},sync::Shared};
const TAG:u32=0xe6120000;
#[derive(Clone,Copy)]struct Seen{key:party_route::Key,actor:u32,episode:u32,film:f32,pose:f32,tick:u16}
struct Stream{key:Option<party_route::Key>,seq:Option<ActionSequence>,seen:Option<Seen>,sent:Option<[u32;3]>}
const EMPTY:Stream=Stream{key:None,seq:None,seen:None,sent:None};
static STREAM:Shared<Stream>=Shared::new(EMPTY);
pub(super) fn reset_hub(){STREAM.with(|s|*s=EMPTY);}
pub(super) fn tagged(w:&Words)->bool{w[0]&0xffff0000==TAG}
fn with<R>(key:party_route::Key,f:impl FnOnce(&mut Stream)->R)->R{STREAM.with(|s|{if s.key!=Some(key){*s=Stream{key:Some(key),..EMPTY}}f(s)})}
#[inline(never)]
pub(super) fn publish(ctx:&MonsterContext<'_>,sample:Option<(f32,f32)>){
 let Some((key,p,room))=party_route::scope()else{return};
 if room!=1||!ctx.locally_owned()||ctx.spawn()!=key.spawn||ctx.network_controller()!=Some(p.local_slot)||p.local_slot!=key.controller{return}
 let sample=sample.and_then(|(film,pose)|{
  if !(0. ..501.).contains(&film)||!(0. ..=1001.).contains(&pose){return None}
  let (a,b)=body_network::accepted_entry(ctx)?;Some([u32::from(a)|(u32::from(b)<<16),film.to_bits(),pose.to_bits()])
 });
 let data=sample.unwrap_or([0,u32::MAX,0]);
 let words=with(key,|s|{
  if s.sent==Some(data)||s.sent.is_none()&&sample.is_none(){return None}
  let seq=s.seq.get_or_insert_with(ActionSequence::default).issue();Some([TAG|u32::from(seq),data[0],data[1],data[2]])
 });
 if let Some(w)=words{if network::send(ctx,&w){with(key,|s|s.sent=Some(data));}}
}
#[inline(never)]
pub(super) fn receive(ctx:&MonsterContext<'_>,w:Words){
 let Some((key,p,room))=party_route::scope()else{return};
 if room!=1||ctx.locally_owned()||ctx.spawn()!=key.spawn||ctx.network_controller()!=Some(key.controller)||p.local_slot==key.controller||!body_network::scope(ctx){return}
 let (_,tick)=match source_visual_clock::native_clock(){Some(t)=>t,None=>return};
 let cancel=w[1..]==[0,u32::MAX,0];let film=f32::from_bits(w[2]);let pose=f32::from_bits(w[3]);
 if !cancel&&(!(0. ..501.).contains(&film)||!(0. ..=1001.).contains(&pose)){return}
 let accepted=with(key,|s|{
  if !s.seq.get_or_insert_with(ActionSequence::default).accept(ctx,w[0]as u16){return false}
  if cancel{s.seen=None;return false}
  if s.seen.is_some_and(|old|old.episode==w[1]&&(film<old.film||pose<old.pose)){return false}
  s.seen=Some(Seen{key,actor:ctx.actor_address(),episode:w[1],film,pose,tick});true
 });
 if accepted{crate::binder_camera::install();}
}
#[inline(never)]
pub(super) fn camera_sample(observer:u32)->Option<(usize,usize)>{
 let (key,p,room)=party_route::scope()?;
 if room!=1||p.local_area!=1||key.controller==p.local_slot{return None}
 let local=unsafe{Hunter::local()}?;let member=mhgu_sdk::hunter::party::member(observer)?;
 if local.actor_address()!=observer||member.role!=Role::Player||member.slot!=p.local_slot||!p.member(member,true)||!local.is_quest()||
    local.area()!=1||!local.in_displayed_area()||!unsafe{local.is_alive()}{return None}
 let s=with(key,|s|s.seen)?;let (_,tick)=source_visual_clock::native_clock()?;
 if s.key!=key||tick.wrapping_sub(s.tick)>2{return None}
 let ctx=unsafe{MonsterContext::from_raw(s.actor)}?;
 if ctx.spawn()!=key.spawn||ctx.locally_owned()||ctx.network_controller()!=Some(key.controller)||ctx.character().area()!=1||!ctx.in_active_area()||
 ctx.character().packed_motion()!=160||body_network::replica_phase(&ctx)!=Some(3)||body_network::accepted_entry(&ctx).map(|(a,b)|u32::from(a)|(u32::from(b)<<16))!=Some(s.episode){return None}
 // Source film is a separate authenticated authored camera clock.
 // Local render only consumes latest actual sample, never replay old film.
 Some((3,s.film as usize))
}
