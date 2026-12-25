//! Real GU CommonLarge controller stream. Remote side only plays validated
//! mesh motion; never requests an action, moves the actor or creates hitboxes.
extern crate alloc;
use alloc::collections::BTreeMap;
use mhgu_sdk::{entity::MonsterSpawn,monster::{ActionId,context::MonsterContext,network::{self,ActionSequence,CheckedCodec,Words}},sync::Shared};
use em043_11_source_bindings::{pair_spawn_host as pair,world_net44};
use crate::{world_rx44,checkpoint48};
include!("replication42_slots.rs");
const ACTION:u32=0x47410000;const SNAP:u32=0x47420000;const DEATH58:u32=0x47740000;
#[derive(Clone,Copy,PartialEq)]struct Pose{key:u32,clip:u16,area:u8,rate:u16,frame:f32}
#[derive(Clone,Copy,PartialEq)]struct DeathPose58{key:u32,area:u8,frame:f32,terminal:bool}
struct Stream{spawn:MonsterSpawn,controller:Option<u8>,local:bool,area:u8,checkpoint_tx:checkpoint48::Tx,checkpoint_rx:checkpoint48::Rx,received_handoff:Option<checkpoint48::Saved>,world_order:ActionSequence,world_rx:world_rx44::Rx,entry:ActionSequence,pose_order:ActionSequence,death_order:ActionSequence,death_received:Option<DeathPose58>,death_sent:Option<DeathPose58>,death_repeat:f32,ready:bool,mount_failed:bool,readiness_wait:f32,hunter_ready:bool,hunter_wait:f32,sent:Option<Pose>,received:Option<Pose>,played:Option<Pose>}
impl Stream{fn new(c:&MonsterContext<'_>)->Self{Self{spawn:c.spawn(),controller:c.network_controller(),local:c.locally_owned(),area:c.character().area(),checkpoint_tx:Default::default(),checkpoint_rx:Default::default(),received_handoff:None,world_order:Default::default(),world_rx:Default::default(),entry:Default::default(),pose_order:Default::default(),death_order:Default::default(),death_received:None,death_sent:None,death_repeat:0.,ready:false,mount_failed:false,readiness_wait:0.,hunter_ready:false,hunter_wait:60.,sent:None,received:None,played:None}}}
static STATES:Shared<BTreeMap<u32,Stream>>=Shared::new(BTreeMap::new());
fn live(c:&MonsterContext<'_>)->bool{mhgu_sdk::service::on_game_thread()&&c.kind().0==2859&&c.actor_address()!=0&&c.spawn().set_id!=u16::MAX&&c.network_controller().is_some()}
fn state<R>(c:&MonsterContext<'_>,f:impl FnOnce(&mut Stream)->R)->Option<R>{
 if !live(c){return None}let actor=c.actor_address();let spawn=c.spawn();let controller=c.network_controller();
 let (v,retired,departed)=STATES.with(|s|{let old=s.entry(actor).or_insert_with(||Stream::new(c));let mut retired=alloc::vec::Vec::new();let mut departed=false;if old.spawn!=spawn{*old=Stream::new(c)}else if old.controller!=controller||old.local!=c.locally_owned()||old.area!=c.character().area(){let ready=old.ready;let mount_failed=old.mount_failed;let hunter_ready=old.hunter_ready;retired=old.world_rx.retire();departed=old.local&&!c.locally_owned()&&old.controller!=controller;let handoff=if old.controller!=controller&&c.locally_owned(){old.checkpoint_rx.latest.filter(|p|Some(p.sender)==old.controller)}else{None};*old=Stream::new(c);old.ready=ready;old.mount_failed=mount_failed;old.hunter_ready=hunter_ready;old.received_handoff=handoff;} (f(old),retired,departed)});
 for (wire,h) in retired{world_net44::remember52(c,wire);if let Some(h)=h{world_net44::peer_cancel(c,h);}}if departed{world_net44::depart_owner52(c);}Some(v)
}
fn action(a:ActionId)->u32{u32::from(a.group)|(u32::from(a.slot)<<8)}
fn key(c:&MonsterContext<'_>)->u32{action(c.current_action())|(u32::from(c.action_seed())<<16)}
fn limit(clip:u16)->Option<f32>{MOTIONS.iter().find_map(|&(a,b)|(a==clip).then_some(f32::from(b)))}
fn valid(p:Pose)->bool{p.frame.is_finite()&&p.frame>=0.&&limit(p.clip).is_some_and(|n|p.frame<n)&&p.rate<=4096&&p.area!=u8::MAX}
extern "C" fn pack(c:&MonsterContext<'_>,a:ActionId,out:&mut Words){
 *out=[0;4];if !c.locally_owned(){return}
 if let Some(w)=state(c,|s|[ACTION|u32::from(s.entry.issue()),action(a),0,0]){*out=w;}
}
extern "C" fn unpack(c:&MonsterContext<'_>,a:ActionId,w:&Words)->bool{
 if c.locally_owned()||w[0]&0xffff0000!=ACTION||w[1]!=action(a)||w[2]!=0||w[3]!=0{return false}
 state(c,|s|s.entry.accept(c,w[0] as u16)).unwrap_or(false)
}
extern "C" fn receive(c:&MonsterContext<'_>,w:&Words){
 if c.locally_owned(){return}
 if w[0]&0xffff0000==DEATH58{
   let p=DeathPose58{key:w[1],area:w[2]as u8,terminal:w[2]&0x100!=0,frame:f32::from_bits(w[3])};
   if w[2]&!0x1ff!=u32::from(364u16)<<16||p.area!=c.character().area()||p.key!=key(c)||c.current_action().group!=11||c.health().0!=0||!p.frame.is_finite()||!(0. ..=562.).contains(&p.frame)||!p.terminal&&p.frame>=561.{return}
   state(c,|s|if s.death_order.accept(c,w[0]as u16){s.death_received=Some(p);});return
 }
 if state(c,|s|s.checkpoint_rx.receive(c,w))==Some(true){return}
 if state(c,|s|s.world_rx.receive(c,w))==Some(true){return}
 if w[0]&0xffff0000!=SNAP{return}
 let p=Pose{key:w[1],clip:256|(w[2]&255) as u16,area:(w[2]>>8) as u8,rate:(w[2]>>16) as u16,frame:f32::from_bits(w[3])};if !valid(p){return}
 state(c,|s|if s.pose_order.accept(c,w[0] as u16){s.received=Some(p);});
}
pub static CODEC:CheckedCodec=CheckedCodec{pack,unpack,snapshot:Some(receive)};
pub fn peer_mount_failed(c:&MonsterContext<'_>){state(c,|s|s.mount_failed=true);}
pub fn peer_readiness_poll(c:&MonsterContext<'_>)->bool{
 let dt=c.character().scene_frames();
 if !dt.is_finite()||dt<=0.{return false}
 state(c,|s|{if s.ready||s.mount_failed{return false}s.readiness_wait+=dt;if s.readiness_wait>=60.{s.readiness_wait%=60.;true}else{false}}).unwrap_or(false)
}
/// Actual guest watches use the same verified actor/spawn and true engine
/// scene callbacks, independently of mounted ARC readiness. All FNH1 rows
/// accepted by the provider are idempotent for this exact owner and life.
#[inline(never)] pub fn peer_hunter_poll(c:&MonsterContext<'_>)->bool{
 if c.locally_owned()||c.health().0==0||pair::observed_attempt(c).is_none(){return false}
 let dt=c.character().scene_frames();if !dt.is_finite()||dt<=0.{return false}
 state(c,|s|{if s.hunter_ready{return false}s.hunter_wait+=dt;if s.hunter_wait>=60.{s.hunter_wait%=60.;true}else{false}}).unwrap_or(false)
}
#[inline(never)] pub fn peer_hunter_ready(c:&MonsterContext<'_>){if !c.locally_owned()&&pair::observed_attempt(c).is_some(){state(c,|s|s.hunter_ready=true);}}
#[inline(never)]
pub fn peer_ready(c:&MonsterContext<'_>){if !c.locally_owned()&&pair::observed_attempt(c).is_some(){state(c,|s|s.ready=true);}}
/// Send only an actual original M108 death sample on the current source
/// authority after its native death handler accepted. Independent from the
/// live-pose/AI stream; no HP or quest outcome is sent.
#[inline(never)]pub fn owner_death58(c:&MonsterContext<'_>){
 if !c.locally_owned()||c.health().0!=0||c.current_action().group!=11||c.character().packed_motion()!=364{return}let m=c.character().motion_frame();let dt=c.character().scene_frames();if !m.frame.is_finite()||!(0. ..=562.).contains(&m.frame)||!m.ended&&m.frame>=561.{return}
 let p=DeathPose58{key:key(c),area:c.character().area(),frame:m.frame,terminal:m.ended};let packet=state(c,|s|{if dt.is_finite()&&dt>0.{s.death_repeat+=dt}if s.death_sent.is_some_and(|old|old.key==p.key&&old.area==p.area&&old.terminal==p.terminal&&p.frame>=old.frame&&p.frame-old.frame<12.&&s.death_repeat<30.){return None}Some([DEATH58|u32::from(s.death_order.issue()),p.key,u32::from(p.area)|(u32::from(p.terminal)<<8)|(u32::from(364u16)<<16),p.frame.to_bits()])}).flatten();if let Some(w)=packet{if network::send(c,&w){state(c,|s|{s.death_sent=Some(p);s.death_repeat=0.;});}}
}
#[inline(never)]pub fn peer_death_pose58(c:&MonsterContext<'_>)->Option<(f32,bool)>{if c.locally_owned()||c.health().0!=0||c.current_action().group!=11||pair::observed_attempt(c).is_none(){return None}state(c,|s|s.death_received.filter(|p|s.ready&&p.key==key(c)&&p.area==c.character().area()).map(|p|(p.frame,p.terminal))).flatten()}
#[inline(never)]pub fn death_clean58(c:&MonsterContext<'_>){if c.health().0!=0||c.current_action().group!=11{return}let retired=STATES.with(|s|s.get_mut(&c.actor_address()).filter(|s|s.spawn==c.spawn()).map(|s|s.world_rx.retire()).unwrap_or_default());for (wire,h) in retired{world_net44::remember52(c,wire);if let Some(h)=h{world_net44::peer_cancel(c,h);}}world_net44::death_retire58(c);}
pub fn retire(a:u32){pair::death_forget58(a);world_net44::retire(a);STATES.with(|s|{s.remove(&a);});}
#[inline(never)]
fn world_owner_tx(c:&MonsterContext<'_>){
 for event in world_net44::outgoing(c){let Some(tx)=state(c,|s|s.world_order.issue())else{return};let (packets,n)=world_rx44::packets(tx,event);
    if packets.into_iter().take(n).all(|w|network::send(c,&w)){world_net44::sent(c,event);}}
}
#[inline(never)]
fn world_peer_tick(c:&mut MonsterContext<'_>){
 let dt=c.character().scene_frames();let Some((items,expired))=state(c,|s|{let items=s.world_rx.advance(dt,s.ready&&s.hunter_ready);let expired=s.world_rx.expire();(items,expired)})else{return};
 for h in expired{world_net44::peer_cancel(c,h);}
 for w in items{if w.cancel{if let Some(h)=state(c,|s|s.world_rx.take_cancel(w.id)).flatten(){world_net44::peer_cancel(c,h);}continue}
    if let Some(h)=state(c,|s|s.world_rx.moving_handle(&w)).flatten(){
       if !world_net44::peer_move(c,&w,h)||state(c,|s|s.world_rx.moved(&w))!=Some(true){state(c,|s|s.world_rx.take_cancel(w.id));world_net44::peer_cancel(c,h);}continue
    }
    if state(c,|s|s.world_rx.wanted(&w))!=Some(true){continue}
    if let Some(h)=world_net44::peer_create(c,&w){if state(c,|s|s.world_rx.accept(&w,h))!=Some(true){world_net44::peer_cancel(c,h);}}else if w.moving&&world_net44::limit(w.row,false).is_some_and(|t|w.elapsed>=t){state(c,|s|s.world_rx.close(w.id));}
 }
}
#[inline(never)]pub fn checkpoint_candidate(c:&MonsterContext<'_>)->Option<checkpoint48::Saved>{state(c,|s|s.received_handoff.filter(|v|checkpoint48::matches_native(c,v))).flatten()}
#[inline(never)]pub fn owner_tick(c:&MonsterContext<'_>){
 if !c.locally_owned()||c.health().0==0{return}
 if pair::admitted_attempt(c).is_none(){return}
 for r in world_net44::take_remote_receipts53(c){forge::log::prelude::info!("T157 HRU1 actual guest settled receipt owner={} slot={} member={} generation={} quest={} life={} serial={} event={:?} outcome={} result={} hp={}=>{}",c.actor_address(),r.sender_slot,r.sender,r.sender_generation,r.remote_quest,r.remote_life,r.native_serial,r.rule,r.outcome,r.native_result,r.hp_before,r.hp_after);}
 world_owner_tx(c);
 if let Some(mut tx)=state(c,|s|core::mem::take(&mut s.checkpoint_tx)){tx.publish(c);state(c,|s|s.checkpoint_tx=tx);}
 let f=c.character().motion_frame();let clip=c.character().packed_motion();let dt=c.character().scene_frames();let Some(end)=limit(clip)else{return};
 if f.ended||!dt.is_finite()||dt<=0.||!f.next.is_finite()||!f.frame.is_finite()||f.next<f.frame||f.frame>=end{return}
 // This is the actual next playhead sampled by GU, not a guessed source
 // rate. Quantize only the transmitted visual speed to 1/256.
 let r=(f.next-f.frame)/dt;if !r.is_finite()||!(0. ..=16.).contains(&r){return}
 let p=Pose{key:key(c),clip,area:c.character().area(),rate:(r*256.) as u16,frame:f.frame};if !valid(p){return}
 let w=state(c,|s|{if s.sent.is_some_and(|v|v.key==p.key&&v.clip==p.clip&&v.area==p.area&&v.rate==p.rate&&p.frame>=v.frame&&p.frame-v.frame<12.){return None}Some([SNAP|u32::from(s.pose_order.issue()),p.key,u32::from(p.clip&255)|(u32::from(p.area)<<8)|(u32::from(p.rate)<<16),p.frame.to_bits()])}).flatten();
 if let Some(w)=w{if network::send(c,&w){state(c,|s|s.sent=Some(p));}}
}
/// Called by the existing team on_action_tick on peers (on_think is owner only).
#[inline(never)]
pub fn peer_tick(c:&mut MonsterContext<'_>){
 if c.locally_owned()||pair::observed_attempt(c).is_none()||c.health().0==0{return}
 let current=key(c);let x=state(c,|s|{let p=s.received.filter(|p|s.ready&&p.key==current&&p.area==c.character().area()&&s.played!=Some(*p))?;Some((p,s.played))}).flatten();
 let Some((p,old))=x else{world_peer_tick(c);return};if !valid(p){world_peer_tick(c);return}
 let actual=c.character().motion_frame();let packed=c.character().packed_motion();
 // Play on genuine received clip/action edge, loop edge or real terminal mismatch only.
 // Avoid restarting every periodic packet (the original flicker issue).
 if packed!=p.clip||old.is_none_or(|v|v.key!=p.key||v.clip!=p.clip||v.area!=p.area||v.frame>p.frame)||actual.ended{
    c.play_clip_blended(p.clip,p.frame as u32,0.);
 }
 if c.character().packed_motion()==p.clip{c.set_motion_speed(f32::from(p.rate)/256.);state(c,|s|s.played=Some(p));}
 world_peer_tick(c);
}


#[inline(never)]pub fn adopt_checkpoint(c:&mut MonsterContext<'_>)->bool{
 let Some(v)=checkpoint_candidate(c).filter(|x|matches!(x.words[50],1|2)&&x.words[59]==1||x.words[50]==3&&x.words[59]==2||x.words[50]==4&&x.words[59]==3||x.words[50]==5&&x.words[59]==4||matches!(x.words[50],6|7)&&x.words[59]==5||matches!(x.words[50],8|9|10)&&x.words[59]==x.words[50]-2)else{return false};
 let Some((d,h,t))=crate::formal_archive::handoff_mount48()else{return false};
 if !pair::adopt_checkpoint48(c,v.words,v.sender,v.members,d,em043_11_source_bindings::world_contact::ArcIdentity{hde:h,hts:t},forge::mem::text_addr()){return false}
 state(c,|s|s.received_handoff=None);true
}
