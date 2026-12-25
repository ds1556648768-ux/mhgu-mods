//! Content consumer of shared FWS1/WSB1/WSA1/WLC1. No damage hooks or fake receipts.
#![allow(dead_code)]
use alloc::collections::BTreeMap;
use mhgu_sdk::{service,hunter::party::Roster,monster::context::MonsterContext,sync::Shared};
use crate::fhr::Life;
pub const WORLD_PENDING_NAME:&core::ffi::CStr=c"mhgu::WorldHunterPendingV1";
pub const WORLD_PENDING_MAGIC:u32=u32::from_le_bytes(*b"WHP1");
pub const WORLD_OUTCOME:&core::ffi::CStr=c"dongshu::FrontierWorldSettlementV1";
pub const WORLD_OUTCOME_MAGIC:u32=u32::from_le_bytes(*b"FWS1");
pub const WORLD_DAMAGE:u8=1;
pub const WORLD_GUARD:u8=2;
pub const WORLD_EVADE:u8=3;
pub const WORLD_NON_DAMAGE:u8=4;
pub const WORLD_REJECTED:u8=5;
#[repr(C)]
#[derive(Clone,Copy,Default,PartialEq,Eq)]
pub struct WorldTicket {
    pub life:Life,
    pub owner:u32,pub owner_epoch:u32,
    pub class:u8,pub source:u8,pub pending_slot:u8,pub area:u8,
    pub serial:u16,pub source_family:u16,pub source_row:u16,pub hts_group:u16,
    pub shell:u64,pub attack_epoch:u64,pub pending_epoch:u64,
}
#[repr(C)]
#[derive(Clone,Copy,Default)]
pub struct WorldResult {
    pub ticket:WorldTicket,
    pub outcome:u8,
    // Positive only when the engine really accepted a non-damaging effect.
    // No damage, zero power, invulnerability or a miss does not prove it.
    pub non_damage_reason:u16,
}
#[repr(C)]
pub struct WorldPendingProvider {
    pub capture:extern "C" fn(&Life,u8,u16,&mut WorldTicket)->bool,
    pub conclude:extern "C" fn(&WorldTicket,u32,&mut WorldResult)->bool,
}
#[repr(C)]
#[derive(Clone,Copy,Default,PartialEq,Eq)]
pub struct WorldSourceRule {
    pub quest:u32,pub owner:u32,pub owner_epoch:u32,
    pub family:u16,pub row:u16,pub hts_group:u16,
    pub non_damage_reason:u16,
    // Zero = receipt only. ELZF is the separately proven em166 rule.
    pub effect:u32,pub mask:u32,pub source_parameter:u32,
}
#[repr(C)]
#[derive(Clone,Copy)]
pub struct WorldReceipt {
    pub result:WorldResult,
    pub hp_before:i16,pub hp_after:i16,
    pub native_result:u32,
}
pub type WorldObserve=extern "C" fn(&WorldReceipt);
#[repr(C)]
pub struct WorldSettlementApi {
    pub bind:extern "C" fn(&WorldSourceRule,Option<WorldObserve>)->bool,
}
pub fn world_settlement()->Option<&'static WorldSettlementApi>{
    unsafe{service::find_on_game_thread(WORLD_OUTCOME,WORLD_OUTCOME_MAGIC)}
}

/// Bind an actual live monster-owned MWS1 handle to a previously registered FWS1 rule.
/// The native slot's class, owner, area, serial and HTS group are independently verified.
pub const WORLD_SHELL_BIND:&core::ffi::CStr=c"dongshu::FrontierWorldShellBindingV1";
pub const WORLD_SHELL_MAGIC:u32=u32::from_le_bytes(*b"WSB1");
#[repr(C)]pub struct WorldShellBindingApi {pub bind:extern "C" fn(&WorldSourceRule,u32)->bool,pub unbind:extern "C" fn(u32,u32)}
pub fn world_shell_binding()->Option<&'static WorldShellBindingApi>{unsafe{service::find_on_game_thread(WORLD_SHELL_BIND,WORLD_SHELL_MAGIC)}}

/// Synchronous optional FWS1 action evidence, not a request or proof of a later clip start.
#[repr(C)]#[derive(Clone,Copy,Default)]pub struct WorldAction {pub group:u16,pub slot:u16,pub motion:u16,pub phase:u8,pub waiting:u8}
#[repr(C)]#[derive(Clone,Copy,Default)]pub struct WorldActionReceipt {pub ticket:WorldTicket,pub before:WorldAction,pub after:WorldAction,pub recoil_count:u32,pub recoil_kind:u32,pub recoil_yaw:u32,pub recoil_result:u32,pub incoming_yaw:u16,pub hunter_yaw:u16,pub airborne:u32}
pub const WORLD_ACTION_NAME:&core::ffi::CStr=c"dongshu::FrontierWorldActionReceiptV1";
pub const WORLD_ACTION_MAGIC:u32=u32::from_le_bytes(*b"WSA1");
#[repr(C)]pub struct WorldActionApi {pub view:extern "C" fn(&WorldTicket,&mut WorldActionReceipt)->bool}
pub fn world_action_receipt()->Option<&'static WorldActionApi>{unsafe{service::find_on_game_thread(WORLD_ACTION_NAME,WORLD_ACTION_MAGIC)}}

