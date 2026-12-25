//! Pure original M160 F620 world visual: current native source event, real
//! accepted parent, exact source child clock. Never recreates past particles.
use super::*;
use crate::{body_network,party_route,source_visual_clock};
use mhgu_sdk::monster::network::{self,ActionSequence,Words};
const TAG:u32=0xe6140000;
const END:f32=342.; // last exclusive original child delay42 + life300
#[derive(Clone,Copy)]struct Id{key:party_route::Key,actor:u32,episode:u32}
struct Visual{id:Id,seq:Option<ActionSequence>,age:f32,clock:ChildClock,parent:Option<Units>,children:Vec<Units>,tick:u16}
static VISUAL:Shared<Vec<Visual>>=Shared::new(Vec::new());
fn same(a:Id,b:Id)->bool{
 a.actor==b.actor&&a.episode==b.episode&&a.key.spawn==b.key.spawn&&
 (a.key.quest,a.key.descriptor,a.key.local_generation)==(b.key.quest,b.key.descriptor,b.key.local_generation)
}
fn physical(ctx:&MonsterContext<'_>)->Option<party_route::Key>{
 let (key,p,room)=party_route::scope()?;
 if room!=1||p.local_area!=1||ctx.spawn()!=key.spawn||ctx.character().area()!=1||!ctx.in_active_area()||
    ctx.network_controller()!=Some(key.controller)||ctx.health().0==0{return None}
 Some(key)
}
fn member(ctx:&MonsterContext<'_>)->Option<Id>{
 let key=physical(ctx)?;if ctx.character().packed_motion()!=160{return None}
 let (a,b)=body_network::accepted_entry(ctx)?;
 Some(Id{key,actor:ctx.actor_address(),episode:u32::from(a)|(u32::from(b)<<16)})
}
fn emit(actor:u32,route:usize,at:[f32;3])->Option<Units>{
 unsafe{Units::track_for(actor,|cb|crate::volcano_fx::emit_motion(route,Anchor::World(at,0),cb))}
}
fn advance(v:&mut Visual,age:f32,draw:bool){
 if age<v.age||!age.is_finite()||age>END{return}
 let delta=age-v.age;
 v.children.retain(Units::live);
 if v.parent.as_ref().is_some_and(|p|!p.live()){v.parent=None;}
 if delta>0.{
  let actor=v.id.actor;let kids=&mut v.children;
  v.clock.advance(delta,COLLAPSE_CHILDREN,f32::INFINITY,|c|{
   if draw {if let Some(u)=emit(actor,c.route,c.world_position(COLLAPSE_POSITION)){kids.push(u);}}
  });
 }
 v.age=age;
}
fn state(id:Id,parent:Option<Units>,age:f32,tick:u16)->Visual{
 let mut s=Visual{id,seq:None,age:0.,clock:ChildClock::default(),parent,children:Vec::new(),tick};
 // Skip only the already passed source keys. A late receiver never creates
 // the parent again; it follows future real source emission.
 s.clock.advance(0.,COLLAPSE_CHILDREN,f32::INFINITY,|_|{});
 advance(&mut s,age,false);s
}
fn publish(ctx:&MonsterContext<'_>,v:&mut Visual){
 let q=v.seq.get_or_insert_with(ActionSequence::default).issue();
 let _=network::send(ctx,&[TAG|u32::from(q),v.id.episode,v.age.to_bits(),COLLAPSE_MARK.to_bits()]);
}
#[inline(never)]
pub(crate) fn source_birth(ctx:&MonsterContext<'_>){
 let Some(id)=member(ctx)else{return};if !ctx.locally_owned(){return}
 let q=ctx.character().motion_frame();
 if q.frame>COLLAPSE_MARK||q.next<=COLLAPSE_MARK{return}
 let Some((_,tick))=source_visual_clock::native_clock()else{return};
 VISUAL.with(|s|{
  if s.iter().any(|v|same(v.id,id)){return}
  let Some(parent)=emit(id.actor,COLLAPSE_ROUTE,COLLAPSE_POSITION)else{return};
  let mut v=state(id,Some(parent),0.,tick);publish(ctx,&mut v);s.push(v);
 });
}
pub(crate) fn tagged(w:&Words)->bool{w[0]&0xffff0000==TAG}
#[inline(never)]
pub(crate) fn receive(ctx:&MonsterContext<'_>,w:Words){
 if ctx.locally_owned()||w[3]!=COLLAPSE_MARK.to_bits(){return}
 let Some(key)=physical(ctx)else{return};
 let id=Id{key,actor:ctx.actor_address(),episode:w[1]};
 let age=f32::from_bits(w[2]);if !(0. ..=END).contains(&age){return}
 let Some((_,tick))=source_visual_clock::native_clock()else{return};
 VISUAL.with(|s|{
  let i=if let Some(i)=s.iter().position(|v|same(v.id,id)){i}else{
   // An old source event may continue with current physical controller,
   // but a new local history can only be established on actual M160.
   if member(ctx).is_none_or(|m|!same(m,id))||body_network::replica_phase(ctx)!=Some(3){return}
   let q=ctx.character().motion_frame();
   let parent=if age==0.&&q.frame<=COLLAPSE_MARK&&q.next>COLLAPSE_MARK{
    emit(id.actor,COLLAPSE_ROUTE,COLLAPSE_POSITION)
   }else{None};
   s.push(state(id,parent,age,tick));s.len()-1
  };
  let v=&mut s[i];
  if v.id.key.controller!=id.key.controller||v.id.key.generation!=id.key.generation{
   if age<v.age{return}
   v.id=id;v.seq=None;
  }
  if !v.seq.get_or_insert_with(ActionSequence::default).accept(ctx,w[0]as u16)||age<v.age{return}
  let draw=age-v.age<=2.;advance(v,age,draw);v.tick=tick;
 });
}
#[inline(never)]
pub(crate) fn tick(ctx:&MonsterContext<'_>){
 // Source handoff does not destroy existing local visual Units; native
 // actor/quest/area departure still destroys them.
 if ctx.character().area()!=1||ctx.health().0==0||!ctx.in_active_area(){
   destroy(ctx.actor_address());return
 }
 let Some(key)=physical(ctx)else{return};
 let Some((_,tick))=source_visual_clock::native_clock()else{return};
 if !ctx.locally_owned(){return}
 let dt=ctx.character().scene_frames();
 if !dt.is_finite()||dt<=0.{return}
 VISUAL.with(|s|{
  for v in s.iter_mut().filter(|v|v.id.actor==ctx.actor_address()&&v.id.key==key){
   let age=(v.age+dt).min(END);advance(v,age,true);
   if v.tick!=tick{v.tick=tick;publish(ctx,v);}
  }
 });
}
fn active(v:&Visual)->bool{v.age<END||v.parent.as_ref().is_some_and(Units::live)||v.children.iter().any(Units::live)}
pub(crate) fn checkpoint_ready(ctx:&MonsterContext<'_>)->bool{
 let Some(id)=member(ctx)else{return false};
 VISUAL.with(|s|s.iter().all(|v|v.id.actor!=id.actor||same(v.id,id)||!active(v)))
}

