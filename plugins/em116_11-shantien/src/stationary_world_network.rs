//! Real source class1 independent stationary world contact transport.
//! A source HDE contact must be accepted by MHA1 + WMC1 + HLR1 before publication;
//! actual local HLR1 own native collision and receipt, never apply HP here.
use mhgu_sdk::monster::{context::MonsterContext,world::WorldAttack};
#[cfg(not(feature="formal-original-deck"))]
pub(crate) fn spawn(ctx:&mut MonsterContext<'_>,a:&WorldAttack)->Option<u32>{crate::ds_sdk::world::spawn_world_attack(ctx,a)}
#[cfg(not(feature="formal-original-deck"))]
pub(crate) fn spawn_body(ctx:&mut MonsterContext<'_>,a:&WorldAttack)->Option<u32>{crate::ds_sdk::world::spawn_world_attack(ctx,a)}
#[cfg(not(feature="formal-original-deck"))]
pub(crate) fn beam_spawn(ctx:&mut MonsterContext<'_>,a:&WorldAttack)->Option<u32>{crate::ds_sdk::world::spawn_world_attack(ctx,a)}
#[cfg(not(feature="formal-original-deck"))]
pub(crate) fn beam_spawn_episode(ctx:&mut MonsterContext<'_>,a:&WorldAttack,prior:Option<[u32;2]>)->Option<(u32,[u32;2])>{let id=crate::ds_sdk::world::spawn_world_attack(ctx,a)?;Some((id,prior.unwrap_or([id,0])))}
#[cfg(not(feature="formal-original-deck"))]
pub(crate) fn beam_segment(ctx:&MonsterContext<'_>,id:u32,start:[f32;3],end:[f32;3],_age:f32,_limit:f32)->bool{crate::ds_sdk::world::sustain_world_attack(ctx,id,start);crate::ds_sdk::world::sustain_world_attack_swept(ctx,id,end)}
#[cfg(not(feature="formal-original-deck"))]
pub(crate) fn moving_spawn(ctx:&mut MonsterContext<'_>,a:&WorldAttack)->Option<u32>{crate::ds_sdk::world::spawn_world_attack(ctx,a)}
#[cfg(not(feature="formal-original-deck"))]
pub(crate) fn attached_spawn(ctx:&mut MonsterContext<'_>,row:u16,elapsed:f32)->Option<u32>{ctx.spawn_attached_attack_with_handle(row,elapsed)}
#[cfg(not(feature="formal-original-deck"))]
pub(crate) fn moving_hit(ctx:&MonsterContext<'_>,id:u32)->bool{ctx.world_attack_contact(id).is_some_and(|v|v!=255)}
#[cfg(not(feature="formal-original-deck"))]
pub(crate) fn moving_segment(ctx:&MonsterContext<'_>,id:u32,_start:[f32;3],end:[f32;3],_age:f32,_limit:f32)->bool{crate::ds_sdk::world::sustain_world_attack_swept(ctx,id,end)}
#[cfg(not(feature="formal-original-deck"))]
pub(crate) fn moving_hold(ctx:&MonsterContext<'_>,id:u32,p:[f32;3]){crate::ds_sdk::world::sustain_world_attack(ctx,id,p);}
#[cfg(not(feature="formal-original-deck"))]
pub(crate) fn moving_close(ctx:&MonsterContext<'_>,id:u32){crate::ds_sdk::world::cancel_world_attack(ctx,id);}
#[cfg(feature="formal-original-deck")]
mod inner {
use super::*;
use crate::{body_network,shared_world_api as api,ds_sdk};
extern crate alloc;
use alloc::vec::Vec;
use mhgu_sdk::{entity::MonsterSpawn,hunter::{Hunter,party::Role},monster::network::{self,Words,ActionSequence},service,sync::Shared};
const TAG:u32=0xe5bc0000;
const BODY_TAG:u32=0xe5d00000;
const MASK:u32=0xfffc0000;
// Genuine CS source fixed world objects, not HDS row/reaction numbers.
// Source flight 234, Class5B23/25/27 and 275 descendants, Class62 276,
// class77 deck 49 and opening/landing variants. Swept shells remain separate.
fn stationary(row:u16,scale:f32)->bool{match row{
 7|28=>scale==1., 23|25=>scale==3.5,27=>scale==6.,39=>scale==1.,
 17|60=>scale==16., 33|62=>scale==5.,34=>scale==15.,61=>scale==1.||scale==16.,_=>false}}
#[repr(C)]#[derive(Clone,Copy,Default,PartialEq,Eq)]struct MotionKey{owner:u32,handle:u32,kind:u16,set_id:u16,revision:u8,area:u8,reserved:u16}
#[repr(C)]#[derive(Clone,Copy,Default)]struct Motion{key:MotionKey,delay:f32,duration:f32,position:[f32;3]}
#[repr(C)]struct Wmc{read:extern "C" fn(&MotionKey,&mut Motion)->bool,move_checked:extern "C" fn(&MotionKey,&[f32;3],&mut Motion)->bool}
#[repr(C)]#[derive(Clone,Copy,Default,PartialEq,Eq)]struct Native{owner:u32,id:u32,raw:u32,root_raw:u32,hde:u32,hts:u32,kind:u16,set_id:u16,row:u16,group:u16,serial:u16,revision:u8,area:u8,controller:u8,local:u8,targets:u8,registered:u8}
#[repr(C)]struct Mha{_listen:usize,describe:extern "C" fn(u32,u32,&mut Native)->bool,_restrict:usize}
#[repr(C)]#[derive(Clone,Copy,Default,PartialEq,Eq)]struct Rule{quest:u32,owner:u32,owner_generation:u32,event:[u32;3],window:u32,row:u16,group:u16}
#[repr(C)]struct Hlr{ready:extern "C" fn()->bool,bind:extern "C" fn(&Rule,u32)->bool,unbind:extern "C" fn(u32,u32),view:extern "C" fn(&Rule,&api::Life,&mut HitReceipt)->bool}
const _:()={assert!(core::mem::size_of::<MotionKey>()==16);assert!(core::mem::size_of::<Motion>()==36);assert!(core::mem::size_of::<Native>()==40);assert!(core::mem::size_of::<Rule>()==32);};
fn wmc()->Option<&'static Wmc>{unsafe{service::find_on_game_thread(c"mhgu::MonsterWorldMotionReceiptV1",u32::from_le_bytes(*b"WMC1"))}}
fn mha()->Option<&'static Mha>{unsafe{service::find_on_game_thread(c"mhgu::MonsterHdeWorldAdmissionV1",u32::from_le_bytes(*b"MHA1"))}}
fn hlr()->Option<&'static Hlr>{unsafe{service::find_on_game_thread(c"dongshu::FrontierHdeLocalReceiverV1",u32::from_le_bytes(*b"HLR1"))}}
#[derive(Clone,Copy,PartialEq,Eq)]struct Key{actor:u32,spawn:MonsterSpawn,controller:u8,owned:bool,area:u8,generation:u32}
static LIFE:Shared<ds_sdk::lifecycle::Sample>=Shared::new(ds_sdk::lifecycle::Sample{actor:0,generation:0,kind:0,set_id:0,revision:0,group:0,slot:0,area:0,controller:0,local:0,dead:0,ended:0});
pub(crate) fn observe(e:&ds_sdk::lifecycle::Event){LIFE.with(|s|*s=e.current);}
fn key(ctx:&MonsterContext<'_>)->Option<Key>{
 let spawn=ctx.spawn();let controller=ctx.network_controller()?;let actor=ctx.actor_address();let area=ctx.character().area();let owned=ctx.locally_owned();
 let l=LIFE.with(|s|*s);
 if spawn.kind!=crate::private_host::KIND||ctx.roster_slot().is_none()||controller>=4||l.actor!=actor||l.kind!=spawn.kind||l.set_id!=spawn.set_id||l.revision!=spawn.revision||l.controller!=u16::from(controller)||l.local!=u8::from(owned)||l.generation==0||l.dead!=0||l.area!=area{return None}
 Some(Key{actor,spawn,controller,owned,area,generation:l.generation})
}
pub(crate) fn network_generation(ctx:&MonsterContext<'_>)->Option<u32>{key(ctx).map(|k|k.generation)}
pub(crate) fn network_party()->bool{party()}
fn party()->bool{crate::quest_party::network_hunt().is_some()}
fn scope(ctx:&MonsterContext<'_>)->bool{
 let Some(p)=crate::quest_party::network_hunt()else{return false};let Some(c)=ctx.network_controller().filter(|c|*c<4)else{return false};
 p.departed&p.loaded&(1<<c)!=0&&p.simulated&(1<<c)==0&&body_network::scope(ctx)
}
fn life(k:Key)->Option<api::Life>{
 let h=unsafe{Hunter::local()}?;
 if !h.is_quest()||h.character().area()!=k.area||!unsafe{h.is_alive()}{return None}
 let l=(api::world_life()?.current)(h.actor_address());(l.quest!=0&&l.actor!=0&&l.hunter==h.actor_address()).then_some(l)
}
fn native(k:Key,id:u32)->Option<Native>{
 let mut n=Native::default();if !(mha()?.describe)(k.actor,id,&mut n)||n.owner!=k.actor||n.id!=id||n.raw==0||n.raw!=n.root_raw||n.hde==0||n.hts==0||n.kind!=k.spawn.kind||n.set_id!=k.spawn.set_id||n.revision!=k.spawn.revision||n.area!=k.area||n.controller!=k.controller||n.local!=u8::from(k.owned)||n.serial==u16::MAX{return None}Some(n)
}
pub(crate) fn approved_handle_retired(ctx:&MonsterContext<'_>,id:u32)->bool{key(ctx).is_some_and(|k|mha().is_some()&&native(k,id).is_none())&&checkpoint_idle()}
// A naturally retired stationary root is not a hit receipt. Require both
// actual shared native readers and this source registry to have retired it.
#[inline(never)]
pub(crate) fn approved_stationary_retired(ctx:&MonsterContext<'_>,id:u32)->bool{
 let Some(k)=key(ctx).filter(|k|k.owned)else{return false};if id==0{return false}
 let (Some(a),Some(b))=(mha(),wmc())else{return false};
 let mut native=Native::default();if (a.describe)(k.actor,id,&mut native){return false}
 let mkey=MotionKey{owner:k.actor,handle:id,kind:k.spawn.kind,set_id:k.spawn.set_id,revision:k.spawn.revision,area:k.area,reserved:0};
 let mut read=Motion::default();if (b.read)(&mkey,&mut read){return false}
 STATE.with(|s|s.key==Some(k)&&!s.host.iter().any(|h|h.id==id&&!h.closed))
}
fn motion(k:Key,id:u32)->Option<Motion>{
 let key=MotionKey{owner:k.actor,handle:id,kind:k.spawn.kind,set_id:k.spawn.set_id,revision:k.spawn.revision,area:k.area,reserved:0};let mut s=Motion::default();
 if !(wmc()?.read)(&key,&mut s)||s.key!=key||!s.delay.is_finite()||s.delay<0.||!s.duration.is_finite()||s.duration<=0.||!s.position.into_iter().all(f32::is_finite){return None}Some(s)
}
#[derive(Clone,Copy,PartialEq,Eq)]struct Event{source:u32,serial:u16,row:u16,group:u16}
fn rule_origin(k:Key,l:api::Life,e:Event,origin:u8)->Rule{Rule{quest:l.quest,owner:k.actor,owner_generation:k.generation,event:[e.source,u32::from(e.serial)|(u32::from(origin)<<16)|(u32::from(k.area)<<24),u32::from(k.spawn.set_id)|(u32::from(k.spawn.revision)<<16)],window:0,row:e.row,group:e.group}}
fn rule(k:Key,l:api::Life,e:Event)->Rule{rule_origin(k,l,e,k.controller)}
fn bound(k:Key,id:u32,e:Event)->Option<Native>{bound_origin(k,id,e,k.controller)}
fn bound_origin(k:Key,id:u32,e:Event,origin:u8)->Option<Native>{
 let n=native(k,id)?;let l=life(k)?;let h=hlr()?;
 if origin>=4||n.row!=e.row||n.group!=e.group||!(h.ready)()||!(h.bind)(&rule_origin(k,l,e,origin),id){return None}
 let out=native(k,id)?;if out.registered!=1||out.serial!=n.serial||(!k.owned&&out.targets!=1){return None}Some(out)
}
fn cancel(ctx:&MonsterContext<'_>,k:Key,id:u32,serial:u16){
 if native(k,id).is_some_and(|n|n.serial==serial){ds_sdk::world::cancel_world_attack(ctx,id);}
 if let Some(h)=hlr(){(h.unbind)(k.actor,id);}
}
// Primary scheduled embedded contacts use the same local real receipt
// registration. The canonical event is the native authority serial + clip,
// never a foreign pointer/id; native row/group remain resource validated.
#[repr(C)]struct Mes{open:extern "C" fn(u32,u8,u16,u32,f32)->u32,close:extern "C" fn(u32,u32)->bool}
fn scheduled()->Option<&'static Mes>{unsafe{service::find_on_game_thread(c"mhgu::MonsterScheduledEmbeddedHdeV1",u32::from_le_bytes(*b"MES1"))}}
#[repr(C)]struct EmbeddedMutation{
 old_group:u16,next_group:u16,old_power:u16,next_power:u16,old_reaction:u8,next_reaction:u8,mask:u8,reserved:u8,
}
#[repr(C)]struct Hgm{change:extern "C" fn(&Rule,u32,&EmbeddedMutation,&mut Native)->bool}
fn hgm()->Option<&'static Hgm>{unsafe{service::find_on_game_thread(c"dongshu::FrontierHdeLocalMutationV1",u32::from_le_bytes(*b"HGM1"))}}
pub(crate) fn scheduled_m82_change(ctx:&MonsterContext<'_>,id:u32,canonical:u16,prior:u8,next:u8)->bool{
 if next>2||prior>=next||ctx.character().packed_motion()!=82||!crate::runtime::m82_primary_asset(ctx.actor_address()){return false}
 let Some(k)=key(ctx)else{return false};let Some(l)=life(k)else{return false};let Some(n)=native(k,id).filter(|n|n.registered==1&&n.row==52)else{return false};
 if canonical==u16::MAX{return false}
 let late=u16::from(crate::deck_ground::M82_LATE_GROUP);let initial=u16::from(unsafe{crate::rd::<u8>(n.hde+25)});
 if late==initial||n.group!=if prior==0{initial}else{late}{return false}
 let power=unsafe{crate::rd::<u16>(n.raw+56)};let reaction=unsafe{crate::rd::<u8>(n.raw+58)};
 let m=EmbeddedMutation{old_group:n.group,next_group:late,old_power:power,next_power:if next==2{20}else{power},
   old_reaction:reaction,next_reaction:if next==2{1}else{reaction},mask:u8::from(prior==0)|if next==2{2}else{0},reserved:0};
 let e=Event{source:0xc1000000|(82<<16)|u32::from(canonical),serial:canonical,row:n.row,group:n.group};
 let Some(api)=hgm()else{return false};let mut out=Native::default();
 (api.change)(&rule(k,l,e),id,&m,&mut out)&&out==Native{group:late,..n}
}
pub(crate) fn scheduled_primary_begin(ctx:&MonsterContext<'_>,row:u16,age:f32,authority:Option<(u16,u16)>)->Option<(u32,u16)>{

 if crate::quest_party::network_hunt().is_none()||!body_network::scope(ctx){return None}
 let k=key(ctx)?;let _=life(k)?;
 if !(hlr()?.ready)()||mha().is_none(){return None}
 let service=scheduled()?;
 if row==52&&hgm().is_none(){return None}
 let id=(service.open)(k.actor,0,row,0,age);if id==0{return None}
 let result=(||{
   let n=native(k,id)?;let clip=ctx.character().packed_motion();
   if n.row!=row||clip>255{return None}
   let (canonical,source_clip)=authority.unwrap_or((n.serial,clip));
   if source_clip!=clip||canonical==u16::MAX{return None}
   // Distinct from world handles (source tags in high byte).
   let e=Event{source:0xc1000000|(u32::from(source_clip)<<16)|u32::from(canonical),serial:canonical,row,group:n.group};
   let n=bound(k,id,e)?;
   Some((id,n.serial))
 })();
 if result.is_none(){(service.close)(k.actor,id);if let Some(h)=hlr(){(h.unbind)(k.actor,id)}}
 result
}
#[repr(C)]struct Meh{open:extern "C" fn(u32,u8,u16)->u32,close:extern "C" fn(u32,u32)->bool}
fn sustained()->Option<&'static Meh>{unsafe{service::find_on_game_thread(c"mhgu::MonsterEmbeddedHdeV1",u32::from_le_bytes(*b"MEH1"))}}
pub(crate) fn sustained_primary_begin(ctx:&MonsterContext<'_>,authority:Option<u16>)->Option<(u32,u16)>{
 if crate::quest_party::network_hunt().is_none()||!body_network::scope(ctx)||ctx.character().packed_motion()!=103{return None}
 let k=key(ctx)?;let _=life(k)?;if !(hlr()?.ready)()||mha().is_none(){return None}
 let provider=sustained()?;let id=(provider.open)(k.actor,0,0);if id==0{return None}
 let result=(||{
   let n=native(k,id)?;if n.row!=0{return None}
   let canonical=authority.unwrap_or(n.serial);if canonical==u16::MAX{return None}
   let e=Event{source:0xc1000000|(103<<16)|u32::from(canonical),serial:canonical,row:n.row,group:n.group};
   let n=bound(k,id,e)?;Some((id,n.serial))
 })();
 if result.is_none(){(provider.close)(k.actor,id);if let Some(h)=hlr(){(h.unbind)(k.actor,id)}}result
}
pub(crate) fn scheduled_primary_close(actor:u32,id:u32){
 if let Some(service)=scheduled(){(service.close)(actor,id);}else if let Some(service)=sustained(){(service.close)(actor,id);}
 if let Some(h)=hlr(){(h.unbind)(actor,id);}
}
#[derive(Clone,Copy)]struct BodyRoot{clip:u16,action:mhgu_sdk::monster::ActionId,entry:Option<(u16,u16)>}
fn body_root_clip(row:u16,scale:f32)->Option<u16>{match(row,scale){(60,16.)=>Some(145),(61,16.)=>Some(139),(62,5.)=>Some(176),_=>None}}
fn body_tagged(w:&Words)->bool{w[0]&MASK==BODY_TAG}
#[derive(Clone,Copy)]struct Host{event:Event,origin:u8,life:api::Life,id:u32,serial:u16,position:[f32;3],scale:f32,total:f32,elapsed:f32,closed:bool,body:Option<BodyRoot>}
#[derive(Clone,Copy)]struct Peer{event:Event,origin:u8,id:u32,serial:u16,sequence:u16,closed:bool,source_closed:bool,life:api::Life,body:Option<BodyRoot>,position:[f32;3],retained:bool,last_frame:f32}
#[derive(Clone,Copy)]struct Assembly{seq:u16,body:bool,parts:[Option<[u32;3]>;3],wait:f32}
struct Stream{key:Option<Key>,seq:Option<ActionSequence>,host:Vec<Host>,peer:Vec<Peer>,assembly:Vec<Assembly>}
static STATE:Shared<Stream>=Shared::new(Stream{key:None,seq:None,host:Vec::new(),peer:Vec::new(),assembly:Vec::new()});

fn replace(s:&mut Stream,k:Option<Key>){*s=Stream{key:k,seq:None,host:Vec::new(),peer:Vec::new(),assembly:Vec::new()};}
fn clear(ctx:&MonsterContext<'_>,s:&mut Stream,k:Option<Key>){
 if let Some(old)=s.key{if old.actor==ctx.actor_address()&&old.spawn==ctx.spawn()&&old.area==ctx.character().area(){
  let new=Key{actor:old.actor,spawn:old.spawn,controller:ctx.network_controller().unwrap_or(old.controller),owned:ctx.locally_owned(),area:old.area,generation:old.generation};
  // Read the actual current native identity; only cancel our previous handle
  // if native serial still matches. Controller is now `new`, not stale key.
  for h in &s.host{cancel(ctx,new,h.id,h.serial)}
  for p in &s.peer{if p.id!=0{cancel(ctx,new,p.id,p.serial)}}
 }}
 replace(s,k);
}
fn metadata(e:Event)->u32{u32::from(e.serial)|(u32::from(e.row)<<16)|(u32::from(e.group)<<24)}
fn decode_event(x:u32,y:u32)->Option<Event>{
 let e=Event{source:x,serial:y as u16,row:((y>>16)&255)as u16,group:(y>>24)as u16};
 (e.source!=0&&e.serial!=u16::MAX&&e.row<64).then_some(e)
}
fn header(seq:u16,part:u32,body:bool)->u32{(if body{BODY_TAG}else{TAG})|(part<<16)|u32::from(seq)}
pub(crate) fn tagged(w:&Words)->bool{attached_tagged(w)||beam_tagged(w)||body_tagged(w)||(w[0]&MASK==TAG && w[2]&0xffff8000!=0x8000)}
fn newer(new:u16,old:u16)->bool{new.wrapping_sub(old)as i16>0}
fn emit(ctx:&MonsterContext<'_>,seq:u16,h:Host,m:Motion)->bool{
 let remaining=m.delay+m.duration;let age=(h.total-remaining).max(0.);
 if !remaining.is_finite()||!age.is_finite()||m.position!=h.position||remaining>h.total+0.001{return false}
 // Native direct type9 packets each accepted by current source controller.
 // All three fragments share one sequence; peer opens only the exact complete
 // transaction. Actual HDE table remains authoritative for local duration.
 let (meta,stamp)=if let Some(body)=h.body{let Some((entry,epoch))=body.entry else{return false};(attached_meta(h.event,h.origin),u32::from(entry)|(u32::from(epoch)<<16))}else{(metadata(h.event),0)};
 let b=h.body.is_some();let meta=[header(seq,0,b),h.event.source,meta,stamp];
 let pos=[header(seq,1,b),h.position[0].to_bits(),h.position[1].to_bits(),h.position[2].to_bits()];
 let time=[header(seq,2,b),age.to_bits(),h.scale.to_bits(),remaining.to_bits()];
 network::send(ctx,&meta)&&network::send(ctx,&pos)&&network::send(ctx,&time)
}
pub(crate) fn spawn(ctx:&mut MonsterContext<'_>,a:&WorldAttack)->Option<u32>{spawn_source(ctx,a,None)}
pub(crate) fn spawn_body(ctx:&mut MonsterContext<'_>,a:&WorldAttack)->Option<u32>{
 if crate::native::solo().is_some(){return ds_sdk::world::spawn_world_attack(ctx,a)}
 if !party(){return None}
 let clip=body_root_clip(a.row,a.scale)?;if ctx.character().area()!=1||ctx.character().packed_motion()!=clip{return None}
 let body=BodyRoot{clip,action:ctx.current_action(),entry:body_network::accepted_entry(ctx)};
 spawn_source(ctx,a,Some(body))
}
fn spawn_source(ctx:&mut MonsterContext<'_>,a:&WorldAttack,body:Option<BodyRoot>)->Option<u32>{
 if crate::native::solo().is_some()||!matches!(a.row,7|17|23|25|27|28|33|34|39|60|61|62){return ds_sdk::world::spawn_world_attack(ctx,a)}
 if !party(){return None}
 if !stationary(a.row,a.scale){return None}
 // No class1 stationary attack is exposed to multiple native hunters unless
 // the local-only admission provider actually bound its native handle first.
 if !scope(ctx)||a.yaw!=0||a.delay!=0.||a.damage_flags!=0{return None}
 let k=key(ctx).filter(|k|k.owned)?;let local_life=life(k)?;
 if !(hlr()?.ready)()||wmc().is_none()||mha().is_none(){return None}
 let id=ds_sdk::world::spawn_world_attack(ctx,a)?;
 let accepted=(||{
  let n=native(k,id)?;if n.row!=a.row||n.group>255{return None}
  let m=motion(k,id)?;if m.position!=a.position{return None}
  let total=m.delay+m.duration+a.elapsed;if !total.is_finite()||total<=0.{return None}
  let e=Event{source:id,serial:n.serial,row:n.row,group:n.group};
  let n=bound(k,id,e)?;
  let h=Host{event:e,origin:k.controller,life:local_life,id,serial:n.serial,position:m.position,scale:a.scale,total,elapsed:if body.is_some(){4.}else{0.},closed:false,body};
  STATE.with(|s|{
    if s.key!=Some(k){clear(ctx,s,Some(k));}
    s.host.push(h);
    // This is the actual source birth before first native enqueue.
    let seq=s.seq.get_or_insert_with(ActionSequence::default).issue();
    if emit(ctx,seq,h,m){if let Some(last)=s.host.last_mut(){last.elapsed=0.;}}
  });Some(id)
 })();
 if accepted.is_none(){ds_sdk::world::cancel_world_attack(ctx,id);if let Some(h)=hlr(){(h.unbind)(k.actor,id)}}
 accepted
}
#[inline(never)]
fn stationary_rebind(ctx:&MonsterContext<'_>,old:Key,k:Key,p:&mut Peer)->bool{
 let Some(body)=p.body else{return false};let Some(entry)=body.entry else{return false};
 let Some(l)=life(k)else{return false};let Some(api)=attached_handoff_api()else{return false};
 if p.closed||p.source_closed||p.id==0||p.life!=l||!scope(ctx)||k.area!=1||
    !body_network::attached_previous(ctx,old.controller,entry,body.clip,body.action){return false}
 let Some(before)=native(k,p.id)else{return false};
 if before.serial!=p.serial||before.row!=p.event.row||before.group!=p.event.group||before.registered!=1||
    !matches!(before.targets,1|23)||!motion(k,p.id).is_some_and(|m|m.position==p.position){return false}
 let req=AttachedHandoff{rule:rule_origin(old,l,p.event,p.origin),id:p.id,previous_controller:old.controller,current_controller:k.controller,
   previous_local:u8::from(old.owned),current_local:u8::from(k.owned)};
 if !(api.rebind)(&req){return false}
 let Some(after)=native(k,p.id)else{return false};if after!=(Native{targets:1,..before}){return false}
 p.retained=true;p.last_frame=ctx.character().motion_frame().frame;true
}
#[inline(never)]
fn stationary_control(ctx:&MonsterContext<'_>,s:&mut Stream,k:Key)->bool{
 let Some(old)=s.key else{return false};
 if old.actor!=k.actor||old.spawn!=k.spawn||old.area!=k.area||old.generation!=k.generation||old.controller==k.controller||!scope(ctx){return false}
 let mut keep=Vec::new();
 for h in s.host.drain(..){
   let mut p=Peer{event:h.event,origin:h.origin,id:h.id,serial:h.serial,sequence:0,closed:h.closed,source_closed:false,life:h.life,body:h.body,
     position:h.position,retained:false,last_frame:ctx.character().motion_frame().frame};
   if stationary_rebind(ctx,old,k,&mut p){keep.push(p);continue}cancel(ctx,k,h.id,h.serial);
 }
 for mut p in s.peer.drain(..){
   if stationary_rebind(ctx,old,k,&mut p){keep.push(p);continue}if p.id!=0{cancel(ctx,k,p.id,p.serial);}
 }
 replace(s,Some(k));s.peer=keep;true
}
#[inline(never)]
fn stationary_retained_tick(ctx:&MonsterContext<'_>,k:Key,s:&mut Stream){
 if !s.peer.iter().any(|p|p.retained&&p.id!=0){return}
 let l=life(k);let m=ctx.character().motion_frame();let stamp=body_network::accepted_entry(ctx);
 for p in s.peer.iter_mut().filter(|p|p.retained&&p.id!=0){
   let valid=p.body.is_some_and(|b|ctx.current_action()==b.action&&ctx.character().packed_motion()==b.clip&&
       stamp.is_none_or(|stamp|Some(stamp)==b.entry));
   if !scope(ctx)||k.area!=1||l!=Some(p.life)||!valid||m.ended||!m.frame.is_finite()||!m.blend.is_finite()||m.blend>0.||m.frame<p.last_frame||
      !native(k,p.id).is_some_and(|n|n.serial==p.serial&&n.row==p.event.row&&n.group==p.event.group&&n.registered==1&&n.targets==1)||
      !motion(k,p.id).is_some_and(|src|src.position==p.position){cancel(ctx,k,p.id,p.serial);p.id=0;p.closed=true;p.source_closed=true;}
   else{p.last_frame=m.frame;}
 }
 s.peer.retain(|p|!p.retained||p.id!=0);
}
#[inline(never)]
pub(crate) fn stationary_relinquished(ctx:&MonsterContext<'_>,id:u32)->bool{
 let Some(k)=key(ctx).filter(|k|!k.owned)else{return false};
 STATE.with(|s|s.key==Some(k)&&s.peer.iter().any(|p|p.retained&&!p.closed&&p.id==id&&id!=0&&p.body.is_some()&&
    native(k,id).is_some_and(|n|n.serial==p.serial&&n.row==p.event.row&&n.group==p.event.group&&n.targets==1&&n.registered==1)))
}
pub(crate) fn retire_identity(ctx:&MonsterContext<'_>){attached_identity(ctx);beam_identity(ctx);let k=key(ctx);STATE.with(|s|{
 if s.key!=k{if !k.is_some_and(|k|stationary_control(ctx,s,k)){clear(ctx,s,k);}}
 if let Some(k)=k{stationary_retained_tick(ctx,k,s);}
});}
pub(crate) fn owner_tick(ctx:&MonsterContext<'_>){
 attached_owner_tick(ctx);beam_owner_tick(ctx);
 let Some(k)=key(ctx).filter(|k|k.owned)else{return};let dt=ctx.character().scene_frames();if !dt.is_finite()||dt<0.{return}
 STATE.with(|s|{
  if s.key!=Some(k){clear(ctx,s,Some(k));}
  let active=scope(ctx)&&life(k).is_some();let stamp=body_network::accepted_entry(ctx);
  for h in &mut s.host{
   let source_live=if let Some(b)=&mut h.body{
     let same=ctx.current_action()==b.action&&ctx.character().packed_motion()==b.clip;
     if b.entry.is_none()&&same{b.entry=stamp;}
     same&&b.entry==stamp
   }else{true};
   let active=active&&source_live;
   if !active{h.closed=true;cancel(ctx,k,h.id,h.serial);}
   let n=native(k,h.id).filter(|n|n.registered==1&&n.serial==h.serial&&n.row==h.event.row&&n.group==h.event.group);
   let m=if active&&n.is_some(){motion(k,h.id)}else{None};
   if let Some(m)=m.filter(|m|m.position==h.position){
    h.elapsed+=dt;
    // Periodic recovery is only current live source contact and remaining
    // native time, never replay an expired historical hit.
    if h.elapsed>=4.{let seq=s.seq.get_or_insert_with(ActionSequence::default).issue();if emit(ctx,seq,*h,m){h.elapsed=0.;}}
   }else{
    if !h.closed{cancel(ctx,k,h.id,h.serial);}h.closed=true;
    let seq=s.seq.get_or_insert_with(ActionSequence::default).issue();
    let (meta,stamp)=if let Some(b)=h.body{if let Some((entry,epoch))=b.entry{(attached_meta(h.event,h.origin),u32::from(entry)|(u32::from(epoch)<<16))}else{h.elapsed=f32::INFINITY;continue}}else{(metadata(h.event),0)};
    if network::send(ctx,&[header(seq,3,h.body.is_some()),h.event.source,meta,stamp]){h.elapsed=f32::INFINITY;}
   }
  }
  s.host.retain(|h|!h.closed||h.elapsed.is_finite());
 });
}
fn peer_close(ctx:&MonsterContext<'_>,k:Key,s:&mut Stream,e:Event,origin:u8,body:Option<BodyRoot>,seq:u16){
 if let Some(p)=s.peer.iter_mut().find(|p|p.event==e&&p.origin==origin&&p.body.and_then(|b|b.entry)==body.and_then(|b|b.entry)){
  if !newer(seq,p.sequence)&&seq!=p.sequence{return}
  if p.id!=0{cancel(ctx,k,p.id,p.serial);p.id=0;}p.sequence=seq;p.closed=true;p.source_closed=true;
 }else{s.peer.push(Peer{event:e,origin,id:0,serial:0,sequence:seq,closed:true,source_closed:true,life:life(k).unwrap_or_default(),body,position:[0.;3],retained:false,last_frame:0.});}
}
fn apply(ctx:&mut MonsterContext<'_>,k:Key,s:&mut Stream,a:Assembly){
 let (Some([source,meta,reserved]),Some(pos),Some([age,scale,remaining]))=(a.parts[0],a.parts[1],a.parts[2])else{return};
 if !a.body&&reserved!=0{return}
 let Some((e,origin))=(if a.body{attached_event(source,meta)}else{decode_event(source,meta).map(|e|(e,k.controller))})else{return};if origin!=k.controller{return}
 let pos=pos.map(f32::from_bits);let age=f32::from_bits(age);let scale=f32::from_bits(scale);let remaining=f32::from_bits(remaining);
 if !stationary(e.row,scale)||!pos.into_iter().all(f32::is_finite)||!age.is_finite()||age<0.||!remaining.is_finite()||remaining<=0.||!a.wait.is_finite()||a.wait<0.{return}
 let body=if a.body{let Some(clip)=body_root_clip(e.row,scale)else{return};let entry=(reserved as u16,(reserved>>16)as u16);
    if k.area!=1||ctx.character().packed_motion()!=clip||body_network::accepted_entry(ctx)!=Some(entry){return}
    Some(BodyRoot{clip,action:ctx.current_action(),entry:Some(entry)})
 }else{None};
 let Some(l)=life(k)else{return};
 let exists=s.peer.iter_mut().find(|p|p.event==e&&p.origin==origin&&p.body.and_then(|b|b.entry)==body.and_then(|b|b.entry));
 if let Some(p)=exists {
  if !newer(a.seq,p.sequence){return}
  p.sequence=a.seq;
  if p.source_closed{return}
  if p.life==l{
   if p.closed{return}
   if p.id!=0&&native(k,p.id).is_some_and(|n|n.serial==p.serial&&n.registered==1){return}
   if p.id!=0{cancel(ctx,k,p.id,p.serial);p.id=0;p.closed=true;return}
  }else{if p.id!=0{cancel(ctx,k,p.id,p.serial);p.id=0;}p.life=l;p.closed=false;}
  // Same-life local expiry stays closed; genuine leave or new-life recovery
  // can consume only a fresh complete current-owner remaining window.
 }
 if remaining<=a.wait||!scope(ctx)||!crate::runtime::flight_hit_asset(k.actor,e.row)||!(hlr().is_some_and(|h|(h.ready)())){return}
 let elapsed=age+a.wait;if !elapsed.is_finite(){return}
 let Some(id)=ctx.spawn_world_attack(&WorldAttack{row:e.row,yaw:0,position:pos,scale,delay:0.,elapsed,damage_flags:0})else{return};
 let got=(||{
  let n=native(k,id)?;if n.row!=e.row||n.group!=e.group{return None}
  let m=motion(k,id)?;if m.position!=pos||(m.delay+m.duration-(remaining-a.wait)).abs()>0.02{return None}
  let n=bound_origin(k,id,e,origin)?;Some(n.serial)
 })();
 if let Some(serial)=got{let item=Peer{event:e,origin,id,serial,sequence:a.seq,closed:false,source_closed:false,life:l,body,position:pos,retained:false,last_frame:ctx.character().motion_frame().frame};if let Some(p)=s.peer.iter_mut().find(|p|p.event==e&&p.origin==origin&&p.body.and_then(|b|b.entry)==body.and_then(|b|b.entry)){*p=item}else{s.peer.push(item);}}
 else{ds_sdk::world::cancel_world_attack(ctx,id);if let Some(h)=hlr(){(h.unbind)(k.actor,id)}}
}
pub(crate) fn receive(ctx:&MonsterContext<'_>,w:Words){
 if attached_tagged(&w){attached_receive(ctx,w);return}
 if beam_tagged(&w){beam_receive(ctx,w);return}
 let Some(k)=key(ctx).filter(|k|!k.owned)else{return};if !tagged(&w)||!scope(ctx){return}
 let seq=w[0]as u16;let part=((w[0]>>16)&3)as usize;let body=body_tagged(&w);
 STATE.with(|s|{
  if s.key!=Some(k){clear(ctx,s,Some(k));}
  if part==3{
    if body{if let Some((e,origin))=attached_event(w[1],w[2]){if origin==k.controller{
     let clip=match e.row{60=>145,61=>139,62=>176,_=>return};let body=BodyRoot{clip,action:ctx.current_action(),entry:Some((w[3]as u16,(w[3]>>16)as u16))};peer_close(ctx,k,s,e,origin,Some(body),seq);
    }}}else if w[3]==0{if let Some(e)=decode_event(w[1],w[2]){peer_close(ctx,k,s,e,k.controller,None,seq);}}return
  }
  let payload=[w[1],w[2],w[3]];
  if let Some(a)=s.assembly.iter_mut().find(|a|a.seq==seq&&a.body==body){if a.parts[part].is_none(){a.parts[part]=Some(payload)}else if a.parts[part]!=Some(payload){a.wait=f32::INFINITY;}}
  else if s.assembly.len()<128{let mut a=Assembly{seq,body,parts:[None;3],wait:0.};a.parts[part]=Some(payload);s.assembly.push(a);}
 });
}
pub(crate) fn replica_tick(ctx:&mut MonsterContext<'_>){
 attached_replica_tick(ctx);beam_replica_tick(ctx);
 let Some(k)=key(ctx).filter(|k|!k.owned)else{return};let dt=ctx.character().scene_frames();if !dt.is_finite()||dt<0.{return}
 STATE.with(|s|{
  if s.key!=Some(k){clear(ctx,s,Some(k));}
  if !scope(ctx){for p in &mut s.peer{if p.id!=0{cancel(ctx,k,p.id,p.serial);p.id=0;}}s.assembly.clear();return}
  let stamp=body_network::accepted_entry(ctx);
  for p in &mut s.peer{
   if p.retained{continue}
   let ended=p.body.is_some_and(|b|ctx.current_action()!=b.action||ctx.character().packed_motion()!=b.clip||
      ctx.character().motion_ended()||stamp.is_some_and(|stamp|Some(stamp)!=b.entry));
   if p.id!=0&&(ended||life(k)!=Some(p.life)||!native(k,p.id).is_some_and(|n|n.serial==p.serial&&n.registered==1)){
     cancel(ctx,k,p.id,p.serial);p.id=0;p.closed=ended||life(k)==Some(p.life);
   }
   if ended{p.source_closed=true;}
  }
  let mut i=0;while i<s.assembly.len(){
   if s.assembly[i].parts.iter().all(Option::is_some){
    let a=s.assembly[i];let ready=!a.body||a.parts[0].is_some_and(|p|body_network::accepted_entry(ctx)==Some((p[2]as u16,(p[2]>>16)as u16)));
    if ready{let a=s.assembly.swap_remove(i);apply(ctx,k,s,a);continue}
   }
   s.assembly[i].wait+=dt;if s.assembly[i].wait>=64.||!s.assembly[i].wait.is_finite(){s.assembly.swap_remove(i);continue}i+=1;
  }
 });
}
pub(crate) fn destroy(actor:u32){attached_destroy(actor);beam_destroy(actor);STATE.with(|s|if s.key.is_some_and(|k|k.actor==actor){replace(s,None)});}
pub(crate) fn checkpoint_idle()->bool{
 attached_idle()&&STATE.with(|s|s.host.iter().all(|h|h.closed)&&s.peer.iter().all(|p|p.closed)&&s.assembly.is_empty())&&
 BEAMS.with(|s|s.host.iter().all(|h|h.closed)&&s.peer.iter().all(|p|p.source_closed&&p.id==0)&&s.assembly.is_empty())
}
include!("attached_ground_net.rs");
include!("moving_hit_uplink.rs");
 include!("swept_beam_network.rs");
}
#[cfg(feature="formal-original-deck")]
pub(crate) use inner::*;
