//! Original terminal source M160, native local scene request and real local arrival receipt.
//! No remotely supplied actor pointer, no guest AI phase or HP writes.
use crate::{body_network,formal_deck,party_route::{self,Key},quest_party,quest_peer::{self,Record,QuestScope,Rnp},source_visual_clock,native};
use mhgu_sdk::{hunter::{Hunter,party::{Roster,Role,Member}},monster::context::MonsterContext,sync::Shared};
const CHANNEL:u32=u32::from_le_bytes(*b"SHCL")&0x3fffffff;
#[derive(Clone,Copy,PartialEq,Eq)]
struct Token{spawn:u32,episode:u32,hp:u32}
#[derive(Clone,Copy)]struct Host{key:Key,token:Token,required:u8,gens:[u32;4],arrived:u8,last:Option<u16>,prior:Option<u8>}
#[derive(Clone,Copy)]struct Guest{key:Key,token:Token,member:Member,stage:u32,system:u32,state:u8,last:Option<u16>,parts:[Option<[u32;2]>;2],part_ticks:[Option<u16>;2],revoked:bool}
#[derive(Clone,Copy)] pub(super) struct Arrival{key:Key,token:Token,member:Member,pub residue:[u16;2],pub visual:u16,max:u32}
static HOST:Shared<Option<Host>>=Shared::new(None);
static GUEST:Shared<Option<Guest>>=Shared::new(None);
fn api()->Option<&'static Rnp>{let a=quest_peer::rnp()?;(a.bind)(CHANNEL,receive).then_some(a)}
pub(super) fn transport_ready()->bool{api().is_some()}
pub(super) fn prepare(){let _=api();}
pub(super) fn reset(){HOST.with(|s|*s=None);GUEST.with(|s|*s=None);}
fn singleton(off:u32)->u32{unsafe{crate::rd::<u32>(crate::runtime::entry(off))}}
fn read<T:Copy>(a:u32)->T{unsafe{crate::rd(a)}}
fn current_member()->Option<(quest_party::Party,Member)>{
 let p=quest_party::network_hunt()?;let h=unsafe{Hunter::local()}?;let m=mhgu_sdk::hunter::party::member(h.actor_address())?;
 (m.role==Role::Player&&m.slot==p.local_slot&&p.member(m,true)&&h.is_quest()&&unsafe{h.is_alive()}).then_some((p,m))
}
fn packet(k:Key,t:Token,kind:u32)->[u32;5]{[kind,t.spawn,t.episode,t.hp,u32::from(k.spawn.kind)]}
fn decode(rec:&Record,k:Key)->Option<(u32,Token)>{
 if rec.channel!=CHANNEL||rec.reserved!=0||rec.words[4]!=u32::from(k.spawn.kind)||rec.words[1]!=(u32::from(k.spawn.set_id)|(u32::from(k.spawn.revision)<<16))||rec.words[3]==0{return None}
 Some((rec.words[0],Token{spawn:rec.words[1],episode:rec.words[2],hp:rec.words[3]}))
}
extern "C" fn receive(rec:&Record){
 let Some((p,m))=current_member()else{return};
 let Some((key,_,room))=party_route::scope()else{return};
 if rec.scope.quest!=p.quest||rec.scope.local!=m.slot||rec.scope.generation[m.slot as usize]!=m.generation{return}
 let Some(peer)=mhgu_sdk::hunter::party::member(rec.sender)else{return};
 if peer.role!=Role::Remote||peer.slot!=rec.sender_slot||peer.generation!=rec.sender_generation||!p.member(peer,false){return}
 if matches!(rec.words[0],3|4|5){
   if key.controller!=peer.slot||key.generation!=peer.generation||room!=2||rec.sender_area!=2||p.local_area!=2{return}
   GUEST.with(|o|{
    let Some(g)=o.as_mut()else{return};
    if g.state!=2||g.key!=key||g.member!=m||rec.words[1]!=g.token.spawn||rec.words[2]!=g.token.episode{return}
    if rec.words[0]==5&&rec.words[3]==g.token.hp&&rec.words[4]==u32::from(key.spawn.kind){g.revoked=true;g.parts=[None;2];return}
    if g.revoked{return}
    let Some((_,t))=source_visual_clock::native_clock()else{return};
    let Some(mhgu_sdk::scene::Scene::Quest(q))=mhgu_sdk::scene::Scene::current()else{return};let Some(body)=q.find_spawn(key.spawn)else{return};
    if body.area()!=2||body.health().0!=g.token.hp{return}
    if rec.words[0]==3&&rec.words[4]==g.token.hp{g.parts[0]=Some([rec.words[3],rec.words[4]]);g.part_ticks[0]=Some(t)}
    if rec.words[0]==4&&rec.words[3]>0&&rec.words[3]<0xff53&&rec.words[4]==body.health().1{g.parts[1]=Some([rec.words[3],rec.words[4]]);g.part_ticks[1]=Some(t)}
   });
   return
 }
 if rec.words[0]==6{
   if key.controller!=peer.slot||key.generation!=peer.generation||rec.sender_area!=1||room!=1||rec.words[4]&0xffff!=u32::from(key.spawn.kind)||rec.words[4]>>18!=0{return}
   let prior=(rec.words[4]>>16)as u8;if prior==peer.slot{return}
   let token=Token{spawn:rec.words[1],episode:rec.words[2],hp:rec.words[3]};
   if token.spawn!=(u32::from(key.spawn.set_id)|(u32::from(key.spawn.revision)<<16))||token.hp==0{return}
   let stage=singleton(0x18977a0);let system=singleton(0x188ca48);if stage==0||system==0{return}
   let existing=GUEST.with(|s|*s).filter(|g|g.token==token&&g.key.spawn==key.spawn&&(g.key.quest,g.key.descriptor,g.key.local_generation)==(key.quest,key.descriptor,key.local_generation)&&g.member==m&&g.stage==stage&&g.system==system);
   // Already genuinely submitted or arrived local native request: rebind
   // its current receipt, never submit the same stock transition twice.
   if let Some(g)=existing.filter(|g|g.state!=0){
      if p.local_area==1||p.local_area==2{
        GUEST.with(|s|*s=Some(Guest{key,state:1,last:None,..g}));
      }
      return
   }
   if p.local_area!=1||!crate::handoff::settled(system,stage,1){return}
   let Some(mhgu_sdk::scene::Scene::Quest(q))=mhgu_sdk::scene::Scene::current()else{return};
   let Some(body)=q.find_spawn(key.spawn)else{return};
   let Some(actor)=unsafe{mhgu_sdk::combat::collision::hurt::HurtScene::from_raw(m.actor)}.and_then(|scene|scene.monster_at(body.local_slot()).map(|mob|mob.character().actor_address()))else{return};
   let Some(ctx)=(unsafe{MonsterContext::from_raw(actor)}).filter(|ctx|ctx.spawn()==key.spawn)else{return};
   if ctx.health().0!=token.hp||ctx.locally_owned()||ctx.network_controller()!=Some(peer.slot)||
     !body_network::adopt_terminal_episode(&ctx,prior,token.episode as u16,(token.episode>>16)as u16){return}
   GUEST.with(|s|*s=Some(Guest{key,token,member:m,stage,system,state:0,last:None,parts:[None;2],part_ticks:[None;2],revoked:false}));
   return
 }
 let Some((kind,token))=decode(rec,key)else{return};
 if kind==1{
  if peer.slot!=key.controller||peer.generation!=key.generation||rec.sender_area!=1||room!=1||p.local_area!=1{return}
  let stage=singleton(0x18977a0);let system=singleton(0x188ca48);
  if stage==0||system==0{return}
  GUEST.with(|s|{
   if s.is_some_and(|old|old.key==key&&old.token==token&&old.member==m){return}
   if s.is_some_and(|old|old.key==key&&old.state!=0){return} // no overlapping actual local request
   *s=Some(Guest{key,token,member:m,stage,system,state:0,last:None,parts:[None;2],part_ticks:[None;2],revoked:false});
  });
 }else if kind==2{
  if key.controller!=m.slot||room!=1||rec.sender_area!=2{return}
  if !unsafe{peer.hunter()}.is_some_and(|h|h.area()==2){return}
  HOST.with(|s|{
   if let Some(s)=s.as_mut(){if s.key==key&&s.token==token&&s.required&(1<<peer.slot)!=0&&s.gens[peer.slot as usize]==peer.generation{s.arrived|=1<<peer.slot;}}
  });
 }
}
pub(super) fn authority_ready(ctx:&MonsterContext<'_>,lease:u32)->bool{
 let Some(a)=api()else{return false};
 let Some((key,party,room))=party_route::scope()else{return false};
 if room!=1||!ctx.locally_owned()||ctx.spawn()!=key.spawn||key.controller!=party.local_slot||ctx.network_controller()!=Some(key.controller)||
    ctx.character().packed_motion()!=crate::stage_transition::ROUTE.terminal||!ctx.character().motion_ended()||
    !native::facility_authority(ctx,lease,key.quest,key.descriptor){return false}
 let adopted=HOST.with(|s|s.filter(|x|x.key==key&&x.prior.is_some()&&x.token.hp==ctx.health().0));
 let token=if let Some(x)=adopted{x.token}else{
  let Some((entry,epoch))=body_network::accepted_entry(ctx)else{return false};
  Token{spawn:u32::from(key.spawn.set_id)|(u32::from(key.spawn.revision)<<16),episode:u32::from(entry)|(u32::from(epoch)<<16),hp:ctx.health().0}
 };
 let Some(roster)= (unsafe{Roster::current()})else{return false};
 let Some((_,now))=source_visual_clock::native_clock()else{return false};
 let mut deck=0u8;
 for peer in roster.iter().filter(|m|m.role==Role::Remote&&party.member(*m,true)){
  if unsafe{peer.hunter()}.is_some_and(|h|h.area()==1&&unsafe{h.is_alive()}){deck|=1<<peer.slot;}
 }
 let (required,arrived,gens,send,prior)=HOST.with(|s|{
  if s.is_none_or(|x|x.key!=key||x.token!=token){*s=Some(Host{key,token,required:deck,gens:party.generation,arrived:0,last:None,prior:None});}
  let s=s.as_mut().unwrap();
  for slot in 0..4{let bit=1<<slot;if deck&bit!=0&&(s.required&bit==0||s.gens[slot]!=party.generation[slot]){s.required|=bit;s.gens[slot]=party.generation[slot];s.arrived&=!bit;}}
  let due=s.last.is_none_or(|t|now.wrapping_sub(t)>=10);if due{s.last=Some(now);}
  (s.required,s.arrived,s.gens,due,s.prior)
 });
 let mut complete=true;
 for slot in 0u8..4{let bit=1<<slot;if required&bit==0{continue}
   let Some(peer)=roster.get(slot as usize).filter(|m|m.role==Role::Remote&&party.member(*m,false)&&m.generation==gens[slot as usize])else{complete=false;continue}; // unloaded is not a disconnect receipt
   let Some(h)=(unsafe{peer.hunter()})else{complete=false;continue};
   match h.area(){0=>{},2=>{if arrived&bit==0{complete=false;}if send{if let Some(prior)=prior{let _=(a.send)(slot,CHANNEL,&[6,token.spawn,token.episode,token.hp,u32::from(key.spawn.kind)|(u32::from(prior)<<16)]);}}},1=>{complete=false;if send{let packet=if let Some(prior)=prior{[6,token.spawn,token.episode,token.hp,u32::from(key.spawn.kind)|(u32::from(prior)<<16)]}else{packet(key,token,1)};let _=(a.send)(slot,CHANNEL,&packet);}},_=>{complete=false;}}
 }
 complete
}
pub(super) fn replica_tick(ctx:&MonsterContext<'_>){
 let Some(g)=GUEST.with(|s|*s)else{return};if g.state!=0{return}
 let Some((key,p,room))=party_route::scope()else{return};
 let Some((_,m))=current_member()else{return};
 if key!=g.key||m!=g.member||p.local_area!=1||room!=1||ctx.locally_owned()||ctx.spawn()!=key.spawn||ctx.network_controller()!=Some(key.controller)||
 ctx.health().0!=g.token.hp||ctx.character().packed_motion()!=crate::stage_transition::ROUTE.terminal||!ctx.character().motion_ended()||
 body_network::replica_phase(ctx)!=Some(3)||body_network::accepted_entry(ctx).map(|(a,b)|u32::from(a)|(u32::from(b)<<16))!=Some(g.token.episode){return}
 if singleton(0x18977a0)!=g.stage||singleton(0x188ca48)!=g.system||!crate::handoff::settled(g.system,g.stage,1){return}
 let Some((_,tick))=source_visual_clock::native_clock()else{return};
 if g.last.is_some_and(|t|tick.wrapping_sub(t)<10){return}
 let Some(h)=(unsafe{m.hunter()})else{return};
 if h.area()!=1||!h.in_displayed_area(){return}
 let request:extern "C" fn(u32)->u32=unsafe{core::mem::transmute(crate::runtime::entry(0x50005c))};
 // No source actor lease is fabricated and no guest changes the monster.
 // Stock local scene request uses the already authenticated original event SIS.
 let submitted=crate::crash_route::submit_local(g.stage,m.actor,request);
 let native_pending=read::<[u8;2]>(g.system+0x49)==[1,2]&&read::<u32>(g.stage+0x1a4)&0xe==2;
 GUEST.with(|s|if let Some(s)=s.as_mut(){if s.key==g.key&&s.token==g.token{s.last=Some(tick);if submitted||native_pending{s.state=1;}}});
}
pub(super) fn local_tick(area:u8){
 let Some(a)=api()else{return};let Some(g)=GUEST.with(|s|*s)else{return};
 if g.state==0||area!=2{return}
 let Some((p,m))=current_member()else{return};let Some((quest,desc))=native::network_session()else{return};
 if (quest,desc)!=(g.key.quest,g.key.descriptor)||m!=g.member||p.local_area!=2||singleton(0x18977a0)!=g.stage||singleton(0x188ca48)!=g.system||
   !crate::handoff::settled(g.system,g.stage,2){return}
 // Report only a true local accepted request followed by native arrival.
 // A source controller absent from the recipient's local monster roster
 // cannot be replaced by task authority; reply to the authenticated origin.
 let mut r=QuestScope::default();if !(a.scope)(&mut r)||r.quest!=p.quest||r.local!=m.slot||
    r.departed&r.loaded&(1<<g.key.controller)==0||r.generation[g.key.controller as usize]!=g.key.generation{return}
 let Some((_,tick))=source_visual_clock::native_clock()else{return};
 if g.state==2&&g.last.is_some_and(|t|tick.wrapping_sub(t)<10){return}
 if (a.send)(g.key.controller,CHANNEL,&packet(g.key,g.token,2)){GUEST.with(|s|if let Some(s)=s.as_mut(){if s.key==g.key&&s.token==g.token{s.state=2;s.last=Some(tick);}});}
}



