//! Exact ABI consumer of the final shared MHA1/HLR1 provider. No hooks here.
use alloc::collections::BTreeMap;
use mhgu_sdk::{hunter::{Hunter,party::{Role,Roster}},monster::{context::MonsterContext,world::WorldAttack},service,sync::Shared};
use crate::{fhr::Life,world_ledger::SourceKey,world_objects::Record};
#[repr(C)]#[derive(Clone,Copy,Default,PartialEq,Eq)]
struct Rule{quest:u32,owner:u32,owner_generation:u32,event:[u32;3],window:u32,row:u16,group:u16}
#[repr(C)]#[derive(Clone,Copy,Default)]
struct Receipt{rule:Rule,life:Life,native_serial:u16,outcome:u8,reserved:u8,native_result:u32,hp_before:i16,hp_after:i16}
#[repr(C)]struct Api{ready:extern "C" fn()->bool,bind:extern "C" fn(&Rule,u32)->bool,unbind:extern "C" fn(u32,u32),view:extern "C" fn(&Rule,&Life,&mut Receipt)->bool}
fn api()->Option<&'static Api>{unsafe{service::find_on_game_thread(c"dongshu::FrontierHdeLocalReceiverV1",u32::from_le_bytes(*b"HLR1"))}}
#[repr(C)]#[derive(Clone,Copy,Default)]
struct Native{owner:u32,id:u32,raw:u32,root_raw:u32,hde:u32,hts:u32,kind:u16,set_id:u16,row:u16,group:u16,serial:u16,revision:u8,area:u8,controller:u8,local:u8,targets:u8,registered:u8}
#[repr(C)]struct Admission{_listen:usize,describe:extern "C" fn(u32,u32,&mut Native)->bool,_restrict:usize}
fn describe(owner:u32,id:u32)->Option<Native>{let a=unsafe{service::find_on_game_thread::<Admission>(c"mhgu::MonsterHdeWorldAdmissionV1",u32::from_le_bytes(*b"MHA1"))}?;let mut n=Native::default();(a.describe)(owner,id,&mut n).then_some(n)}
#[repr(C)]#[derive(Clone,Copy,Default,PartialEq,Eq)]
struct MotionKey{owner:u32,handle:u32,kind:u16,set_id:u16,revision:u8,area:u8,reserved:u16}
#[repr(C)]#[derive(Clone,Copy,Default)]
pub(super) struct Motion{key:MotionKey,pub delay:f32,pub duration:f32,pub position:[f32;3]}
#[repr(C)]struct MotionApi{read:extern "C" fn(&MotionKey,&mut Motion)->bool,move_checked:extern "C" fn(&MotionKey,&[f32;3],&mut Motion)->bool}
pub(super) fn motion(ctx:&MonsterContext,id:u32,p:Option<[f32;3]>)->Option<Motion>{
 let s=ctx.spawn();let key=MotionKey{owner:ctx.actor_address(),handle:id,kind:s.kind,set_id:s.set_id,revision:s.revision,area:ctx.character().area(),reserved:0};
 let a=unsafe{service::find_on_game_thread::<MotionApi>(c"mhgu::MonsterWorldMotionReceiptV1",u32::from_le_bytes(*b"WMC1"))}?;let mut m=Motion::default();
 let ok=if let Some(p)=p{(a.move_checked)(&key,&p,&mut m)}else{(a.read)(&key,&mut m)};
 (ok&&m.key==key&&m.duration.is_finite()&&m.duration>0.&&m.position.iter().all(|v|v.is_finite())&&p.is_none_or(|p|p==m.position)).then_some(m)
}
const _:()={assert!(core::mem::size_of::<Rule>()==32);assert!(core::mem::size_of::<Receipt>()==56);assert!(core::mem::size_of::<Native>()==40);assert!(core::mem::size_of::<MotionKey>()==16);assert!(core::mem::size_of::<Motion>()==36);};
#[derive(Clone,Copy)]struct Continuity{life:Life,seed:u16,controller:u8}
#[derive(Clone,Copy)]struct Candidate{life:Life,row:u16,pitch:u16,elapsed:f32,wait:f32}
#[derive(Clone,Copy)]struct Replica{id:u32,record:Record,life:Life,left:f32}
#[derive(Default)]struct State{origins:BTreeMap<SourceKey,(Life,u32)>,origin_order:u32,generation:u32,authority:Option<(u8,bool)>,admitted:Option<Continuity>,shown:Option<bool>,bound:BTreeMap<u32,Rule>,observation:BTreeMap<([u32;3],u32),Rule>,pending:BTreeMap<SourceKey,Candidate>,attempted:BTreeMap<SourceKey,()>,replicas:BTreeMap<SourceKey,Replica>,promoted:BTreeMap<u32,Replica>,tracked:BTreeMap<([u32;3],u32),Rule>,attached:alloc::collections::BTreeSet<([u32;3],u32)>}
static STATES:Shared<BTreeMap<u32,State>>=Shared::new(BTreeMap::new());
#[repr(C)]struct RemoteReceipt{rule:Rule,sender:u32,sender_generation:u32,remote_quest:u32,remote_life:u32,sender_slot:u8,outcome:u8,native_serial:u16,native_result:u32,hp_before:i16,hp_after:i16}
#[repr(C)]struct Uplink{ready:extern "C" fn()->bool,track:extern "C" fn(&Rule,u32,extern "C" fn(&RemoteReceipt))->bool,close:extern "C" fn(&Rule),report:extern "C" fn(&Rule,&Life)->bool}
#[repr(C)]struct Handoff{rule:Rule,id:u32,previous_controller:u8,current_controller:u8,previous_local:u8,current_local:u8}
#[repr(C)]struct Transfer{rebind:extern "C" fn(&Handoff)->bool}
const _:()={assert!(core::mem::size_of::<RemoteReceipt>()==60);assert!(core::mem::size_of::<Handoff>()==40);};
fn uplink()->Option<&'static Uplink>{unsafe{service::find_on_game_thread(c"dongshu::FrontierHdeReceiptUplinkV1",u32::from_le_bytes(*b"HRU1"))}}
fn handoff()->Option<&'static Transfer>{unsafe{service::find_on_game_thread(c"dongshu::FrontierHdeLocalHandoffV1",u32::from_le_bytes(*b"HLT1"))}}
pub(super) fn owner_generation(owner:u32)->Option<u32>{STATES.with(|m|m.get(&owner).map(|s|s.generation).filter(|g|*g!=0))}
extern "C" fn remote_report(r:&RemoteReceipt){
 if r.sender_slot>=4||r.sender==0||r.sender_generation==0||r.remote_quest==0||r.remote_life==0||r.native_serial==u16::MAX||!matches!(r.outcome,1|2)||r.hp_before<0||r.hp_after<0||r.hp_after>r.hp_before||r.outcome==1&&(r.native_result==0||r.hp_after==r.hp_before){return}
 // The resident authenticates native source slot and remote generation; this
 // callback observes only a currently tracked authority rule, not foreign HP.
 if !STATES.with(|m|m.get(&r.rule.owner).and_then(|s|s.tracked.get(&(r.rule.event,r.rule.window)))==Some(&r.rule)){return}
 forge::log::prelude::info!("23605 R51 HRU1 actual peer settlement event={:?} window={} row={} sender_slot={} sender={:x} sender_gen={} remote_life={}:{} native_serial={} outcome={} hp={}->{} native_result={}",r.rule.event,r.rule.window,r.rule.row,r.sender_slot,r.sender,r.sender_generation,r.remote_quest,r.remote_life,r.native_serial,r.outcome,r.hp_before,r.hp_after,r.native_result);
}
pub(super) fn close_event(ctx:&MonsterContext,key:SourceKey,window:u32){
 let rule=STATES.with(|m|m.get_mut(&ctx.actor_address()).and_then(|s|{s.attached.remove(&(key.0,window));s.tracked.remove(&(key.0,window))}));
 if let Some(rule)=rule{if let Some(a)=uplink(){(a.close)(&rule);}}
}
pub(super) fn close_all(owner:u32){
 let rules=STATES.with(|m|m.get_mut(&owner).map(|s|{s.attached.clear();core::mem::take(&mut s.tracked)}).unwrap_or_default());
 if let Some(a)=uplink(){for rule in rules.values(){(a.close)(rule);}}
}
fn promote(ctx:&MonsterContext,r:Replica,previous:(u8,bool),current:(u8,bool))->bool{
 if previous.1||!current.1||previous.0==current.0||!r.record.ground||r.left<=0.||life(ctx)!=Some(r.life)||!crate::battle_visible(ctx){return false}
 let Some(rule)=STATES.with(|m|m.get(&ctx.actor_address()).and_then(|s|s.bound.get(&r.id).copied()))else{return false};
 let Some(n)=describe(ctx.actor_address(),r.id).filter(|n|n.registered==1&&n.targets==1&&n.local==1&&n.controller==current.0)else{return false};
 if !motion(ctx,r.id,None).is_some_and(|m|m.position==r.record.position){return false}
 let req=Handoff{rule,id:r.id,previous_controller:previous.0,current_controller:current.0,previous_local:0,current_local:1};
 if !handoff().is_some_and(|a|(a.rebind)(&req)){return false}
 // No HRU authority re-registration, no new native hit serial, no requeue.
 STATES.with(|m|{m.entry(ctx.actor_address()).or_default().promoted.insert(r.id,r);});
 forge::log::prelude::info!("23605 R51 HLT1 preserved stationary local native root event={:?} serial={} id={} old_controller={} new_controller={}",rule.event,n.serial,r.id,previous.0,current.0);true
}