#[inline(never)]
pub(crate) fn checkpoint(ctx:&MonsterContext<'_>)->Option<f32>{
 let id=member(ctx)?;
 if !ctx.locally_owned(){return None}
 VISUAL.with(|s|s.iter().find(|v|same(v.id,id)&&v.id.key==id.key).map(|v|v.age))
}
pub(crate) fn previous(ctx:&MonsterContext<'_>,prior:u8,episode:u32,age:Option<f32>)->bool{
 let Some((key,_,room))=party_route::scope()else{return false};
 if room!=1||ctx.spawn()!=key.spawn||!ctx.locally_owned(){return false}
 let id=Id{key,actor:ctx.actor_address(),episode};
 let Some((_,tick))=source_visual_clock::native_clock()else{return false};
 VISUAL.with(|s|{
  if s.iter().any(|v|v.id.actor==id.actor&&!same(v.id,id)&&active(v)){return false}
  let old=s.iter().find(|v|same(v.id,id)&&v.id.key.controller==prior);
  match (old,age){(None,None)=>true,(Some(v),Some(a))=>a>=v.age&&(0. ..=END).contains(&a)&&tick.wrapping_sub(v.tick)<=2,_=>false}
 })
}
#[inline(never)]
pub(crate) fn resume(ctx:&MonsterContext<'_>,prior:u8,episode:u32,age:Option<f32>)->bool{
 if !previous(ctx,prior,episode,age){return false}
 let Some(id)=member(ctx)else{return false};
 let Some((_,tick))=source_visual_clock::native_clock()else{return false};
 if let Some(a)=age{VISUAL.with(|s|{let v=s.iter_mut().find(|v|same(v.id,id)).unwrap();advance(v,a,false);v.id=id;v.seq=None;v.tick=tick;});}
 true
}
pub(crate) fn destroy(actor:u32){VISUAL.with(|s|s.retain(|v|v.id.actor!=actor));}
pub(crate) fn reset(){VISUAL.with(|s|s.clear());}