/// Called only by the actual source Transfer.commit (native actor+local
/// hunter area2, settled, original terminal identity and preserved HP).
pub(super) fn publish_arrived(ctx:&MonsterContext<'_>,lease:u32){
 let Some(a)=api()else{return};let Some((key,p,room))=party_route::scope()else{return};
 if room!=2||!ctx.locally_owned()||ctx.spawn()!=key.spawn||ctx.network_controller()!=Some(p.local_slot)||ctx.character().packed_motion()!=160||!ctx.character().motion_ended(){return}
 let Some(host)=HOST.with(|s|*s).filter(|h|h.key==key&&h.token.hp==ctx.health().0)else{return};
 let Some(seed)=crate::midphase_live::source_spawn_residue(ctx.actor_address(),lease).or_else(||crate::final_live::adopted_residue(ctx.actor_address(),lease))else{return};
 let Some(visual)=crate::source_visual_clock::checkpoint()else{return};
 let packed=u32::from(seed[0])|(u32::from(seed[1])<<16);
 for dst in 0u8..4{
   if dst==p.local_slot||p.departed&p.loaded&(1<<dst)==0{continue}
   let _=(a.send)(dst,CHANNEL,&[3,host.token.spawn,host.token.episode,packed,host.token.hp]);
   let _=(a.send)(dst,CHANNEL,&[4,host.token.spawn,host.token.episode,u32::from(visual),ctx.health().1]);
 }
}
pub(super) fn arrival_admission(ctx:&MonsterContext<'_>)->Option<Arrival>{
 let g=GUEST.with(|s|*s)?;let (_,now)=source_visual_clock::native_clock()?;
 if g.state!=2||g.revoked||!g.part_ticks.into_iter().all(|t|t.is_some_and(|t|now.wrapping_sub(t)<=2)){return None}
 let [Some(seed),Some(clock)]=g.parts else{return None};
 let a=Arrival{key:g.key,token:g.token,member:g.member,residue:[seed[0]as u16,(seed[0]>>16)as u16],visual:clock[0]as u16,max:clock[1]};
 matches_arrival(ctx,a,None).then_some(a)
}
pub(super) fn matches_arrival(ctx:&MonsterContext<'_>,a:Arrival,lease:Option<u32>)->bool{
 let Some((p,m))=current_member()else{return false};
 let Some((quest,desc))=native::network_session()else{return false};
 let Some((now,_,room))=party_route::scope()else{return false};
 let Some(g)=GUEST.with(|s|*s)else{return false};
 if g.state!=2||g.revoked||g.key!=a.key||g.token!=a.token||m!=a.member||m!=g.member||
    (quest,desc)!=(a.key.quest,a.key.descriptor)||now.spawn!=a.key.spawn||room!=2||p.local_area!=2||
    now.controller!=m.slot||now.controller==a.key.controller||ctx.spawn()!=a.key.spawn||!ctx.locally_owned()||ctx.network_controller()!=Some(m.slot)||
    ctx.character().area()!=2||!ctx.in_active_area()||ctx.character().packed_motion()!=160||!ctx.character().motion_ended()||
    ctx.health()!=(a.token.hp,a.max)||a.visual==0||a.visual>=0xff53||singleton(0x18977a0)!=g.stage||singleton(0x188ca48)!=g.system||
    !crate::handoff::settled(g.system,g.stage,2){return false}
 let st=unsafe{crate::rd::<u32>(ctx.actor_address()+0x1428)};
 if st==0{return false}
 if let Some(l)=lease{if native::source_phase(ctx.actor_address(),l,st)!=Some(3){return false}}
 true
}
pub(super) fn activate_arrival(ctx:&MonsterContext<'_>,lease:u32,a:Arrival)->bool{
 if !matches_arrival(ctx,a,Some(lease))||!crate::handoff::adopt_settled_arrival(ctx,lease,a)||!crate::final_live::adopt_arrival(ctx,lease,a){return false}
 // Receipt is consumed once. Current source phase and new actor lease are
 // already active; this is not an extra source birth or local scene request.
 GUEST.with(|s|if s.is_some_and(|g|g.key==a.key&&g.token==a.token){*s=None;});true
}