pub(super) fn life(ctx:&MonsterContext)->Option<Life>{life_read(ctx,true,true)}
fn life_read(ctx:&MonsterContext,alive:bool,same_area:bool)->Option<Life>{
 let roster=unsafe{Roster::current()}?;let h=unsafe{Hunter::local()}.filter(|h|h.is_quest()&&(!alive||unsafe{h.is_alive()})&&(!same_area||h.area()==ctx.character().area()))?;
 let m=roster.find(h.actor_address()).filter(|m|m.role==Role::Player&&m.generation!=0&&m.current())?;
 let l=(crate::world_receipt::world_life()?.current)(m.actor);(l.quest!=0&&l.actor!=0&&l.hunter==m.actor).then_some(l)
}
pub(super) fn multiplayer()->bool{unsafe{Roster::current()}.is_some_and(|r|r.iter().any(|m|m.role==Role::Remote))}
pub fn subscribe(){crate::ds_sdk::lifecycle::subscribe(observe);}
fn observe(e:&crate::ds_sdk::lifecycle::Event){
 use crate::ds_sdk::lifecycle as l;
 if e.has(l::DESTROY){close_all(e.current.actor);STATES.with(|m|{m.remove(&e.current.actor);});return}
 if e.current.actor!=0&&e.current.generation!=0{STATES.with(|m|{let s=m.entry(e.current.actor).or_default();if s.generation!=e.current.generation{*s=State{generation:e.current.generation,..Default::default()}}});}
}
pub fn action_entry(ctx:&MonsterContext){
 let a=life(ctx).and_then(|life|Some(Continuity{life,seed:ctx.action_seed(),controller:ctx.network_controller()?}));
 STATES.with(|m|{let s=m.entry(ctx.actor_address()).or_default();s.admitted=a.filter(|_|crate::battle_visible(ctx));});
}
pub fn tick(ctx:&MonsterContext,dt:f32){
 let owner=ctx.actor_address();let shown=crate::battle_visible(ctx)&&ctx.health().0!=0;let current=life(ctx);
 // Actual local FHR settlement only. Keep the observation rule through native
 // cancel because the in-flight 2EE508 callback owns the completion receipt.
 if let (Some(l),Some(bus))=(life_read(ctx,false,false),api()){
  let rules=STATES.with(|m|m.get(&owner).map(|s|s.observation.clone()).unwrap_or_default());
  for (key,rule) in rules{let mut r=Receipt::default();if (bus.view)(&rule,&l,&mut r)&&r.rule==rule&&r.life==l&&matches!(r.outcome,1|2){
    forge::log::prelude::info!("23605 R49 HLR1 real settlement event={:?} window={} row={} hts={} life={}:{} native_serial={} result={} hp={}->{}",rule.event,rule.window,rule.row,rule.group,l.quest,l.actor,r.native_serial,r.outcome,r.hp_before,r.hp_after);
    if !ctx.locally_owned(){if let Some(a)=uplink().filter(|a|(a.ready)()){let _=(a.report)(&rule,&l);}}
    STATES.with(|m|{if let Some(s)=m.get_mut(&owner){s.observation.remove(&key);}});
  }}
 }
 let stale=STATES.with(|m|m.get(&owner).map(|s|s.bound.keys().copied().collect::<alloc::vec::Vec<_>>()).unwrap_or_default());
 if let Some(bus)=api(){for id in stale{if describe(owner,id).is_none(){(bus.unbind)(owner,id);STATES.with(|m|if let Some(s)=m.get_mut(&owner){s.bound.remove(&id);});}}}
 let authority=ctx.network_controller().map(|c|(c,ctx.locally_owned()));
 let previous=STATES.with(|m|m.get(&owner).and_then(|s|s.authority));
 if previous.is_some()&&previous!=authority&&previous.is_some_and(|p|p.1){close_all(owner);}
 // Actual attached source transaction ended only after native action leaves;
 // native cancellation during a segment alone does not close the peer ledger.
 if ctx.locally_owned(){
  let a=ctx.current_action();let close=STATES.with(|m|m.get(&owner).map(|s|s.attached.iter().filter(|(event,_)|event[0]as u16!=ctx.action_seed()||((event[2]>>16)&255)!=u32::from(a.group)||((event[2]>>24)&255)!=u32::from(a.slot)).copied().collect::<alloc::vec::Vec<_>>()).unwrap_or_default());
  for (event,window) in close{close_event(ctx,SourceKey(event),window);}
 }
 let cancel=STATES.with(|m|{let s=m.entry(owner).or_default();let changed=s.shown.replace(shown).is_some_and(|old|old!=shown)||s.authority!=authority;s.authority=authority;
 if changed||!shown||s.admitted.is_some_and(|a|Some(a.life)!=current||Some(a.controller)!=ctx.network_controller()){
 s.admitted=None;s.pending.clear();s.origins.clear();core::mem::take(&mut s.replicas)
 }else{for p in s.pending.values_mut(){if dt.is_finite()&&dt>0.{p.wait+=dt;}}s.pending.retain(|_,p|p.wait<=8.);BTreeMap::new()}});
 // Retire previously promoted local windows on the next actual boundary.
 let promoted=STATES.with(|m|core::mem::take(&mut m.entry(owner).or_default().promoted));
 for (id,mut r) in promoted{
    if dt.is_finite()&&dt>0.{r.left-=dt;}
    if previous==authority&&authority.is_some_and(|a|a.1)&&shown&&Some(r.life)==current&&r.left>0.&&motion(ctx,id,None).is_some_and(|m|m.position==r.record.position){STATES.with(|m|{m.entry(owner).or_default().promoted.insert(id,r);});}else{retire(ctx,id);}
 }
 for r in cancel.values(){
    if !(shown&&previous.zip(authority).is_some_and(|(p,c)|promote(ctx,*r,p,c))){retire(ctx,r.id);}
 }
}
pub(super) fn local_continuity(ctx:&MonsterContext,key:SourceKey)->Option<Life>{
 let l=life(ctx)?;let controller=ctx.network_controller()?;if !crate::battle_visible(ctx){return None}
 STATES.with(|m|{let a=m.get(&ctx.actor_address())?.admitted?;(a.life==l&&a.seed==key.0[0]as u16&&a.controller==controller).then_some(l)})
}
pub(super) fn bind(ctx:&MonsterContext,id:u32,key:SourceKey,window:u32,row:u16)->bool{
 let Some(l)=life_read(ctx,true,!ctx.locally_owned())else{return false};let Some(bus)=api().filter(|a|(a.ready)())else{return false};
 let Some(generation)=STATES.with(|m|m.get(&ctx.actor_address()).map(|s|s.generation)).filter(|g|*g!=0)else{return false};
 let Some(n)=describe(ctx.actor_address(),id)else{return false};let spawn=ctx.spawn();
 if n.owner!=ctx.actor_address()||n.id!=id||n.raw!=n.root_raw||n.row!=row||n.kind!=spawn.kind||n.set_id!=spawn.set_id||n.revision!=spawn.revision||n.area!=ctx.character().area()||n.controller!=ctx.network_controller().unwrap_or(255)||n.local!=u8::from(ctx.locally_owned()){return false}
 let rule=Rule{quest:l.quest,owner:n.owner,owner_generation:generation,event:key.0,window,row,group:n.group};
 if !(bus.bind)(&rule,id){return false}
 if !describe(n.owner,id).is_some_and(|s|s.registered==1&&s.serial==n.serial&&(ctx.locally_owned()||s.targets==1)){return false}
 STATES.with(|m|{let s=m.entry(n.owner).or_default();s.bound.insert(id,rule);
 // Observation capacity is not a hit gate. Prefer the current pending rule.
 if s.observation.len()>=256{if let Some(k)=s.observation.keys().next().copied(){s.observation.remove(&k);}}
 s.observation.insert((rule.event,rule.window),rule);
 });
 if ctx.locally_owned(){if let Some(a)=uplink().filter(|a|(a.ready)()){
    if (a.track)(&rule,id,remote_report){STATES.with(|m|{m.entry(n.owner).or_default().tracked.insert((rule.event,rule.window),rule);});}
    else{forge::log::prelude::info!("23605 R51 HRU1 track unavailable for actual native event={:?} window={}",rule.event,rule.window);}
 }}
 true
}
pub(super) fn native_uncertain_or_committed(ctx:&MonsterContext,id:u32)->bool{
 describe(ctx.actor_address(),id).is_none_or(|n|n.registered!=0)
}
pub(super) fn exit_scope(ctx:&MonsterContext){
 let owner=ctx.actor_address();
 close_all(owner);
 let ids=STATES.with(|m|m.get(&owner).map(|s|s.bound.keys().copied().collect::<alloc::vec::Vec<_>>()).unwrap_or_default());
 for id in ids{retire(ctx,id);}
 STATES.with(|m|{m.remove(&owner);});
}
pub fn retire(ctx:&MonsterContext,id:u32){
 ctx.cancel_world_attack(id);crate::hde_events::cancelled(ctx,id);if let Some(bus)=api(){(bus.unbind)(ctx.actor_address(),id);}
 STATES.with(|m|{if let Some(s)=m.get_mut(&ctx.actor_address()){s.bound.remove(&id);}});
}
pub fn admit_native(ctx:&MonsterContext,id:u32,key:Option<SourceKey>,window:u32,row:u16)->bool{
 if key.is_none(){return ctx.locally_owned()&&!multiplayer()}
 let key=key.unwrap();if ((key.0[2]>>8)&255)!=u32::from(ctx.network_controller().unwrap_or(255)){return false}if !ctx.locally_owned()&&local_continuity(ctx,key).is_none(){return false}
 if ctx.locally_owned()&&!multiplayer()&&(api().is_none()||life(ctx).is_none()){return true}
 bind(ctx,id,key,window,row)
}
pub fn attached(ctx:&mut MonsterContext,row:u16,elapsed:f32,key:Option<SourceKey>,window:u32)->Option<u32>{
 if !ctx.locally_owned()&&key.and_then(|k|local_continuity(ctx,k)).is_none(){return None}
 let id=ctx.spawn_attached_attack_with_handle(row,elapsed)?;
 if admit_native(ctx,id,key,window,row){
  if ctx.locally_owned(){if let Some(key)=key{STATES.with(|m|{let s=m.entry(ctx.actor_address()).or_default();if s.tracked.contains_key(&(key.0,window)){s.attached.insert((key.0,window));}});}}Some(id)
 }else{retire(ctx,id);None}
}
pub fn pending_world(ctx:&MonsterContext,row:u16,pitch:u16,elapsed:f32,key:Option<SourceKey>){
 let Some(key)=key else{return};let Some(l)=eligible_origin(ctx,key)else{return};
 if !elapsed.is_finite()||!(0. ..=8.).contains(&elapsed){return}
 STATES.with(|m|{let s=m.entry(ctx.actor_address()).or_default();if !s.attempted.contains_key(&key)&&s.pending.len()<64{s.pending.entry(key).or_insert(Candidate{life:l,row,pitch,elapsed,wait:0.});}});
}
pub fn host_sample(ctx:&MonsterContext,key:SourceKey,row:u16,id:u32)->Option<(u16,[f32;3],f32)>{
 let n=describe(ctx.actor_address(),id)?;
 if n.registered!=1||n.row!=row||!STATES.with(|m|m.get(&n.owner).and_then(|s|s.bound.get(&id)).is_some_and(|r|r.event==key.0&&r.row==row)){return None}
 let m=motion(ctx,id,None)?;let left=m.delay.max(0.)+m.duration;
 (left.is_finite()&&left>0.).then_some((n.serial,m.position,left))
}
pub fn remote_tick(ctx:&mut MonsterContext,records:&[(Record,f32,f32)]){
 if ctx.locally_owned()||!crate::battle_visible(ctx){return}
 let Some(l)=life(ctx)else{return};let who=ctx.actor_address();
 let existing=STATES.with(|m|core::mem::take(&mut m.entry(who).or_default().replicas));
 let mut keep=BTreeMap::new();
 for (key,rep) in existing{
  let r=records.iter().find(|(r,left,fresh)|r.source==Some(key)&&r.identity==rep.record.identity&&r.native_serial.is_some()&&r.native_left>*fresh&&*left>0.&&*fresh<=8.);
  if let Some((r,left,_))=r.filter(|_|rep.life==l){
    if motion(ctx,rep.id,(r.position!=rep.record.position).then_some(r.position)).is_some(){keep.insert(key,Replica{record:*r,left:*left,..rep});continue}
  }
  retire(ctx,rep.id);
 }
 STATES.with(|m|m.entry(who).or_default().replicas=keep);
 for (r,left,fresh) in records{
  let Some(key)=r.source.filter(|_|r.native_serial.is_some()&&r.native_left>*fresh&&*left>0.&&*fresh<=8.)else{continue};
  let candidate=STATES.with(|m|{let s=m.entry(who).or_default();if s.attempted.contains_key(&key){return None}s.pending.get(&key).copied()});
  let Some(c)=candidate.filter(|c|c.life==l&&c.row==r.row&&c.wait<=8.&&c.pitch==r.angles[0])else{continue};
  let age=if r.ground{let total=if key.0[1]&255==6{120.}else{300.};total-*left}else{r.aux+*fresh};
  if !age.is_finite()||!(0. ..=8.).contains(&age)||age+4.<c.elapsed+c.wait{continue}
  let a=WorldAttack{row:r.row,yaw:r.angles[1],position:r.position,scale:1.,delay:0.,elapsed:age,damage_flags:0};
  let Some(id)=ctx.spawn_world_attack_with_pitch(&a,r.angles[0])else{continue};
  if !bind(ctx,id,key,0,r.row){
    if native_uncertain_or_committed(ctx,id){STATES.with(|m|{let s=m.entry(who).or_default();s.pending.remove(&key);s.attempted.insert(key,());});}
    retire(ctx,id);continue
  }
  STATES.with(|m|{let s=m.entry(who).or_default();s.pending.remove(&key);s.attempted.insert(key,());});
  if motion(ctx,id,None).is_none(){retire(ctx,id);continue}
  STATES.with(|m|{m.entry(who).or_default().replicas.insert(key,Replica{id,record:*r,life:l,left:*left});});
  forge::log::prelude::info!("23605 R49 real HLR1 local replica event={:?} row={} age={age} id={id}",key,r.row);
 }
}