/// Read only the single authoritative FHL1 managed hunter. This does not
/// begin or respawn a life and is intentionally absent until the quest host does.
pub const WORLD_LIFE_NAME:&core::ffi::CStr=c"dongshu::FrontierWorldLifeV1";
pub const WORLD_LIFE_MAGIC:u32=u32::from_le_bytes(*b"WLC1");
#[repr(C)]pub struct WorldLifeApi {pub current:extern "C" fn(u32)->Life}
pub fn world_life()->Option<&'static WorldLifeApi>{unsafe{service::find_on_game_thread(WORLD_LIFE_NAME,WORLD_LIFE_MAGIC)}}

/// Opt one real custom quest number into shared FHL1 host; no monster-specific
/// begin/born/end calls. Unknown or loading scenes preserve current life.
pub const WORLD_LIFECYCLE_NAME:&core::ffi::CStr=c"dongshu::FrontierWorldLifecycleV1";
pub const WORLD_LIFECYCLE_MAGIC:u32=u32::from_le_bytes(*b"WLM1");
#[repr(C)]pub struct WorldLifecycleApi {pub register:extern "C" fn(u32)->bool,pub observe:extern "C" fn()}
pub fn world_lifecycle_host()->Option<&'static WorldLifecycleApi>{unsafe{service::find_on_game_thread(WORLD_LIFECYCLE_NAME,WORLD_LIFECYCLE_MAGIC)}}


// Verified current quest.json registration: GU 11023605, not source 23605.
const QUEST_NUMBER:u32=11023605;
static QUEST_REGISTERED:core::sync::atomic::AtomicBool=core::sync::atomic::AtomicBool::new(false);
pub fn opt_in_quest(){
 use core::sync::atomic::Ordering::Relaxed;
 if QUEST_REGISTERED.load(Relaxed){return;}
 if let Some(api)=world_lifecycle_host(){
  if (api.register)(QUEST_NUMBER){
   QUEST_REGISTERED.store(true,Relaxed);
   (api.observe)();
   forge::log::prelude::info!("23605 WLM1 registered GU quest={QUEST_NUMBER}");
  }
 }
}

// Generated from R34 attack bindings and actual packed HDE.
fn source_row(hde:u16,group:u16)->Option<u16>{
 let (source,actual_group)=match hde{
  x if x==crate::port::ATTACK_SHELL_8.0=>(8,27),
  x if x==crate::port::ATTACK_WAVE_44.0=>(44,33),
  x if x==crate::port::ATTACK_WAVE_45.0=>(45,34),
  x if x==crate::port::ATTACK_WAVE_46.0=>(46,35),
  x if x==crate::port::ATTACK_SHELL_10.0=>(10,39),
  x if x==crate::port::ATTACK_SHELL_19.0=>(19,42),
  x if x==crate::port::ATTACK_SHELL_106.0=>(106,43),
  _=>return None,
 };
 (actual_group==group).then_some(source)
}

