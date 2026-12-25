//! Actual original pull gauge owner/peer split, with typed MUP1 input and
//! checked MRP1 owner-only snapshots. Original HD 10D16EC0, 10D17070,
//! 1090447C and 10904DB1: each eligible hunter requires 32; source owns
//! accumulated gauge, guest contributes actual edge deltas every 10 ticks.
use super::*;
use crate::gong_network::{self,Scope};
use mhgu_sdk::{hunter::{Hunter,party::{Member,Role,Roster}},monster::{network::{self,ActionSequence,Words}},scene::Scene,service,sync::Shared};
const TAG:u32=0xe5f00000;
const CHANNEL:u32=u32::from_le_bytes(*b"SPUL");
#[repr(C)]struct Request {owner:u32,sender:u32,sender_generation:u32,quest_number:u32,sender_slot:u8,part:u8,controller:u8,area:u8,words:[u32;6]}
#[repr(C)]struct Mup {bind:extern "C" fn(u32,extern "C" fn(&Request))->bool,send:extern "C" fn(u32,u32,&[u32;5])->bool}
const _:()=assert!(core::mem::size_of::<Request>()==44);
fn mup()->Option<&'static Mup>{unsafe{service::find_on_game_thread(c"mhgu::MonsterPeerRequestV1",u32::from_le_bytes(*b"MUP1"))}}
fn eligible(m:Member)->bool{
 crate::quest_party::active_member(m)&&unsafe{m.hunter()}.is_some_and(|h|h.is_quest()&&h.area()==1&&h.in_displayed_area()&&unsafe{h.is_alive()})
}
pub(super) fn target(_ctx:&MonsterContext<'_>)->u32{
 // Native GU human player and source local/remote records only. AI/Palico
 // are not represented as input senders under this contract.
 unsafe{Roster::current()}.map(|r|r.iter().filter(|m|eligible(*m)).count().clamp(1,4)as u32*32).unwrap_or(32)
}
fn local()->Option<Member>{let h=unsafe{Hunter::local()}?;let m=mhgu_sdk::hunter::party::member(h.actor_address())?;(m.role==Role::Player&&eligible(m)).then_some(m)}
fn active_scope(ctx:&MonsterContext<'_>)->Option<Scope>{
 let s=gong_network::scope()?;
 (crate::body_network::scope(ctx)&&ctx.character().area()==1&&ctx.network_controller()==Some(s.controller)).then_some(s)
}
pub(super) fn authority_hunter(ctx:&MonsterContext<'_>,lease:u32)->Option<u32>{
 let s=active_scope(ctx)?;let m=local()?;
 if m.slot!=s.controller||!native::facility_authority(ctx,lease,s.quest,s.descriptor)||!(mup()?.bind)(CHANNEL,receive_input){return None}
 Some(m.actor)
}
#[derive(Clone,Copy)]struct Input {member:Option<Member>,total:u32,batch:u32}
const NONE:Input=Input{member:None,total:0,batch:0};
#[derive(Clone,Copy)]struct Snap{scope:Scope,actor:u32,lease:u32,serial:u32,state:u8,phase:u8,clock:i32,stage:u32,gauge:u16,target:u16}
struct Owner{snap:Option<Snap>,seq:Option<ActionSequence>,counts:[Input;4],last:Option<[u32;3]>,refresh:u32,retired:u32}
const NO_OWNER:Owner=Owner{snap:None,seq:None,counts:[NONE;4],last:None,refresh:0,retired:0};
static OWNER:Shared<Owner>=Shared::new(NO_OWNER);
#[derive(Clone,Copy)]struct Sender{member:Option<Member>,serial:u32,stage:u32,source_origin:u32,frames:f32,held:u16,axes:u8,edge:bool,total:u32,batch:u32}
const NO_SENDER:Sender=Sender{member:None,serial:0,stage:0,source_origin:0,frames:0.,held:0,axes:0,edge:false,total:0,batch:0};
struct Peer{snap:Option<Snap>,seq:Option<ActionSequence>,sender:Sender,since:f32}
const NO_PEER:Peer=Peer{snap:None,seq:None,sender:NO_SENDER,since:f32::INFINITY};
static PEER:Shared<Peer>=Shared::new(NO_PEER);
pub(crate) fn reset_hub(){OWNER.with(|s|*s=NO_OWNER);PEER.with(|s|*s=NO_PEER);}
fn same(a:Snap,b:Snap)->bool{(a.scope,a.actor,a.serial)==(b.scope,b.actor,b.serial)}
pub(super) fn clear_owner(lease:u32){OWNER.with(|o|if o.snap.is_some_and(|s|s.lease==lease){*o=NO_OWNER});}
fn pack(s:Snap)->[u32;3]{
 [s.serial,u32::from(s.clock as i16 as u16)|(s.stage.min(65535)<<16),u32::from(s.state)|(u32::from(s.gauge)<<8)|(u32::from(s.target)<<16)|(u32::from(s.phase)<<24)]
}
pub(super) fn publish(ctx:&MonsterContext<'_>,s:&Track){
 let Some(scope)=active_scope(ctx)else{return};if authority_hunter(ctx,s.lease).is_none(){return}
 let target=target(ctx) as u16;let snap=Snap{scope,actor:s.actor,lease:s.lease,serial:s.serial,state:s.state as u8,phase:s.phase,clock:s.clock,stage:s.stage_tick,gauge:s.gauge.min(u32::from(target))as u16,target};
 OWNER.with(|o|{
  if o.snap.is_none_or(|x|!same(x,snap)){*o=NO_OWNER}
  o.snap=Some(snap);let p=pack(snap);
  // Preserve actual current source frame and bounded periodic current-state
  // refresh; no guest manufactures source result or repeats an old film.
  o.refresh=o.refresh.saturating_add(1);if o.last!=Some(p)||o.refresh>=10{
   let seq=o.seq.get_or_insert_with(ActionSequence::default).issue();
   if network::send(ctx,&[TAG|u32::from(seq),p[0],p[1],p[2]]){o.last=Some(p);o.refresh=0;}
  }
 });
}
pub(crate) fn tagged(w:&Words)->bool{w[0]&0xffff0000==TAG}
pub(crate) fn receive(ctx:&MonsterContext<'_>,w:Words){
 if ctx.locally_owned()||!tagged(&w){return}let Some(scope)=active_scope(ctx)else{return};
 let [_,serial,t,info]=w;let state=info as u8;let gauge=((info>>8)&255)as u16;let target=((info>>16)&255)as u16;let phase=(info>>24)as u8;
 if serial==0||state>State::Rise as u8||!matches!(phase,1|2)||!matches!(target,32|64|96|128)||gauge>target{return}
 let clock=i32::from(t as i16);let stage=t>>16;if clock< -2||clock>191{return}
 let snap=Snap{scope,actor:ctx.actor_address(),lease:0,serial,state,phase,clock,stage,gauge,target};
 PEER.with(|p|{
  if p.snap.is_none_or(|x|x.scope!=scope||x.actor!=snap.actor){*p=NO_PEER}
  if !p.seq.get_or_insert_with(ActionSequence::default).accept(ctx,w[0]as u16){return}
  if p.snap.is_some_and(|x|x.serial==serial&&x.stage>stage){return}
  if p.snap.is_none_or(|x|!same(x,snap)){p.sender=NO_SENDER;}
  p.snap=Some(snap);p.since=0.;
 })
}
extern "C" fn receive_input(p:&Request){
 if p.words[0]!=CHANNEL||p.part!=0||p.sender_slot>=4||p.sender_generation==0||p.area!=1||p.sender_slot==p.controller{return}
 let Some(ctx)=(unsafe{MonsterContext::from_raw(p.owner)})else{return};let Some(scope)=active_scope(&ctx)else{return};
 if !ctx.locally_owned()||scope.controller!=p.controller{return}
 let Some(Scene::Quest(q))=Scene::current()else{return};if p.quest_number!=q.number(){return}
 let Some(m)=mhgu_sdk::hunter::party::member(p.sender).filter(|m|m.role==Role::Remote&&m.slot==p.sender_slot&&m.generation==p.sender_generation&&eligible(*m))else{return};
 let [_,serial,batch,total,source_stage,reserved]=p.words;
 if serial==0||batch==0||reserved!=0||total>batch.saturating_mul(10)||source_stage==0{return}
 OWNER.with(|o|{
  let Some(s)=o.snap.filter(|s|s.scope==scope&&s.actor==p.owner&&s.serial==serial&&s.state==State::Pull as u8&&source_stage<=s.stage)else{return};
  // Source stage bounds actual remote authored age. Delayed/repeated
  // contribution batches cannot exceed one input per original tick.
  if total>s.stage||batch>1+s.stage/10{return}
  let slot=&mut o.counts[m.index()];
  if let Some(old)=slot.member.filter(|old|*old!=m){
   if old.current(){return}
   o.retired=o.retired.saturating_add(slot.total);*slot=NONE;
  }
  if batch<=slot.batch||total<slot.total||total-slot.total>(batch-slot.batch).saturating_mul(10){return}
  slot.member=Some(m);slot.total=total;slot.batch=batch;
 });
}
pub(super) fn owner_input(ctx:&MonsterContext<'_>,s:&Track,edge:bool)->u32{
 let Some(scope)=active_scope(ctx)else{return s.gauge};let Some(m)=local()else{return s.gauge};
 OWNER.with(|o|{
  let Some(snap)=o.snap.filter(|x|x.scope==scope&&x.actor==s.actor&&x.serial==s.serial)else{return s.gauge};let _=snap;
  let l=&mut o.counts[m.index()];
  if let Some(old)=l.member.filter(|old|*old!=m){if old.current(){return s.gauge}o.retired=o.retired.saturating_add(l.total);*l=NONE;}
  l.member=Some(m);if edge{l.total=l.total.saturating_add(1);}
  // Source original +580 is cumulative, including inputs made before a
  // participant leaves the area. Current eligible count supplies target.
  o.retired.saturating_add(o.counts.iter().map(|i|i.total).sum::<u32>())
 })
}
pub(crate) fn peer_tick(ctx:&MonsterContext<'_>){
 let Some(scope)=active_scope(ctx)else{PEER.with(|p|*p=NO_PEER);return};if ctx.locally_owned(){return}
 let Some(m)=local()else{PEER.with(|p|p.sender=NO_SENDER);return};
 let dt=ctx.character().scene_frames();if !dt.is_finite()||dt<=0.||dt>4.{return}
 let Some(api)=mup()else{return};if !(api.bind)(CHANNEL,receive_input){return}
 PEER.with(|p|{
  p.since+=dt;if !p.since.is_finite()||p.since>60.{return}
  let Some(s)=p.snap.filter(|s|s.scope==scope&&s.actor==ctx.actor_address()&&s.state==State::Pull as u8&&ctx.character().packed_motion()==154)else{return};
  let pad=unsafe{Buttons::native(m.actor)};let axes=axes_now(m.actor);
  let v=&mut p.sender;
  if v.member!=Some(m)||v.serial!=s.serial{*v=Sender{member:Some(m),serial:s.serial,source_origin:s.stage,held:pad.held,axes,..NO_SENDER};}
  v.edge|=(pad.pressed&pad.held&!v.held)!=0||(axes&!v.axes)!=0;v.held=pad.held;v.axes=axes;
  // Consume only real elapsed source stages after this peer joined the
  // current receipt. A refused native M154/155/156 admission freezes source
  // age; late join must not consume pre-join historical ticks.
  let budget=s.stage.saturating_sub(v.source_origin);
  if v.stage>=budget{v.frames=0.;}else{v.frames+=dt*0.5;}
  while v.frames>=1.&&v.stage<budget{v.frames-=1.;v.stage=v.stage.saturating_add(1);if v.edge{v.total=v.total.saturating_add(1);v.edge=false;}
   if v.stage%10==0{v.batch=v.batch.saturating_add(1);}
  }
  if v.stage>=budget{v.frames=0.;}
  if v.batch!=0&&v.stage%10==0&&s.stage!=0{
   // Monotone cumulative count and batch ID preserve original contribution
   // semantics even if native transport retries a packet.
   let _=(api.send)(s.actor,CHANNEL,&[s.serial,v.batch,v.total,s.stage,0]);
  }
 });
}
fn view(observer:u32)->Option<Snap>{
 let m=local()?;if m.actor!=observer{return None}
 let scope=gong_network::scope()?;
 let snap=if m.slot==scope.controller{OWNER.with(|o|o.snap)}else{PEER.with(|p|if p.since<=60.{p.snap}else{None})}?;
 if snap.scope!=scope{return None}
 let ctx=unsafe{MonsterContext::from_raw(snap.actor)}?;
 if active_scope(&ctx)!=Some(scope){return None}
 let want=match snap.state{1|2|3=>154,4=>155,5=>156,_=>0};
 if want!=0&&ctx.character().packed_motion()!=want{return None}
 Some(snap)
}
pub(super) fn hud(observer:u32)->Option<(u16,u16)>{let s=view(observer)?;(s.state==State::Pull as u8).then_some((s.gauge,s.target))}
pub(super) fn camera(observer:u32)->Option<(usize,usize)>{
 let s=view(observer)?;let clock=s.clock.max(0);
 match s.state{1|2|3=>Some((5,clock.min(DRAG_CLOCK-1)as usize)),4 if clock<SUCCESS_DURATION-2=>Some((6,clock as usize)),5 if clock<FAILURE_DURATION-2=>Some((7,clock as usize)),_=>None}
}

pub(in crate::binder_pull) fn checkpoint_idle()->bool{PEER.with(|p|p.snap.is_none())}

pub(in crate::binder_pull) fn settled_peer()->bool{PEER.with(|p|p.snap.is_none_or(|v|matches!(v.state,8|9|11)))}
