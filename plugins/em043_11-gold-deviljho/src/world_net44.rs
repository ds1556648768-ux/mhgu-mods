//! Source-owned fixed world contact publications. Only successful real MWA1
//! allocation creates an event. Core does not synthesize contacts or send damage.
extern crate alloc;
use alloc::{collections::BTreeMap,vec::Vec};
use core::num::NonZeroU64;
use mhgu_sdk::{entity::MonsterSpawn,monster::{context::MonsterContext,world::WorldAttack},sync::Shared};
use crate::{ds_sdk,pair_spawn_host as pair};
include!("world_net44_rows.rs");
include!("attached_net45_rows.rs");
include!("hde_local47_rows.rs");
include!("../forge-host/src/replication42_slots.rs");
#[derive(Clone,Copy,Debug,PartialEq)]pub struct Wire{pub id:u16,pub row:u16,pub yaw:u16,pub area:u8,pub position:[f32;3],pub scale:f32,pub elapsed:f32,pub epoch:u32,pub clock:f32,pub cancel:bool,pub attached:bool,pub key:u32,pub clip:u16,pub frame:f32,pub moving:bool,pub delay:f32,pub duration:f32,pub origin:f32}
#[derive(Clone,Copy)]struct Entry{wire:Wire,handle:u32,born:f32,sent:Option<u32>,cancel_at:Option<u32>,uplink:Option<LocalRule>,source_key:u32,source_admission:u64}
struct Owner{spawn:MonsterSpawn,attempt:NonZeroU64,area:u8,next:u16,entries:Vec<Entry>,retired:Vec<(u32,u32,u64)>}
static OWNERS:Shared<BTreeMap<u32,Owner>>=Shared::new(BTreeMap::new());
pub fn limit(row:u16,attached:bool)->Option<f32>{(if attached{ATTACHED_LIMITS}else{LIMITS}).iter().find_map(|&(r,t)|(r==row).then_some(f32::from(t)))}
const MOVING:&[u16]=&[138,140,144,146];
static DEPARTED:Shared<BTreeMap<u32,(MonsterSpawn,Vec<(u16,u16,u32)>)>>=Shared::new(BTreeMap::new());
pub fn remember52(c:&MonsterContext<'_>,wire:Wire){DEPARTED.with(|v|{let x=v.entry(c.actor_address()).or_insert_with(||(c.spawn(),Vec::new()));if x.0!=c.spawn(){*x=(c.spawn(),Vec::new())}let id=(wire.id,wire.row,wire.origin.to_bits());if !x.1.contains(&id){x.1.push(id);}});}
fn departed52(c:&MonsterContext<'_>,w:&Wire)->bool{DEPARTED.with(|v|v.get(&c.actor_address()).is_some_and(|x|x.0==c.spawn()&&x.1.contains(&(w.id,w.row,w.origin.to_bits()))))}

#[repr(C)]#[derive(Clone,Copy,Default,PartialEq)]struct MotionKey{owner:u32,handle:u32,kind:u16,set_id:u16,revision:u8,area:u8,reserved:u16}
#[repr(C)]#[derive(Clone,Copy,Default)]struct MotionSnapshot{key:MotionKey,delay:f32,duration:f32,position:[f32;3]}
#[repr(C)]struct MotionApi{read:extern "C" fn(&MotionKey,&mut MotionSnapshot)->bool,move_checked:extern "C" fn(&MotionKey,&[f32;3],&mut MotionSnapshot)->bool}
const _:()={assert!(core::mem::size_of::<MotionKey>()==16);assert!(core::mem::size_of::<MotionSnapshot>()==36);};
fn motion_api()->Option<&'static MotionApi>{unsafe{mhgu_sdk::service::find_on_game_thread(c"mhgu::MonsterWorldMotionReceiptV1",u32::from_le_bytes(*b"WMC1"))}}
fn motion_key(c:&MonsterContext<'_>,handle:u32)->MotionKey{let s=c.spawn();MotionKey{owner:c.actor_address(),handle,kind:s.kind,set_id:s.set_id,revision:s.revision,area:c.character().area(),reserved:0}}
fn motion_valid(key:MotionKey,s:MotionSnapshot)->Option<MotionSnapshot>{(s.key==key&&s.delay==0.&&s.duration.is_finite()&&s.duration>0.&&s.position.iter().all(|v|v.is_finite())).then_some(s)}
#[inline(never)]fn motion_read(c:&MonsterContext<'_>,h:u32)->Option<MotionSnapshot>{let api=motion_api()?;let key=motion_key(c,h);let mut s=MotionSnapshot::default();if !(api.read)(&key,&mut s){return None}motion_valid(key,s)}
#[inline(never)]fn motion_move(c:&MonsterContext<'_>,h:u32,p:[f32;3])->Option<MotionSnapshot>{let api=motion_api()?;let key=motion_key(c,h);let mut s=MotionSnapshot::default();if !(api.move_checked)(&key,&p,&mut s)||s.position!=p{return None}motion_valid(key,s)}
#[repr(C)]struct WorldLifeApi{current:extern "C" fn(u32)->crate::ds_sdk::hunter::Life}
#[repr(C)]#[derive(Clone,Copy,Debug,PartialEq,Eq)]pub struct LocalRule{quest:u32,owner:u32,owner_generation:u32,event:[u32;3],window:u32,row:u16,group:u16}
#[repr(C)]struct LocalApi{ready:extern "C" fn()->bool,bind:extern "C" fn(&LocalRule,u32)->bool,unbind:extern "C" fn(u32,u32)}
const _:()=assert!(core::mem::size_of::<LocalRule>()==32);
#[repr(C)]#[derive(Clone,Copy,Debug)]pub struct RemoteHdeReceipt{pub rule:LocalRule,pub sender:u32,pub sender_generation:u32,pub remote_quest:u32,pub remote_life:u32,pub sender_slot:u8,pub outcome:u8,pub native_serial:u16,pub native_result:u32,pub hp_before:i16,pub hp_after:i16}
#[repr(C)]struct UplinkApi{ready:extern "C" fn()->bool,track:extern "C" fn(&LocalRule,u32,extern "C" fn(&RemoteHdeReceipt))->bool,close:extern "C" fn(&LocalRule),report:extern "C" fn(&LocalRule,&crate::ds_sdk::hunter::Life)->bool}
const _:()=assert!(core::mem::size_of::<RemoteHdeReceipt>()==60);
static REMOTE_REPORTS:Shared<BTreeMap<u32,Vec<RemoteHdeReceipt>>>=Shared::new(BTreeMap::new());
fn uplink()->Option<&'static UplinkApi>{unsafe{mhgu_sdk::service::find_on_game_thread(c"dongshu::FrontierHdeReceiptUplinkV1",u32::from_le_bytes(*b"HRU1"))}}
/// The provider already authenticated the actual native sender and settled
/// outcome. Preserve each separate receipt (slot/life/native serial).
#[inline(never)]extern "C" fn remote_receipt53(r:&RemoteHdeReceipt){REMOTE_REPORTS.with(|v|v.entry(r.rule.owner).or_default().push(*r));}
#[inline(never)]pub fn take_remote_receipts53(c:&MonsterContext<'_>)->Vec<RemoteHdeReceipt>{let actor=c.actor_address();let generation=native_generation(c);let rr=REMOTE_REPORTS.with(|v|v.remove(&actor).unwrap_or_default());if !c.locally_owned()||generation.is_none(){return Vec::new()}rr.into_iter().filter(|r|Some(r.rule.owner_generation)==generation).collect()}
#[inline(never)]fn track53(c:&MonsterContext<'_>,w:&Wire,h:u32)->Option<LocalRule>{if !c.locally_owned(){return None}let rule=local_rule(c,w)?;let a=uplink().filter(|a|(a.ready)())?;((a.track)(&rule,h,remote_receipt53)).then_some(rule)}
fn close53(e:&Entry){if let (Some(rule),Some(a))=(e.uplink,uplink()){(a.close)(&rule)}}
fn local_api()->Option<&'static LocalApi>{unsafe{mhgu_sdk::service::find_on_game_thread(c"dongshu::FrontierHdeLocalReceiverV1",u32::from_le_bytes(*b"HLR1"))}}
static LIFE_SAMPLES:Shared<BTreeMap<u32,crate::ds_sdk::lifecycle::Sample>>=Shared::new(BTreeMap::new());
static CONTROL_EDGES:Shared<BTreeMap<u32,(u8,u8,u32)>>=Shared::new(BTreeMap::new());
pub fn control_edge48(c:&MonsterContext<'_>,previous:u8)->bool{
 native_generation(c).is_some_and(|g|c.network_controller().is_some_and(|now|now!=previous&&CONTROL_EDGES.with(|v|v.get(&c.actor_address()).copied())==Some((previous,now,g))))
}
pub fn on_lifecycle(event:&crate::ds_sdk::lifecycle::Event){
 let s=event.current;
 if s.actor==0||s.generation==0{return}
 if event.has(crate::ds_sdk::lifecycle::DESTROY|crate::ds_sdk::lifecycle::DEATH)||s.dead!=0{CONTROL_EDGES.with(|v|{v.remove(&s.actor);});}
 else if event.has(crate::ds_sdk::lifecycle::CONTROL){let before=event.previous;CONTROL_EDGES.with(|v|{v.remove(&s.actor);if before.generation==s.generation&&before.local==0&&s.local==1&&before.controller!=s.controller&&before.controller<256&&s.controller<256{v.insert(s.actor,(before.controller as u8,s.controller as u8,s.generation));}});}
 LIFE_SAMPLES.with(|v|if event.has(crate::ds_sdk::lifecycle::DESTROY|crate::ds_sdk::lifecycle::DEATH)||s.dead!=0{v.remove(&s.actor);}else{v.insert(s.actor,s);});
}
pub(crate) fn native_generation(c:&MonsterContext<'_>)->Option<u32>{
 let id=c.spawn();let actor=c.actor_address();let controller=c.network_controller().map_or(256,u16::from);
 LIFE_SAMPLES.with(|v|v.get(&actor).copied()).filter(|s|s.generation!=0&&s.kind==id.kind&&s.set_id==id.set_id&&s.revision==id.revision&&s.area==c.character().area()&&s.controller==controller&&s.local==c.locally_owned() as u8&&s.dead==0).map(|s|s.generation)
}
pub(crate) fn source_generation48(c:&MonsterContext<'_>)->Option<u32>{native_generation(c)}
fn local_life(c:&MonsterContext<'_>)->Option<crate::ds_sdk::hunter::Life>{
 let hunter=unsafe{mhgu_sdk::hunter::Hunter::local()}?;if !hunter.is_quest()||!unsafe{hunter.is_alive()}||hunter.area()!=c.character().area(){return None}
 let api:&WorldLifeApi=unsafe{mhgu_sdk::service::find_on_game_thread(c"dongshu::FrontierWorldLifeV1",u32::from_le_bytes(*b"WLC1"))?};let life=(api.current)(hunter.actor_address());
 let q=pair::receipts::current_hunter_session(c)?;if life.quest!=q||life.actor==0||life.hunter!=hunter.actor_address(){return None}Some(life)
}
fn local_rule(c:&MonsterContext<'_>,w:&Wire)->Option<LocalRule>{
 let life=local_life(c)?;let generation=native_generation(c)?;let group=NATIVE_GROUPS.iter().find_map(|&(r,g)|(r==w.row).then_some(g))?;
 Some(LocalRule{quest:life.quest,owner:c.actor_address(),owner_generation:generation,event:[w.origin.to_bits(),u32::from(w.id)|(u32::from(w.area)<<16),u32::from(w.row)],window:1,row:w.row,group})
}
#[inline(never)]fn local_bind(c:&MonsterContext<'_>,w:&Wire,h:u32)->bool{
 let Some(api)=local_api().filter(|a|(a.ready)())else{return false};let Some(rule)=local_rule(c,w)else{return false};(api.bind)(&rule,h)
}
#[inline(never)]pub fn local_unbind(actor:u32,h:u32){if let Some(a)=local_api(){(a.unbind)(actor,h);}}
#[inline(never)]pub fn peer_cancel(c:&MonsterContext<'_>,h:u32){c.cancel_world_attack(h);local_unbind(c.actor_address(),h);}
#[repr(C)]#[derive(Default)]struct NativeSource57{owner:u32,id:u32,raw:u32,root_raw:u32,hde:u32,hts:u32,kind:u16,set_id:u16,row:u16,group:u16,serial:u16,revision:u8,area:u8,controller:u8,local:u8,targets:u8,registered:u8}
#[repr(C)]struct MhaRead57{listen:usize,describe:extern "C" fn(u32,u32,&mut NativeSource57)->bool,restrict:usize}
const _:()=assert!(core::mem::size_of::<NativeSource57>()==40);
/// Positive cancellation and an expired closed source event must already
/// exist before this independent native no-live-slot check is used.
#[inline(never)]fn cancelled_slot57(c:&MonsterContext<'_>,h:u32)->bool{let Some(a):Option<&MhaRead57>=(unsafe{mhgu_sdk::service::find_on_game_thread(c"mhgu::MonsterHdeWorldAdmissionV1",u32::from_le_bytes(*b"MHA1"))})else{return false};let mut source=NativeSource57::default();!(a.describe)(c.actor_address(),h,&mut source)}
/// Never use absence of a native receipt alone. A native real source event
/// had to be allocated, cancelled, independently retired and HRU closed
/// under the exact current source action, actor, spawn and attempt.
#[inline(never)]pub fn retired_source57(c:&MonsterContext<'_>,attempt:NonZeroU64,admission:u64,handles:&[u32])->bool{
 let key=action_key(c);if admission==0{return false}OWNERS.with(|v|v.get(&c.actor_address()).is_some_and(|o|o.spawn==c.spawn()&&o.attempt==attempt&&o.area==c.character().area()&&o.entries.is_empty()&&o.retired.iter().any(|&(_,k,a)|k==key&&a==admission)&&handles.iter().all(|h|o.retired.contains(&(*h,key,admission)))))
}
fn action_key(c:&MonsterContext<'_>)->u32{let a=c.current_action();u32::from(a.group)|(u32::from(a.slot)<<8)|(u32::from(c.action_seed())<<16)}
pub fn valid(w:&Wire)->bool{w.id!=0&&w.area!=u8::MAX&&w.position.iter().all(|v|v.is_finite())&&w.scale.is_finite()&&w.scale>0.&&w.elapsed.is_finite()&&w.elapsed>=0.&&w.clock.is_finite()&&(0. ..16_777_216.).contains(&w.clock)&&w.origin.is_finite()&&w.origin>=0.&&w.origin<=w.clock&&(!w.attached||MOTIONS.iter().any(|&(clip,len)|clip==w.clip&&w.frame.is_finite()&&(0. ..f32::from(len)).contains(&w.frame)))&&limit(w.row,w.attached).is_some_and(|t|if w.moving{!w.attached&&MOVING.contains(&w.row)&&w.delay==0.&&w.duration.is_finite()&&w.duration>0.&&w.duration<=t.max(10.)}else{w.elapsed<t&&w.delay==0.&&w.duration==0.})}
fn owner(c:&MonsterContext<'_>)->Option<(NonZeroU64,u32,f32)>{let a=pair::admitted_attempt(c)?;let (t,clock)=pair::source_native_clock(c)?;Some((a,t,clock))}
/// Old local authority's native class1 mask may contain non-hunter categories.
/// On a real CONTROL loss cancel the same live source contacts before unbind.
/// No replay or remote state conversion is performed.
#[inline(never)]pub fn depart_owner52(c:&MonsterContext<'_>){
 if c.locally_owned(){return}let actor=c.actor_address();let spawn=c.spawn();
 let old=OWNERS.with(|v|if v.get(&actor).is_some_and(|o|o.spawn==spawn){v.remove(&actor)}else{None});
 if let Some(o)=old{for e in o.entries{remember52(c,e.wire);peer_cancel(c,e.handle);close53(&e);}}
}
/// Native HP0 transition: cancel owner-local contacts and close exact
/// original source registrations; never keep attacks on an actual corpse.
#[inline(never)]pub fn death_retire58(c:&MonsterContext<'_>){if c.health().0!=0||c.current_action().group!=11{return}let actor=c.actor_address();let spawn=c.spawn();let old=OWNERS.with(|v|if v.get(&actor).is_some_and(|o|o.spawn==spawn){v.remove(&actor)}else{None});if let Some(o)=old{for e in o.entries{remember52(c,e.wire);peer_cancel(c,e.handle);close53(&e);}}}
pub fn retire(actor:u32){REMOTE_REPORTS.with(|v|{v.remove(&actor);});DEPARTED.with(|v|{v.remove(&actor);});CONTROL_EDGES.with(|v|{v.remove(&actor);});LIFE_SAMPLES.with(|v|{v.remove(&actor);});if let Some(o)=OWNERS.with(|v|v.remove(&actor)){for e in o.entries{local_unbind(actor,e.handle);close53(&e);}}}
#[inline(never)]
pub fn spawn(c:&mut MonsterContext<'_>,a:&WorldAttack,moving:bool)->Option<u32>{
 if local_api().is_none_or(|a|!(a.ready)())||a.delay!=0.||a.damage_flags!=0{return None}
 let h=ds_sdk::world::spawn_world_attack(c,a)?;
 let (position,delay,duration)=if moving{let Some(s)=motion_read(c,h)else{peer_cancel(c,h);return None};(s.position,s.delay,s.duration)}else{(a.position,0.,0.)};
 if !record(c,h,Wire{id:1,row:a.row,yaw:a.yaw,area:c.character().area(),position,scale:a.scale,elapsed:a.elapsed,epoch:0,clock:0.,cancel:false,attached:false,key:0,clip:0,frame:0.,moving,delay,duration,origin:0.}){peer_cancel(c,h);return None}Some(h)
}
/// Real joint-bound HDE allocation, using the same native manager and real
/// owner action/seed/packed clip; no alternate hit system.
#[inline(never)]
pub fn attach(c:&mut MonsterContext<'_>,row:u16,elapsed:f32)->Option<u32>{
    if local_api().is_none_or(|a|!(a.ready)()){return None}
    let h=c.spawn_attached_attack_with_handle(row,elapsed)?;let ch=c.character();let frame=ch.motion_frame();
    if frame.ended||!record(c,h,Wire{id:1,row,yaw:0,area:ch.area(),position:[0.;3],scale:1.,elapsed,epoch:0,clock:0.,cancel:false,attached:true,key:action_key(c),clip:ch.packed_motion(),frame:frame.frame,moving:false,delay:0.,duration:0.,origin:0.}){peer_cancel(c,h);return None}Some(h)
}
/// Native source move: no inherited FRT1 optimistic keep acknowledgement.
#[inline(never)]
pub fn move_owner(c:&MonsterContext<'_>,h:u32,position:[f32;3]){
 if motion_api().is_none(){cancel(c,h);return}
 let s=motion_move(c,h,position);if s.is_none(){peer_cancel(c,h);}let Some((a,t,_))=owner(c)else{return};let actor=c.actor_address();let spawn=c.spawn();
 OWNERS.with(|v|if let Some(o)=v.get_mut(&actor).filter(|o|o.spawn==spawn&&o.attempt==a){if let Some(e)=o.entries.iter_mut().find(|e|e.handle==h&&e.wire.moving&&e.cancel_at.is_none()){
   if let Some(s)=s{e.wire.position=s.position;e.wire.delay=s.delay;e.wire.duration=s.duration;e.sent=None}else{e.cancel_at=Some(t);e.sent=None}
 }});
}
fn record(c:&MonsterContext<'_>,h:u32,mut wire:Wire)->bool{
 let Some((attempt,epoch,clock))=owner(c)else{return false};let source_admission=pair::source_contact_epoch57(c).unwrap_or(0);wire.epoch=epoch;wire.clock=clock;wire.origin=clock;if !valid(&wire){return false}
 let actor=c.actor_address();let spawn=c.spawn();
 OWNERS.with(|v|{let o=v.entry(actor).or_insert_with(||Owner{spawn,attempt,area:wire.area,next:0,entries:Vec::new(),retired:Vec::new()});if o.spawn!=spawn||o.attempt!=attempt||o.area!=wire.area{for e in core::mem::take(&mut o.entries){local_unbind(actor,e.handle);close53(&e);}*o=Owner{spawn,attempt,area:wire.area,next:0,entries:Vec::new(),retired:Vec::new()};}
 let Some(id)=o.next.checked_add(1)else{return false};o.next=id;wire.id=id;if !local_bind(c,&wire,h){return false}let uplink=track53(c,&wire,h);let source_key=action_key(c);o.retired.retain(|&(_,k,a)|k==source_key&&a==source_admission);o.entries.push(Entry{wire,handle:h,born:clock,sent:None,cancel_at:None,uplink,source_key,source_admission});true})
}

#[inline(never)]
pub fn cancel(c:&MonsterContext<'_>,h:u32){
 ds_sdk::world::cancel_world_attack(c,h);local_unbind(c.actor_address(),h);
 let Some((a,t,_))=owner(c)else{return};let actor=c.actor_address();let spawn=c.spawn();
 OWNERS.with(|v|if let Some(o)=v.get_mut(&actor).filter(|o|o.spawn==spawn&&o.attempt==a){if let Some(e)=o.entries.iter_mut().find(|e|e.handle==h&&e.cancel_at.is_none()){e.cancel_at=Some(t);e.sent=None;}});
}
#[inline(never)]
pub fn outgoing(c:&MonsterContext<'_>)->Vec<Wire>{
 let Some((a,t,clock))=owner(c)else{return Vec::new()};let actor=c.actor_address();let spawn=c.spawn();let area=c.character().area();
 OWNERS.with(|v|{let Some(o)=v.get_mut(&actor).filter(|o|o.spawn==spawn&&o.attempt==a&&o.area==area)else{return Vec::new()};
 for e in &mut o.entries{if e.wire.moving&&e.cancel_at.is_none(){match motion_read(c,e.handle){Some(s)=>{e.wire.position=s.position;e.wire.delay=s.delay;e.wire.duration=s.duration},None=>{peer_cancel(c,e.handle);e.cancel_at=Some(t);e.sent=None}}}}
 for e in &mut o.entries{if e.cancel_at.is_none()&&!e.wire.moving&&!limit(e.wire.row,e.wire.attached).is_some_and(|l|e.wire.elapsed+(clock-e.born).max(0.)<l){peer_cancel(c,e.handle);e.cancel_at=Some(t);e.sent=None;}}
 let retired=&mut o.retired;o.entries.retain(|e|if let Some(at)=e.cancel_at{if t.saturating_sub(at)<=12{true}else if !cancelled_slot57(c,e.handle){peer_cancel(c,e.handle);true}else{local_unbind(actor,e.handle);close53(e);retired.push((e.handle,e.source_key,e.source_admission));false}}else{true});
 o.entries.iter().filter_map(|e|{if e.wire.moving&&e.cancel_at.is_none()&&e.sent.is_some()||e.sent.is_some_and(|n|t.saturating_sub(n)<6){return None}let mut w=e.wire;w.epoch=t;w.clock=clock;if e.cancel_at.is_some(){w.cancel=true}else{w.elapsed+=(clock-e.born).max(0.)}Some(w)}).collect()})
}
pub fn sent(c:&MonsterContext<'_>,wire:Wire){let actor=c.actor_address();let spawn=c.spawn();OWNERS.with(|v|if let Some(o)=v.get_mut(&actor).filter(|o|o.spawn==spawn&&o.area==wire.area){if let Some(e)=o.entries.iter_mut().find(|e|e.wire.id==wire.id&&e.cancel_at.is_some()==wire.cancel){e.sent=Some(wire.epoch);}});}
/// Genuine local native collision on the peer, as in the team's Howling and
/// Voljang. This API does not apply HP damage, choose targets or mutate owner AI.
#[inline(never)]
pub fn peer_create(c:&mut MonsterContext<'_>,w:&Wire)->Option<u32>{
 if c.locally_owned()||pair::observed_attempt(c).is_none()||!c.in_active_area()||c.health().0==0||c.character().area()!=w.area||w.cancel||!valid(w)||departed52(c,w){return None}
 if w.attached{
    if action_key(c)!=w.key||c.character().packed_motion()!=w.clip||c.character().motion_ended(){return None}
    let h=c.spawn_attached_attack_with_handle(w.row,w.elapsed)?;
    if !local_bind(c,w,h){peer_cancel(c,h);return None}return Some(h)
 }
 if matches!(w.row,158..=161)&&!pair::receipts::launch_peer_ready(c,w.row){return None}
 if w.moving&&(motion_api().is_none()||!limit(w.row,false).is_some_and(|t|w.elapsed<t)){return None}
 let h=c.spawn_world_attack(&WorldAttack{row:w.row,yaw:w.yaw,position:w.position,scale:w.scale,delay:0.,elapsed:w.elapsed,damage_flags:0})?;
 if w.moving&&!motion_read(c,h).is_some_and(|s|s.position==w.position)||!local_bind(c,w,h){peer_cancel(c,h);return None}Some(h)
}
/// Update only a real, still-live peer object. Never allocate from this path.
#[inline(never)]
pub fn peer_move(c:&MonsterContext<'_>,w:&Wire,h:u32)->bool{
 if c.locally_owned()||pair::observed_attempt(c).is_none()||!c.in_active_area()||c.health().0==0||c.character().area()!=w.area||w.cancel||!w.moving||!valid(w){return false}
 motion_read(c,h).is_some()&&motion_move(c,h,w.position).is_some()
}
