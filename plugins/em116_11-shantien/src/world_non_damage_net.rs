// Real original high-roar / heavy-tremor native class2 source. Authority
// sends the current accepted geometry only; each receiver allocates its own
// GU serial and WNR1 action/guard receipt. No directional reaction45 here.
use super::*;
extern crate alloc;
use alloc::vec::Vec;
use mhgu_sdk::{entity::MonsterSpawn,monster::network::{self,ActionSequence,Words}};
const TAG:u32=0xe5d40000;
const MASK:u32=0xfffc0000;
#[derive(Clone,Copy,PartialEq,Eq)]struct Key{actor:u32,spawn:MonsterSpawn,owner:bool,controller:u8,area:u8,generation:u32}
#[derive(Clone,Copy,PartialEq,Eq)]struct Event{source:u32,serial:u16,clip:u16}
#[derive(Clone,Copy)]struct Peer{event:Event,id:u32,serial:u16,seq:u16,stamp:(u16,u16),remaining:f32,closed:bool,local_expired:bool,life:api::Life}
#[derive(Clone,Copy)]struct Assembly{seq:u16,parts:[Option<[u32;3]>;3],wait:f32}
struct State{key:Option<Key>,seq:Option<ActionSequence>,peer:Vec<Peer>,assembly:Vec<Assembly>}
const EMPTY_NET:State=State{key:None,seq:None,peer:Vec::new(),assembly:Vec::new()};
static STATE:Shared<State>=Shared::new(EMPTY_NET);
pub(super) fn party()->bool{crate::stationary_world_network::network_party()}
fn key(ctx:&MonsterContext<'_>)->Option<Key>{
 let spawn=ctx.spawn();let c=ctx.network_controller()?;
 if spawn.kind!=crate::private_host::KIND||ctx.roster_slot().is_none()||c>=4{return None}
 Some(Key{actor:ctx.actor_address(),spawn,owner:ctx.locally_owned(),controller:c,area:ctx.character().area(),generation:crate::stationary_world_network::network_generation(ctx)?})
}
pub(super) fn ready(ctx:&MonsterContext<'_>)->bool{
 party()&&crate::body_network::scope(ctx)&&ctx.character().area()==1&&key(ctx).is_some()&&
 api::world_settlement_ready()&&api::world_action_receipt().is_some()&&api::native_world_commit().is_some()&&
 api::world_shell_binding().is_some()&&api::world_local_receiver().is_some_and(|a|(a.ready)())
}
fn spec(e:Event)->Option<(Spec,&'static Resolved)>{
 let (i,s)=SPECS.iter().copied().enumerate().find(|(_,s)|s.clip==e.clip&&s.area==1&&!s.tracking)?;
 let map=MAPPING[i].as_ref()?;
 matches!(map.non_damage_reason,api::WORLD_REASON_HIGH_ROAR|api::WORLD_REASON_HEAVY_TREMOR).then_some((s,map))
}
fn decode(x:u32,y:u32)->Option<Event>{let e=Event{source:x,serial:y as u16,clip:(y>>16)as u16};(e.source!=0&&e.serial!=u16::MAX&&spec(e).is_some()).then_some(e)}
fn meta(e:Event)->u32{u32::from(e.serial)|(u32::from(e.clip)<<16)}
fn head(seq:u16,part:u32)->u32{TAG|(part<<16)|u32::from(seq)}
pub(crate) fn tagged(w:&Words)->bool{w[0]&MASK==TAG&&w[2]&0xffff8000!=0x8000}
fn newer(a:u16,b:u16)->bool{a.wrapping_sub(b)as i16>0}
fn cancel(ctx:&MonsterContext<'_>,p:&mut Peer){
 if p.id==0{return}
 if let Some((sp,_))=spec(p.event){
  if native_source(ctx,sp,p.id).is_some_and(|n|n.serial==p.serial){ctx.cancel_world_attack(p.id);}
 }
 if let Some(bind)=api::world_shell_binding(){(bind.unbind)(ctx.actor_address(),p.id);}
 p.id=0;
}
fn reset(ctx:&MonsterContext<'_>,s:&mut State,k:Option<Key>){
 if s.key.is_some_and(|old|old.actor==ctx.actor_address()&&old.spawn==ctx.spawn()){for p in &mut s.peer{cancel(ctx,p);}}
 *s=State{key:k,..EMPTY_NET};
}
pub(crate) fn retire_identity(ctx:&MonsterContext<'_>){let k=key(ctx);STATE.with(|s|if s.key!=k{reset(ctx,s,k)});}
pub(crate) fn destroy(actor:u32){STATE.with(|s|if s.key.is_some_and(|k|k.actor==actor){*s=EMPTY_NET});}
pub(super) fn publish(ctx:&MonsterContext<'_>,sp:Spec,id:u32,serial:u16,at:[f32;3],remaining:f32){
 let Some(k)=key(ctx).filter(|k|k.owner)else{return};
 if !ready(ctx)||!remaining.is_finite()||remaining<=0.||remaining>f32::from(sp.duration)*2.||!at.into_iter().all(f32::is_finite){return}
 let e=Event{source:id,serial,clip:sp.clip};if spec(e).is_none(){return}
 let Some((entry,epoch))=crate::body_network::accepted_entry(ctx)else{return};
 let c=ctx.character();let motion=c.motion_frame();let f=motion.frame;let next=motion.next;
 if c.packed_motion()!=sp.clip||!f.is_finite()||f<0.||!next.is_finite()||next< f||next<=sp.marker||ctx.current_action().group!=0{return}
 let seq=STATE.with(|s|{if s.key!=Some(k){reset(ctx,s,Some(k));}s.seq.get_or_insert_with(ActionSequence::default).issue()});
 let a=[head(seq,0),id,meta(e),remaining.to_bits()];
 let b=[head(seq,1),at[0].to_bits(),at[1].to_bits(),at[2].to_bits()];
 let c=[head(seq,2),u32::from(entry)|(u32::from(epoch)<<16),f.to_bits(),next.to_bits()];
 let _=network::send(ctx,&a)&&network::send(ctx,&b)&&network::send(ctx,&c);
}
pub(super) fn publish_close(ctx:&MonsterContext<'_>,clip:u16,id:u32,serial:u16){
 let Some(k)=key(ctx).filter(|k|k.owner)else{return};let e=Event{source:id,serial,clip};if spec(e).is_none(){return}
 let seq=STATE.with(|s|{if s.key!=Some(k){reset(ctx,s,Some(k));}s.seq.get_or_insert_with(ActionSequence::default).issue()});
 let _=network::send(ctx,&[head(seq,3),id,meta(e),0]);
}
fn close(ctx:&MonsterContext<'_>,s:&mut State,e:Event,seq:u16){
 if let Some(p)=s.peer.iter_mut().find(|p|p.event==e){if !newer(seq,p.seq)&&seq!=p.seq{return}cancel(ctx,p);p.seq=seq;p.closed=true;p.remaining=0.;}
 else{s.peer.push(Peer{event:e,id:0,serial:0,seq,stamp:(0,0),remaining:0.,closed:true,local_expired:true,life:api::Life::default()});}
}
pub(crate) fn receive(ctx:&MonsterContext<'_>,w:Words){
 let Some(k)=key(ctx).filter(|k|!k.owner)else{return};if !ready(ctx)||!tagged(&w){return}
 let seq=w[0]as u16;let part=((w[0]>>16)&3)as usize;
 STATE.with(|s|{
  if s.key!=Some(k){reset(ctx,s,Some(k));}
  if part==3{if w[3]==0{if let Some(e)=decode(w[1],w[2]){close(ctx,s,e,seq);}}return}
  let payload=[w[1],w[2],w[3]];
  if let Some(a)=s.assembly.iter_mut().find(|a|a.seq==seq){if a.parts[part].is_none(){a.parts[part]=Some(payload)}else if a.parts[part]!=Some(payload){a.wait=f32::INFINITY;}}
  else if s.assembly.len()<128{let mut a=Assembly{seq,parts:[None;3],wait:0.};a.parts[part]=Some(payload);s.assembly.push(a);}
 });
}
#[derive(Clone,Copy)]struct Snapshot{event:Event,spec:Spec,pos:[f32;3],remaining:f32,stamp:(u16,u16),frame:f32,wait:f32,seq:u16}
fn snapshot(a:Assembly)->Option<Snapshot>{
 let (Some([id,meta,right]),Some(pos),Some([stamp,frame,next]))=(a.parts[0],a.parts[1],a.parts[2])else{return None};
 let e=decode(id,meta)?;let (sp,_)=spec(e)?;let pos=pos.map(f32::from_bits);let right=f32::from_bits(right);let frame=f32::from_bits(frame);let next=f32::from_bits(next);
 let remaining=right-a.wait;
 if !pos.into_iter().all(f32::is_finite)||!right.is_finite()||right>f32::from(sp.duration)*2.||!remaining.is_finite()||remaining<=0.||!a.wait.is_finite()||a.wait<0.||!frame.is_finite()||frame<0.||!next.is_finite()||next<frame||next<=sp.marker{return None}
 Some(Snapshot{event:e,spec:sp,pos,remaining,stamp:(stamp as u16,(stamp>>16)as u16),frame,wait:a.wait,seq:a.seq})
}
fn source_reached(ctx:&MonsterContext<'_>,p:Snapshot)->bool{
 crate::body_network::accepted_entry(ctx)==Some(p.stamp)&&ctx.current_action().group==0&&ctx.character().packed_motion()==p.spec.clip&&ctx.character().area()==1
}
fn apply(ctx:&MonsterContext<'_>,s:&mut State,p:Snapshot){
 if !source_reached(ctx,p)||!ready(ctx){return}
 let f=ctx.character().motion_frame();if f.ended||!f.frame.is_finite()||!f.next.is_finite()||!f.blend.is_finite()||f.blend>0.{return}
 // Use the actually accepted local clip's scene-clock lead if it is ahead of
 // the source sample; no invented absolute synchronized network clock.
 let dt=ctx.character().scene_frames();let delta=f.next-f.frame;let lead=if f.frame>p.frame&&dt.is_finite()&&dt>0.&&delta>0.{(f.frame-p.frame)/delta*dt}else{0.};
 let remaining=p.remaining-(lead-p.wait).max(0.);if !remaining.is_finite()||remaining<=0.{return}
 let Some(l)=local_life_for(ctx,false)else{return};let Some((sp,map))=spec(p.event)else{return};
 let mut id=0;let mut serial=0;
 if let Some(old)=s.peer.iter_mut().find(|x|x.event==p.event){
  if old.closed||!newer(p.seq,old.seq)||old.stamp!=p.stamp{return}old.seq=p.seq;
  if old.life==l{
   if old.local_expired{return}
   if old.id!=0&&native_source(ctx,sp,old.id).is_some_and(|n|n.serial==old.serial){id=old.id;serial=old.serial;}
   else if old.id!=0{cancel(ctx,old);old.local_expired=true;return}
  }else{cancel(ctx,old);old.life=l;old.local_expired=false;}
 }
 if id==0{
  // Original GU default serial allocation on THIS engine, not source serial.
  let s0=Live{owner:ctx.actor_address(),clip:sp.clip,..EMPTY};
  let Some((new,Some(local_serial)))=start(ctx,s0,sp,map,l)else{return};
  id=new;serial=local_serial;
 }
 let accepted=ctx.sweep_world_attack(id,&WorldCapsuleSweep{previous:p.pos,current:p.pos,radius:sp.radius,duration:1.,power:sp.power,amount:0,status_flags:0})&&native_source(ctx,sp,id).is_some_and(|n|n.serial==serial);
 let mut item=Peer{event:p.event,id,serial,seq:p.seq,stamp:p.stamp,remaining:if accepted{remaining}else{0.},closed:false,local_expired:!accepted,life:l};
 if !accepted{cancel(ctx,&mut item);}
 if let Some(old)=s.peer.iter_mut().find(|x|x.event==p.event){*old=item}else{s.peer.push(item);}
}
pub(crate) fn replica_tick(ctx:&MonsterContext<'_>){
 let Some(k)=key(ctx).filter(|k|!k.owner)else{return};let dt=ctx.character().scene_frames();if !dt.is_finite()||dt<0.{return}
 STATE.with(|s|{
  if s.key!=Some(k){reset(ctx,s,Some(k));}
  if !ready(ctx){for p in &mut s.peer{cancel(ctx,p);p.local_expired=true;}s.assembly.clear();return}
  for p in &mut s.peer{
   p.remaining-=dt;
   if p.id!=0&&(p.remaining<=0.||local_life_for(ctx,false)!=Some(p.life)||crate::body_network::accepted_entry(ctx)!=Some(p.stamp)||ctx.character().packed_motion()!=p.event.clip||!spec(p.event).is_some_and(|(sp,_)|native_source(ctx,sp,p.id).is_some_and(|n|n.serial==p.serial))){cancel(ctx,p);p.local_expired=true;}
  }
  let mut i=0;while i<s.assembly.len(){
   let a=s.assembly[i];
   if a.parts.iter().all(Option::is_some){
    if let Some(p)=snapshot(a){if source_reached(ctx,p){s.assembly.swap_remove(i);apply(ctx,s,p);continue}}
    else{s.assembly.swap_remove(i);continue}
   }
   s.assembly[i].wait+=dt;if s.assembly[i].wait>=64.||!s.assembly[i].wait.is_finite(){s.assembly.swap_remove(i);continue}i+=1;
  }
 });
}

pub(super) fn checkpoint_idle()->bool{STATE.with(|s|s.assembly.is_empty()&&s.peer.iter().all(|p|p.closed&&p.id==0))}