// A genuinely accepted M53 invalidates the old M160 receipt, even across
// packet reordering. This is not an arrival acknowledgment or source replay.
pub(super) fn revoke_arrived(ctx:&MonsterContext<'_>){
 let Some(a)=api()else{return};let Some((key,p,room))=party_route::scope()else{return};
 if room!=2||!ctx.locally_owned()||ctx.spawn()!=key.spawn||ctx.character().packed_motion()!=53||ctx.network_controller()!=Some(p.local_slot){return}
 let Some(host)=HOST.with(|s|*s).filter(|h|h.key==key)else{return};
 for dst in 0u8..4{if dst!=p.local_slot&&p.departed&p.loaded&(1<<dst)!=0{
  let _=(a.send)(dst,CHANNEL,&[5,host.token.spawn,host.token.episode,host.token.hp,u32::from(key.spawn.kind)]);
 }}
}

pub(super) fn terminal_checkpoint(ctx:&MonsterContext<'_>)->Option<(u32,u8,u8,u8)>{
 let (key,p,room)=party_route::scope()?;if room!=1||!ctx.locally_owned()||ctx.spawn()!=key.spawn||p.local_slot!=key.controller{return None}
 let h=HOST.with(|h|*h).filter(|h|h.key==key&&h.token.hp==ctx.health().0)?;
 for i in 0..4{if h.required&(1<<i)!=0&&(p.departed&p.loaded&(1<<i)==0||h.gens[i]!=p.generation[i]){return None}}
 Some((h.token.episode,h.required,h.arrived,h.prior.unwrap_or(key.controller)))
}
pub(super) fn resume_terminal(ctx:&MonsterContext<'_>,previous:u8,episode:u32,required:u8,arrived:u8)->bool{
 let Some((key,p,room))=party_route::scope()else{return false};if room!=1||!ctx.locally_owned()||ctx.spawn()!=key.spawn||p.local_slot!=key.controller||previous>=4||previous==key.controller||
 required&!15!=0||arrived&!required!=0||required&!p.departed!=0||required&!p.loaded!=0{return false}
 let token=Token{spawn:u32::from(key.spawn.set_id)|(u32::from(key.spawn.revision)<<16),episode,hp:ctx.health().0};let mask=!(1<<key.controller);
 HOST.with(|s|*s=Some(Host{key,token,required:required&mask,arrived:0,gens:p.generation,last:None,prior:Some(previous)}));true
}
