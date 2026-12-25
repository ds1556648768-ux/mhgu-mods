//! Actual native world presentation lifecycle replicated separately from HDE.
//! No historical reconstruction or authority/damage transaction on guest.
extern crate alloc;
use alloc::vec::Vec;
use super::*;
use crate::{party_route,body_network,source_visual_clock,ds_sdk::media::Units};
use mhgu_sdk::monster::{context::MonsterContext,network::{self,Words}};
const TAG:u32=0xe6180000;
#[derive(Clone,Copy)]struct Origin{actor:u32,lease:u32,area:u8,key:party_route::Key}
#[derive(Clone,Copy)]enum Event{Birth{token:u32,bank:u8,route:u8,p:[f32;3],angles:[u16;3]},Move(u32,[f32;3]),Close(u32)}
#[derive(Clone,Copy)]struct Fragment{seq:u16,tick:u16,part:[Option<[u32;3]>;2]}
struct Mirrored{token:u32,angles:[u16;3],units:Units}
struct State{source:Option<Origin>,queue:Vec<Event>,key:Option<party_route::Key>,actor:u32,area:u8,seq:u16,newest:Option<u16>,pending:Vec<Fragment>,done:Vec<u16>,known:Vec<u32>,units:Vec<Mirrored>}
static STATE:Shared<State>=Shared::new(State{source:None,queue:Vec::new(),key:None,actor:0,area:255,seq:0,newest:None,pending:Vec::new(),done:Vec::new(),known:Vec::new(),units:Vec::new()});
fn physical(ctx:&MonsterContext<'_>)->Option<party_route::Key>{
 let (key,p,room)=party_route::scope()?;let area=ctx.character().area();
 if !matches!(area,1|2)||room!=area||p.local_area!=area||ctx.spawn()!=key.spawn||ctx.network_controller()!=Some(key.controller)||
    ctx.health().0==0||!ctx.in_active_area()||!body_network::scope(ctx){return None}Some(key)
}
fn scope(s:&mut State,ctx:&MonsterContext<'_>,key:party_route::Key){
 let area=ctx.character().area();let actor=ctx.actor_address();
 if s.actor!=actor||s.area!=area||s.key!=Some(key){
  s.pending.clear();s.done.clear();s.known.clear();s.units.clear();s.newest=None;s.seq=0;
 }
 s.key=Some(key);s.actor=actor;s.area=area;s.units.retain(|v|v.units.live());
}
pub(crate) fn begin(ctx:&MonsterContext<'_>,lease:u32){
 let src=physical(ctx).filter(|_|ctx.locally_owned()&&lease!=0).map(|key|Origin{actor:ctx.actor_address(),lease,area:ctx.character().area(),key});
 STATE.with(|s|{s.source=src;s.queue.clear();if let Some(o)=src{scope(s,ctx,o.key);}});
}
pub(crate) fn end(){STATE.with(|s|{s.source=None;s.queue.clear();});}
pub(crate) fn birth(bank:u8,route:usize,p:[f32;3],angles:[u16;3],token:u32){
 if bank>4||route>255||!p.into_iter().all(f32::is_finite){return}
 STATE.with(|s|if s.source.is_some()&&s.queue.len()<256{
  if token!=0&&!s.known.contains(&token){if s.known.len()>=256{s.known.retain(|&id|super::LIVE.iter().any(|a|a.owner.load(Acquire)==id&&a.unit.load(Acquire)!=0));}if s.known.len()<256{s.known.push(token);}}
  s.queue.push(Event::Birth{token,bank,route:route as u8,p,angles});
 });
}
pub(crate) fn moved(token:u32,p:[f32;3]){
 if token==0||!p.into_iter().all(f32::is_finite){return}
 STATE.with(|s|if s.source.is_some()&&s.queue.len()<256{
  // Preserve the most recent true source position, not every substep.
  for event in s.queue.iter_mut().rev(){match event{Event::Move(t,at)if *t==token=>{*at=p;return},Event::Birth{token:t,..}|Event::Close(t)if *t==token=>break,_=>{}}}
  s.queue.push(Event::Move(token,p));
 });
}
pub(crate) fn closed(token:u32){
 STATE.with(|s|if s.source.is_some()&&token!=0{
  s.known.retain(|&v|v!=token);if s.queue.len()<256{s.queue.push(Event::Close(token));}
 });
}
pub(crate) fn tagged(w:&Words)->bool{w[0]&0xffff0000==TAG}
#[inline(never)]
pub(crate) fn owner_tick(ctx:&MonsterContext<'_>,lease:u32){
 let Some(key)=physical(ctx).filter(|_|ctx.locally_owned())else{end();return};
 let events=STATE.with(|s|{
  if !s.source.is_some_and(|o|(o.actor,o.lease,o.area,o.key)==(ctx.actor_address(),lease,ctx.character().area(),key)){s.queue.clear();return Vec::new()}
  core::mem::take(&mut s.queue)
 });
 for event in events{
  let seq=STATE.with(|s|{let n=s.seq;s.seq=(n+1)&0x7fff;n});let tag=TAG|(u32::from(seq)<<1);
  match event{
   Event::Birth{token,bank,route,p,angles}=>{
    let m=u32::from(bank)<<2|u32::from(route)<<5|u32::from(angles[2])<<16;
    let _=network::send(ctx,&[tag,token,m,u32::from(angles[0])|(u32::from(angles[1])<<16)]);
    let [a,b,c]=p.map(f32::to_bits);let _=network::send(ctx,&[tag|1,a,b,c]);
   },
   Event::Move(token,p)=>{let _=network::send(ctx,&[tag,token,1,0]);let [a,b,c]=p.map(f32::to_bits);let _=network::send(ctx,&[tag|1,a,b,c]);},
   Event::Close(token)=>{let _=network::send(ctx,&[tag,token,2,0]);}
  }
 }
}
#[inline(never)]
pub(crate) fn receive(ctx:&MonsterContext<'_>,w:Words){
 if ctx.locally_owned(){return}
 let Some(key)=physical(ctx)else{return};let Some((_,tick))=source_visual_clock::native_clock()else{return};
 let seq=((w[0]>>1)&0x7fff)as u16;let part=(w[0]&1)as usize;
 STATE.with(|s|{
  scope(s,ctx,key);
  if let Some(last)=s.newest{let d=seq.wrapping_sub(last)&0x7fff;if d!=0&&d<0x4000{s.newest=Some(seq)}else if (last.wrapping_sub(seq)&0x7fff)>128||d!=0&&!s.pending.iter().any(|p|p.seq==seq){return}}else{s.newest=Some(seq)}
  let last=s.newest.unwrap_or(seq);s.done.retain(|&n|(last.wrapping_sub(n)&0x7fff)<=128);
  s.pending.retain(|p|tick.wrapping_sub(p.tick)<=3&&(last.wrapping_sub(p.seq)&0x7fff)<=128);
  if s.done.contains(&seq){return}
  let j=if let Some(i)=s.pending.iter().position(|p|p.seq==seq){i}else{if s.pending.len()>=128{return}s.pending.push(Fragment{seq,tick,part:[None;2]});s.pending.len()-1};
  let data=[w[1],w[2],w[3]];
  if s.pending[j].part[part].is_some_and(|v|v!=data){s.pending.swap_remove(j);s.done.push(seq);return}
  s.pending[j].part[part]=Some(data);
 });
}
fn decode(p:Fragment)->Option<Event>{
 let [token,m,rot]=p.part[0]?;
 match m&3{
  0=>{if m&0xe000!=0{return None}let pos=p.part[1]?.map(f32::from_bits);if !pos.into_iter().all(f32::is_finite){return None}
   let bank=((m>>2)&7)as u8;let route=((m>>5)&255)as u8;
   let valid=match bank{0=>usize::from(route)<DATA.len()/4,1=>usize::from(route)<include_bytes!("recovered_fx_routes.bin").len()/4,
       2=>usize::from(route)<include_bytes!("volcano_stage_fx_route.bin").len()/4,3=>usize::from(route)<include_bytes!("deck_fx_routes.bin").len()/4,4=>usize::from(route)<include_bytes!("flight_fx_routes.bin").len()/4,_=>false};
   if !valid{return None}
   Some(Event::Birth{token,bank,route,p:pos,angles:[rot as u16,(rot>>16)as u16,(m>>16)as u16]})
  },
  1 if m==1&&rot==0&&token!=0=>{let p=p.part[1]?.map(f32::from_bits);p.into_iter().all(f32::is_finite).then_some(Event::Move(token,p))},
  2 if m==2&&rot==0&&token!=0&&p.part[1].is_none()=>Some(Event::Close(token)),_=>None
 }
}
#[inline(never)]
pub(crate) fn replica_tick(ctx:&MonsterContext<'_>){
 let Some(key)=physical(ctx)else{destroy(ctx.actor_address());return};
 let Some((_,tick))=source_visual_clock::native_clock()else{return};
 if !super::peer_prepare(){return}
 let events=STATE.with(|s|{
  scope(s,ctx,key);s.pending.retain(|p|tick.wrapping_sub(p.tick)<=3);
  let mut rows=Vec::new();
  if ctx.locally_owned(){s.pending.clear();return rows}
  // Preserve earlier in-flight birth before its real later move/close.
  let n=s.newest.unwrap_or(0);s.pending.sort_by_key(|p|core::cmp::Reverse(n.wrapping_sub(p.seq)&0x7fff));
  while let Some(p)=s.pending.first().copied(){
    let Some(e)=decode(p)else{break};s.pending.remove(0);s.done.push(p.seq);rows.push(e);
  }rows
 });
 for event in events{
  match event{
   Event::Birth{token,bank,route,p,angles}=>{
    if let Some(units)=unsafe{Units::track_for(ctx.actor_address(),|cb|super::peer_emit(bank,usize::from(route),Anchor::RotatedWorld(p,angles),cb))}{
     STATE.with(|s|if s.key==Some(key){s.units.push(Mirrored{token,angles,units});});
    }
   },
   Event::Move(token,p)=>STATE.with(|s|for v in s.units.iter().filter(|v|v.token==token){v.units.move_to(p,v.angles);}),
   Event::Close(token)=>STATE.with(|s|s.units.retain(|v|v.token!=token)),
  }
 }
}
pub(crate) fn destroy(actor:u32){STATE.with(|s|if s.actor==actor{s.key=None;s.actor=0;s.area=255;s.source=None;s.queue.clear();s.pending.clear();s.done.clear();s.known.clear();s.units.clear();s.newest=None;s.seq=0});}