#[derive(Default)]
struct Owner{epoch:u32,bound:BTreeMap<u32,(u32,u16,u16)>}
static OWNERS:Shared<BTreeMap<u32,Owner>>=Shared::new(BTreeMap::new());
static NEXT:Shared<u32>=Shared::new(0);
pub fn born(owner:u32){
 let Some(epoch)=NEXT.with(|v|{*v=v.checked_add(1)?;Some(*v)})else{return};
 OWNERS.with(|v|{v.insert(owner,Owner{epoch,bound:BTreeMap::new()});});
}
pub fn owner_epoch(owner:u32)->Option<u32>{OWNERS.with(|v|v.get(&owner).map(|o|o.epoch))}
pub fn retire(owner:u32)->bool{
 if let Some(old)=OWNERS.with(|v|v.remove(&owner)){
  if let Some(bus)=world_shell_binding(){for id in old.bound.keys(){(bus.unbind)(owner,*id);}}
  return true;
 }
 false
}
pub fn unbind(owner:u32,id:u32){
 if OWNERS.with(|s|s.get_mut(&owner).is_some_and(|o|o.bound.remove(&id).is_some())){
  if let Some(bus)=world_shell_binding(){(bus.unbind)(owner,id);}
 }
}
// Actual WCP1 descriptor and existing WLR1 prehit subscriber.
// Local-only admission still leaves real vanilla geometry/HP/guard settlement.
#[repr(C)]#[derive(Clone,Copy,Default)]
struct NativeShell{owner:u32,id:u32,shell:u32,group:u16,serial:u16,area:u8}
#[repr(C)]struct NativeShellApi{_listen:usize,describe:extern "C" fn(u32,u32,&mut NativeShell)->bool}
#[repr(C)]struct LocalReceiver{ready:extern "C" fn()->bool,bind:extern "C" fn(&WorldSourceRule,u32,u16)->bool}
fn class2_native(owner:u32,id:u32)->Option<NativeShell>{
 let n=unsafe{service::find_on_game_thread::<NativeShellApi>(c"mhgu::WorldContactCommitV1",u32::from_le_bytes(*b"WCP1"))}?;
 let mut s=NativeShell::default();(n.describe)(owner,id,&mut s).then_some(s)
}
fn local_receiver()->Option<&'static LocalReceiver>{unsafe{service::find_on_game_thread(c"dongshu::FrontierWorldLocalReceiverV1",u32::from_le_bytes(*b"WLR1"))}}
pub fn observe_shell(ctx:&MonsterContext<'_>,id:u32,hde:u16,group:u16)->bool{
 let owner=ctx.actor_address();
 // No evidence that unmapped class2 HDEs are one of the source rows below.
 // Preserve authoritative old owner execution; never open an unbound replica.
 let Some(row)=source_row(hde,group)else{return ctx.locally_owned()};
 let Some((bus,bind,life_bus))=world_settlement().zip(world_shell_binding()).zip(world_life()).map(|((a,b),c)|(a,b,c))else{return ctx.locally_owned()&&!crate::hde_local::multiplayer()};
 let Some(roster)=(unsafe{Roster::current()})else{return false};
 let Some(life)=roster.iter().filter(|m|m.role==mhgu_sdk::hunter::party::Role::Player&&m.generation!=0&&m.current()).find_map(|m|{
  let h=unsafe{m.hunter()}.filter(|h|h.is_quest()&&unsafe{h.is_alive()}&&(ctx.locally_owned()||h.area()==ctx.character().area()))?;
  let l=(life_bus.current)(h.actor_address());(l.quest!=0&&l.actor!=0&&l.hunter==m.actor).then_some(l)
 })else{return ctx.locally_owned()&&!crate::hde_local::multiplayer()};
 let Some((epoch,previous))=OWNERS.with(|s|s.get(&owner).map(|o|(o.epoch,o.bound.get(&id).copied())))else{return false};
 let rule=WorldSourceRule{quest:life.quest,owner,owner_epoch:epoch,family:100,row,hts_group:group,non_damage_reason:0,effect:0,mask:0,source_parameter:0};
 let Some(n)=class2_native(owner,id).filter(|n|n.owner==owner&&n.id==id&&n.group==group&&n.serial!=u16::MAX&&n.shell!=0&&n.area==ctx.character().area())else{return ctx.locally_owned()&&!crate::hde_local::multiplayer()};
 if previous!=Some((life.quest,row,group)){
  if previous.is_some(){return false}
  if !(bus.bind)(&rule,Some(report))||!(bind.bind)(&rule,id){return false}
  OWNERS.with(|s|if let Some(o)=s.get_mut(&owner).filter(|o|o.epoch==epoch){o.bound.insert(id,(life.quest,row,group));});
  forge::log::prelude::info!("23605 R50 WSB1 real shell owner={owner:x} handle={id} row={row} hts={group} serial={}",n.serial);
 }
 if !ctx.locally_owned(){
  // The seven mapped sources carry ordinary real damage, not one of the
  // WNR1-proved zero-loss high roar/heavy tremor reasons. Do not relabel.
  if !local_receiver().is_some_and(|a|(a.ready)()&&(a.bind)(&rule,id,n.serial)){return false}
 }
 true
}
const _:()=assert!(core::mem::size_of::<NativeShell>()==20);
extern "C" fn report(r:&WorldReceipt){
 let t=r.result.ticket;
 if t.class!=2||t.source!=2||t.source_family!=100||
    !OWNERS.with(|s|s.get(&t.owner).is_some_and(|o|o.epoch==t.owner_epoch)){return}
 // The shared producer already validates native pending identity, serial and
 // settlement. Observe only and log actual result; do not modify any hit.
 if !matches!(r.result.outcome,WORLD_DAMAGE|WORLD_GUARD){return}
 let mut action=WorldActionReceipt::default();
 let action_ok=world_action_receipt().is_some_and(|a|(a.view)(&t,&mut action)&&action.ticket==t);
 if action_ok{crate::hunter_reaction::world_heavy(r,&action);}
 forge::log::prelude::info!("23605 R40 WSB1 real outcome owner={:x} row={} hts={} serial={} pending={} outcome={} hp={}->{} result={} action_receipt={} before={}:{} after={}:{} recoil={} airborne={}",
  t.owner,t.source_row,t.hts_group,t.serial,t.pending_epoch,r.result.outcome,r.hp_before,r.hp_after,r.native_result,action_ok,
  action.before.group,action.before.slot,action.after.group,action.after.slot,action.recoil_kind,action.airborne);
}

const _:()={
 assert!(core::mem::size_of::<Life>()==12);
 assert!(core::mem::size_of::<WorldTicket>()==56);
 assert!(core::mem::size_of::<WorldSourceRule>()==32);
 assert!(core::mem::size_of::<WorldResult>()==64);
 assert!(core::mem::size_of::<WorldReceipt>()==72);
 assert!(core::mem::size_of::<WorldActionReceipt>()==96);
 assert!(core::mem::size_of::<WorldShellBindingApi>()==8);
 assert!(core::mem::size_of::<WorldLifecycleApi>()==8);
};