fn base_key(mut key:SourceKey)->SourceKey{key.0[1]&=!255;key}
pub(super) fn remember_origin(ctx:&MonsterContext,key:Option<SourceKey>){
 let Some(k)=key else{return};let Some(l)=local_continuity(ctx,k)else{return};
 STATES.with(|m|{let s=m.entry(ctx.actor_address()).or_default();let k=base_key(k);s.origin_order=s.origin_order.wrapping_add(1);if s.origins.len()>=128&&!s.origins.contains_key(&k){if let Some(old)=s.origins.iter().min_by_key(|(_,(_,o))|*o).map(|(k,_)|*k){s.origins.remove(&old);}}s.origins.insert(k,(l,s.origin_order));});
}
pub(super) fn eligible_origin(ctx:&MonsterContext,key:SourceKey)->Option<Life>{
 if let Some(l)=local_continuity(ctx,key){return Some(l)}
 let l=life(ctx)?;if !crate::battle_visible(ctx){return None}
 STATES.with(|m|{let s=m.get(&ctx.actor_address())?;(s.authority==ctx.network_controller().map(|c|(c,ctx.locally_owned()))&&s.origins.get(&base_key(key)).is_some_and(|(old,_)|*old==l)).then_some(l)})
}
pub(super) fn native_world(ctx:&MonsterContext,id:u32,key:SourceKey,window:u32,row:u16)->Option<(u16,u16,Motion)>{
 let n=describe(ctx.actor_address(),id)?;
 if n.registered!=1||n.row!=row||!STATES.with(|m|m.get(&n.owner).and_then(|s|s.bound.get(&id)).is_some_and(|r|r.event==key.0&&r.row==row&&r.window==window)){return None}
 Some((n.serial,n.group,motion(ctx,id,None)?))
}
