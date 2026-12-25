//! Native source route state (not a teleport or a new source actor).
//! Each actual player uses their own native camp exit, independent of authority.
use mhgu_sdk::{entity::MonsterSpawn,hunter::{Hunter,party::{Roster,Role}},monster::{context::MonsterContext,network::{self,Words,ActionSequence}},scene::Scene,sync::Shared};
use crate::{native,quest_party,formal_deck,source_visual_clock};
const TAG:u32=0xe5f30000;
const CHANNEL:u32=u32::from_le_bytes(*b"SHRT")&0x3fffffff;
use crate::quest_peer::{self,QuestScope,Record,Rnp};
fn rnp_ready()->Option<&'static Rnp>{let a=quest_peer::rnp()?;(a.bind)(CHANNEL,receive_peer).then_some(a)}
#[derive(Clone,Copy,PartialEq,Eq)]
pub(super) struct Key{pub quest:u32,pub descriptor:u32,pub spawn:MonsterSpawn,pub controller:u8,pub generation:u32,pub local_generation:u32}
#[derive(Clone,Copy,PartialEq,Eq)]
struct Status{room:u8,phase:u8,mode:u8}
#[derive(Clone,Copy)]
struct Seen{key:Key,status:Status,tick:u16,serial:u16}
struct Stream{key:Option<Key>,sequence:Option<ActionSequence>,sent:Option<Status>,elapsed:f32,seen:Option<Seen>}
const EMPTY:Stream=Stream{key:None,sequence:None,sent:None,elapsed:0.,seen:None};
static STREAM:Shared<Stream>=Shared::new(EMPTY);
pub(super) fn tagged(w:&Words)->bool{w[0]&0xffff0000==TAG}
pub(super) fn scope()->Option<(Key,quest_party::Party,u8)>{
 if !crate::private_host::final_files_present(){return None}
 let party=quest_party::network_hunt()?;let local_generation=party.generation[party.local_slot as usize];if local_generation==0||party.loaded&(1<<party.local_slot)==0{return None}
 let (quest,descriptor)=native::network_session()?;
 let Scene::Quest(q)=Scene::current()?else{return None};
 if q.number()!=party.quest||q.map_id()!=formal_deck::MAP||q.is_night(){return None}
 let mut bodies=q.monsters().filter(|m|m.spawn().kind==crate::private_host::KIND&&m.spawn().set_id!=u16::MAX&&m.health().0>0);
 let body=bodies.next()?;if bodies.next().is_some(){return None}
 let controller=body.network_controller()?;if controller>=4{return None}
 let roster=unsafe{Roster::current()}?;let member=roster.get(controller as usize)?;
 if !party.member(member,false)||member.slot!=controller{return None}
 let h=unsafe{member.hunter()}?;let room=body.area();
 // A native participant may load late or be elsewhere. Only the actual
 // current monster authority's real hunter/room must agree.
 if !matches!(room,1|2)||h.area()!=room||!h.is_quest()||!unsafe{h.is_alive()}{return None}
 Some((Key{quest,descriptor,spawn:body.spawn(),controller,generation:member.generation,local_generation},party,room))
}
fn with<R>(key:Key,f:impl FnOnce(&mut Stream)->R)->R{
 STREAM.with(|s|{if s.key!=Some(key){*s=Stream{key:Some(key),..EMPTY}}f(s)})
}
pub(super) fn reset(){STREAM.with(|s|*s=EMPTY)}
fn decode(w:Words)->Option<Status>{
 if !tagged(&w)||w[2]>>24!=0||w[3]!=0{return None}
 let s=Status{room:w[2]as u8,phase:(w[2]>>8)as u8,mode:(w[2]>>16)as u8};
 // Original source phases 1/2/3 commit the corresponding map music.
 // Room 0 is explicit no-travel while collapse is pending.
 (s.phase<=3&&s.mode==s.phase&&match s.room{1=>s.phase<3,2=>s.phase==3,0=>true,_=>false}).then_some(s)
}
pub(super) fn publish(ctx:&MonsterContext<'_>,lease:u32,phase:u8){
 let Some((key,party,room))=scope()else{return};
 if !ctx.locally_owned()||ctx.spawn()!=key.spawn||ctx.network_controller()!=Some(key.controller)||party.local_slot!=key.controller||ctx.character().area()!=room||phase>3{return}
 // Only the source-controlled original final receipt is proof of the volcano
 // route. Native actor room alone is not the collapse result.
 let route=crate::final_live::camp_exit(ctx.actor_address(),lease);
 let room=match (phase,room,route){(0..=2,1,Some(1))=>1,(3,2,Some(2))=>2,_=>0};
 let status=Status{room,phase,mode:phase};let dt=ctx.character().scene_frames();if !dt.is_finite()||dt<=0.{return}
 let Some((_,tick))=source_visual_clock::native_clock()else{return};
 let words=with(key,|s|{
   if let Some(seen)=s.seen.as_mut(){if seen.status==status{seen.tick=tick;}}s.elapsed+=dt;
   if s.sent==Some(status)&&s.elapsed<30.{return None}
   let seq=s.sequence.get_or_insert_with(ActionSequence::default).issue();s.seen=Some(Seen{key,status,tick,serial:seq});
   Some([TAG|u32::from(seq),u32::from(key.spawn.set_id)|(u32::from(key.spawn.revision)<<16),
    u32::from(status.room)|(u32::from(status.phase)<<8)|(u32::from(status.mode)<<16),0])
 });
 if let Some(w)=words{
  let mut submitted=network::send(ctx,&w);
  // RNP1 is authenticated native peer transport independent of the
  // local active monster registration. It does not confer authority itself.
  if let Some(a)=rnp_ready(){
   let mut r=QuestScope::default();
   if (a.scope)(&mut r)&&r.quest==party.quest&&r.local==key.controller&&r.generation[usize::from(r.local)]==key.generation{
    let mut all=true;
    for dest in 0u8..4{if dest!=r.local&&r.departed&r.loaded&(1<<dest)!=0{
      all &= (a.send)(dest,CHANNEL,&[w[0],w[1],w[2],w[3],u32::from(key.spawn.kind)]);
    }}
    submitted|=all; // periodic retry remains; submit is never delivery.
   }
  }
  if submitted{with(key,|s|{s.sent=Some(status);s.elapsed=0.;});}
 }
}
pub(super) fn receive(ctx:&MonsterContext<'_>,w:Words){
 let Some(status)=decode(w)else{return};let Some((key,_,room))=scope()else{return};
 if ctx.locally_owned()||ctx.spawn()!=key.spawn||ctx.network_controller()!=Some(key.controller)||
    w[1]!=(u32::from(key.spawn.set_id)|(u32::from(key.spawn.revision)<<16))||ctx.character().area()!=room{return}
 let Some((_,tick))=source_visual_clock::native_clock()else{return};
 accept_seen(key,status,tick,w[0]as u16);
}
fn accept_seen(key:Key,status:Status,tick:u16,serial:u16){
 with(key,|s|{if s.seen.is_none_or(|old|serial.wrapping_sub(old.serial)as i16>0){s.seen=Some(Seen{key,status,tick,serial});}})
}
extern "C" fn receive_peer(rec:&Record){
 if rec.channel!=CHANNEL||rec.reserved!=0{return}
 let Some((key,p,room))=scope()else{return};
 // Sender is real RNP1 native Player/Remote, but task authority is NOT
 // monster authority: require the actual native roster monster controller.
 if rec.scope.quest!=p.quest||rec.scope.local!=p.local_slot||rec.scope.generation[p.local_slot as usize]!=key.local_generation||
    rec.sender_slot!=key.controller||rec.sender_generation!=key.generation||rec.sender_area!=room||
    rec.words[4]!=u32::from(key.spawn.kind)||rec.sender_slot==p.local_slot{return}
 let Some(member)=mhgu_sdk::hunter::party::member(rec.sender)else{return};
 if member.slot!=key.controller||member.generation!=key.generation||member.role!=Role::Remote||!p.member(member,false){return}
 let w=[rec.words[0],rec.words[1],rec.words[2],rec.words[3]];
 if w[1]!=(u32::from(key.spawn.set_id)|(u32::from(key.spawn.revision)<<16)){return}
 let Some(status)=decode(w)else{return};
 let Some((_,tick))=source_visual_clock::native_clock()else{return};
 accept_seen(key,status,tick,w[0]as u16);
}
pub(super) fn prepare(){let _=rnp_ready();}
fn camp()->Option<Seen>{
 let (key,p,room)=scope()?;
 if p.local_area!=0||p.local_slot>=4||p.loaded&(1<<p.local_slot)==0{return None}
 let h=unsafe{Hunter::local()}?;let m=mhgu_sdk::hunter::party::member(h.actor_address())?;
 if m.slot!=p.local_slot||m.role!=Role::Player||!p.member(m,true)||!h.is_quest()||!h.in_displayed_area()||h.area()!=0||!unsafe{h.is_alive()}{return None}
 let (_,now)=source_visual_clock::native_clock()?;
 let s=with(key,|stream|stream.seen)?;
 // This is a live stage-route receipt, not a cached last area. Absence
 // or stale source is not an authorization to choose a guessed exit.
 (s.key==key&&now.wrapping_sub(s.tick)<=60&&(s.status.room==0||s.status.room==room)).then_some(s)
}
pub(super) fn camp_mode()->Option<u32>{camp().map(|s|u32::from(s.status.mode))}
pub(super) fn camp_tick(){
 if let Some(s)=camp().filter(|s|matches!(s.status.room,1|2)){crate::crash_route::camp_exit(s.status.room);}
}
