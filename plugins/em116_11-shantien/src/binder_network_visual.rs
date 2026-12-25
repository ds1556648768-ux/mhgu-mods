//! Exact current authority projectile visuals. A replica never calculates
//! contact, invents a shell, advances source simulation or reports damage.
use super::*;
use super::super::{Shot,visual};
const TAG:u32=0xe5f40000;
const MASK:u32=0xfffc0000;
#[derive(Clone,Copy)]struct Sent{serial:u32,tick:u32}
struct Host{scope:Option<Scope>,generation:u32,seq:Option<ActionSequence>,sent:[Option<Sent>;3]}
const NO_HOST:Host=Host{scope:None,generation:0,seq:None,sent:[None;3]};
static HOST:Shared<Host>=Shared::new(NO_HOST);
#[derive(Clone,Copy)]struct Parts{seq:u16,words:[Option<[u32;3]>;3],wait:f32}
#[derive(Clone,Copy)]struct Replica{serial:u32,seq:u16,closed:bool,shot:Option<Shot>,remaining:f32}
const ZERO:Replica=Replica{serial:0,seq:0,closed:false,shot:None,remaining:0.};
#[derive(Clone,Copy,PartialEq,Eq)]struct Key{scope:Scope,actor:u32,generation:u32}
struct Guest{key:Option<Key>,shots:[Replica;3],parts:[Option<Parts>;24]}
const NO_GUEST:Guest=Guest{key:None,shots:[ZERO;3],parts:[None;24]};
static GUEST:Shared<Guest>=Shared::new(NO_GUEST);
pub(super) fn reset_hub(){
 HOST.with(|h|*h=NO_HOST);GUEST.with(|g|{if let Some(old)=g.key{visual::retire(old.generation)}*g=NO_GUEST});
}
fn header(seq:u16,part:u32)->u32{TAG|(part<<16)|u32::from(seq)}
pub(crate) fn tagged(w:&Words)->bool{w[0]&MASK==TAG}
fn newer(n:u16,o:u16)->bool{n.wrapping_sub(o)as i16>0}
fn key(ctx:&MonsterContext<'_>)->Option<Key>{
 let s=gong_network::scope()?;let generation=crate::stationary_world_network::network_generation(ctx)?;
 (!ctx.locally_owned()&&gong_network::matches_scope(ctx,s)&&crate::body_network::scope(ctx)).then_some(Key{scope:s,actor:ctx.actor_address(),generation})
}
pub(super) fn owner_tick(ctx:&MonsterContext<'_>,s:Scope,shots:[Option<Shot>;3]){
 if !ctx.locally_owned()||!gong_network::matches_scope(ctx,s){return}
 let Some(generation)=crate::stationary_world_network::network_generation(ctx)else{return};
 HOST.with(|h|{
  if h.scope!=Some(s)||h.generation!=generation{*h=Host{scope:Some(s),generation,..NO_HOST}}
  for(i,(prior,q))in h.sent.iter_mut().zip(shots).enumerate(){
   if let Some(old)=*prior{if q.is_none_or(|v|v.serial!=old.serial){
    let seq=h.seq.get_or_insert_with(ActionSequence::default).issue();
    if !wire_network::send(ctx,&[header(seq,3),old.serial,i as u32+6,0]){continue}
    *prior=None;
   }}
   let Some(v)=q else{continue};
   if prior.is_some_and(|old|old.serial==v.serial&&old.tick==v.tick){continue}
   let seq=h.seq.get_or_insert_with(ActionSequence::default).issue();
   let a=[header(seq,0),v.serial,v.slot,v.tick];let b=[header(seq,1),v.position[0].to_bits(),v.position[1].to_bits(),v.position[2].to_bits()];
   let c=[header(seq,2),v.velocity[0].to_bits(),v.velocity[1].to_bits(),v.velocity[2].to_bits()];
   if wire_network::send(ctx,&a)&&wire_network::send(ctx,&b)&&wire_network::send(ctx,&c){*prior=Some(Sent{serial:v.serial,tick:v.tick});}
  }
 });
}
pub(crate) fn receive(ctx:&MonsterContext<'_>,w:Words){
 let Some(k)=key(ctx)else{return};if !tagged(&w){return}
 let seq=w[0]as u16;let part=((w[0]>>16)&3)as usize;
 GUEST.with(|g|{
  if g.key!=Some(k){if let Some(old)=g.key{visual::retire(old.generation)}*g=Guest{key:Some(k),..NO_GUEST};}
  if part==3{
   let [_,serial,slot,reserved]=w;if serial==0||!(6..=8).contains(&slot)||reserved!=0{return}
   let x=&mut g.shots[(slot-6)as usize];if serial<x.serial||serial==x.serial&&!newer(seq,x.seq){return}
   *x=Replica{serial,seq,closed:true,..ZERO};return
  }
  let payload=[w[1],w[2],w[3]];
  if let Some(p)=g.parts.iter_mut().flatten().find(|p|p.seq==seq){
   if p.words[part].is_some_and(|x|x!=payload){p.wait=f32::INFINITY;return}p.words[part]=Some(payload);
  }else if let Some(p)=g.parts.iter_mut().find(|x|x.is_none()){
   let mut q=Parts{seq,words:[None;3],wait:0.};q.words[part]=Some(payload);*p=Some(q);
  }
 });
}
fn apply(g:&mut Guest,p:Parts){
 let [Some([serial,slot,tick]),Some(pos),Some(velocity)]=p.words else{return};
 if serial==0||!(6..=8).contains(&slot)||tick>=32||!p.wait.is_finite()||p.wait<0.{return}
 let position=pos.map(f32::from_bits);let velocity=velocity.map(f32::from_bits);
 let length=libm::sqrtf(velocity.into_iter().map(|x|x*x).sum());
 if !position.into_iter().all(f32::is_finite)||!length.is_finite()||(length-500.).abs()>0.02{return}
 let left=((32-tick)as f32*2.-p.wait).min(12.);if left<=0.{return}
 let x=&mut g.shots[(slot-6)as usize];
 if serial<x.serial||serial==x.serial&&(x.closed||!newer(p.seq,x.seq)||x.shot.is_some_and(|q|q.tick>tick)){return}
 *x=Replica{serial,seq:p.seq,closed:false,remaining:left,shot:Some(Shot{serial,slot,tick,position,velocity,last_head:None,nearest:f32::INFINITY,checks:0,gated:0,sight:None,visibility:sight::Gate::default()})};
}
pub(crate) fn peer_tick(ctx:&MonsterContext<'_>){
 let dt=ctx.character().scene_frames();if !dt.is_finite()||dt<0.{return}
 let Some(k)=key(ctx)else{GUEST.with(|g|{if let Some(old)=g.key{visual::retire(old.generation)}*g=NO_GUEST});return};
 let shots=GUEST.with(|g|{
  if g.key!=Some(k){if let Some(old)=g.key{visual::retire(old.generation)}*g=Guest{key:Some(k),..NO_GUEST}}
  for r in &mut g.shots{r.remaining-=dt;if r.remaining<=0.{r.shot=None;}}
  for i in 0..g.parts.len(){let Some(mut p)=g.parts[i]else{continue};if p.words.iter().all(Option::is_some){g.parts[i]=None;apply(g,p);continue}
   p.wait+=dt;g.parts[i]=if p.wait.is_finite()&&p.wait<16.{Some(p)}else{None};
  }
  g.shots.map(|x|x.shot)
 });
 visual::sync(k.actor,k.generation,shots);
}

pub(in crate::binder) fn checkpoint_idle()->bool{GUEST.with(|g|g.shots.iter().all(|s|s.shot.is_none())&&g.parts.iter().all(Option::is_none))}
