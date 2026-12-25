//! R44 off-by-default private scene lease. Takes only the settled, known,
//! development map-71 deck-to-volcano request. No stock state/Ready or
//! network flags are written. Only the retained actor follows the settled hunter.
use core::sync::atomic::{AtomicBool,Ordering};
use mhgu_sdk::{monster::context::MonsterContext,service::on_game_thread,sync::Shared};
use crate::{native,rd,runtime::entry,SESSION_MAGIC};

const DECK:u8=crate::stage_transition::ROUTE.from;
const FINAL:u8=crate::stage_transition::ROUTE.to;
const PRIVATE_MAP:u8=71;
const CARRIER:u8=2;
// Sidecar version for the authenticated 23585d0 source receipt. Not a GU quest ID.
pub(crate) const SOURCE_END:u32=0x23585d03;
#[derive(Clone,Copy,Default,PartialEq,Eq)]
struct Lease{
 actor:u32,epoch:u32,actor_lease:u32,quest:u32,desc:u32,stage:u32,system:u32,
 roster:u32,hunter:u32,slot:u8,kind:u16,set_id:u16,revision:u8,
 phase:u8, // 1 armed; 2 consumed by sweep; 3 completed; 4 cancelled; 5 reserved in request
 in_scan:bool, // dynamic exception active ONLY inside stock sEnemy sweep
}
const EMPTY:Lease=Lease {
 actor:0,epoch:0,actor_lease:0,quest:0,desc:0,stage:0,system:0,roster:0,hunter:0,
 slot:0,kind:0,set_id:0,revision:0,phase:0,in_scan:false,
};
static STATE:Shared<Lease>=Shared::new(EMPTY);
static INSTALLED:AtomicBool=AtomicBool::new(false);
fn state()->Lease{STATE.with(|s|*s)}
fn replace(v:Lease){STATE.with(|s|*s=v)}
fn singleton(off:u32)->u32{unsafe{rd::<u32>(entry(off))}}
fn read<T:Copy>(x:u32)->T{unsafe{rd::<T>(x)}}
fn scope(actor:u32)->Option<Lease>{
 let (epoch,actor_lease,quest,desc,kind,set_id,revision)=native::transfer_identity(actor)?;
 let stage=singleton(0x18977a0);let system=singleton(0x188ca48);
 let roster=singleton(0x1851fe0);let hunters=singleton(0x1885b58);
 if stage==0||system==0||roster==0||hunters==0||read::<u8>(desc+16)!=PRIVATE_MAP||
    read::<u8>(system+0x48)!=CARRIER{return None}
 let hunter=native::local_quest_hunter()?;
 let ctx=unsafe{MonsterContext::from_raw(actor)}?;
 let id=ctx.spawn();
 if id.kind!=kind||id.set_id!=set_id||id.revision!=revision||!ctx.locally_owned()||ctx.health().0==0{return None}
 let slot=ctx.roster_slot()? as u8;
 Some(Lease{actor,epoch,actor_lease,quest,desc,stage,system,roster,hunter,slot,kind,set_id,revision,..EMPTY})
}
fn still_owns(s:Lease)->bool{
 s.phase!=0&&scope(s.actor).is_some_and(|x|Lease{phase:s.phase,in_scan:s.in_scan,..x}==s)
}
fn areas(s:Lease)->[u8;3]{read(s.system+0x49)}
// A settled GU scene can retain its own id in the destination byte.
 // A different destination or any pending transfer bit still owns the route.
pub(super) fn settled(system:u32,stage:u32,room:u8)->bool{
 let [here,next]=read::<[u8;2]>(system+0x49);
 here==room&&(next==room||next==255)&&read::<u32>(stage+0x1a4)&0xe==0
}
fn actor_area(s:Lease)->u8{read(s.actor+0x1054)}
fn hunter_area(s:Lease)->u8{read(s.hunter+0x1054)}
fn usable_outgoing(s:Lease)->bool{
 still_owns(s)&&areas(s)[..2]==[DECK,FINAL]&&read::<u32>(s.stage+0x1a4)&0xe==2&&
 actor_area(s)==DECK&&hunter_area(s)==DECK&&read::<u32>(s.stage+0x390)!=0
}
fn native_motion_ended(actor:u32)->bool{
 unsafe{MonsterContext::from_raw(actor)}.is_some_and(|c|
    c.character().packed_motion()==crate::stage_transition::ROUTE.terminal&&c.character().motion_ended())
}
fn install()->bool{
 if INSTALLED.load(Ordering::Acquire){return true}
 let base=entry(0);
 #[cfg(not(feature="formal-original-deck"))]
 if read::<[u32;2]>(base+0x60560)!=[0xe92d4bf0,0xe1a04000]||
    read::<[u32;2]>(base+0x7ff44)!=[0xe92d4010,0xe1a04000]{return false}
 if !INSTALLED.swap(true,Ordering::AcqRel){
  forge::install_hook!(base,retire_area);
  forge::install_hook!(base,retire_eligible);
 }
 true
}
/// Called by a private transition adapter after stock accepted the exact
/// source request. The adapter still owns data readiness and installation
/// policy. This conserves one actor; it never requests a transfer itself.
#[unsafe(no_mangle)]
pub extern "C" fn shantien_final_retain_arm(abi:u32,actor:u32,source:u32)->u32{
 if !on_game_thread()||abi!=SESSION_MAGIC||source!=SOURCE_END||state().phase!=0{return 0}
 let Some(mut l)=scope(actor) else{return 0};
 l.phase=1;
 if !usable_outgoing(l)||!native_motion_ended(actor)||!install(){return 0}
 replace(l);1
}
#[forge::hook(offset=0x60560)]
unsafe fn retire_area(manager:u32){
 let mut l=state();
 let permit=on_game_thread()&&matches!(l.phase,1|5)&&manager==l.roster&&usable_outgoing(l);
 if permit{l.in_scan=true;replace(l);}
 original!(manager);
 if permit {STATE.with(|s|s.in_scan=false);}
}
#[forge::hook(offset=0x7ff44)]
unsafe fn retire_eligible(actor:u32)->u32{
 let mut l=state();
 if actor==l.actor&&matches!(l.phase,1|5)&&l.in_scan&&on_game_thread()&&usable_outgoing(l){
  l.phase=2;l.in_scan=false;replace(l);
  forge::log::prelude::info!("T156 R48 retained actor={} lease={}",actor,l.actor_lease);
  return 1
 }
 original!(actor)
}
/// Scope cleanup happens only on the game thread, never calls stock dtor,
/// and preserves the native actor and items on cancellation before commit.
pub(crate) fn reset_for(actor:u32){
 let l=state();
 if l.phase!=0&&(actor==0||l.actor==actor){replace(EMPTY);}
}
/// GU stock state owns readiness. Gate the old deck callback during the
/// asynchronous handoff; only acknowledge final after both actors have
/// actually been placed and GU cleared pending. Keep a consumed tombstone
/// until definition destruction so no late receipt can resurrect the lease.
pub(crate) fn hold_deck_logic(actor:u32)->bool{
 let l=state();
 if l.phase==0||l.actor!=actor{return false}
 if matches!(l.phase,4|5){return false}
 if !still_owns(l){replace(Lease{phase:4,in_scan:false,..l});return false}
 let [area,next,prev]=areas(l);
 if l.phase==3{return area==FINAL&&actor_area(l)==FINAL;}
 if area==DECK&&next==FINAL{return true}
 if l.phase==2&&area==FINAL {
  // The scene can clear its pending fields before both actors publish
  // their new room. Keep the same retained lease; never place either actor.
  let rooms=(actor_area(l),hunter_area(l));
  let ready=read::<u32>(l.stage+0x1a4);
  if rooms==(FINAL,FINAL)&&settled(l.system,l.stage,FINAL) {
    replace(Lease{phase:3,..l});return true
  }
  if (next,prev)==(FINAL,DECK){return true}
  if matches!(next,FINAL|255)&&matches!(prev,DECK|255)&&matches!(ready&0xe,0|2)&&
     matches!(rooms,(DECK|FINAL,DECK|FINAL)){return true}
 }
 forge::log::prelude::info!("T156 R48 transfer cancelled phase={} areas={:?} rooms={}/{}",l.phase,areas(l),actor_area(l),hunter_area(l));
 replace(Lease{phase:4,in_scan:false,..l});false
}
#[unsafe(no_mangle)]
pub extern "C" fn shantien_final_retain_status(abi:u32,actor:u32)->u32{
 if !on_game_thread()||abi!=SESSION_MAGIC||actor!=state().actor{return 0}
 let _=hold_deck_logic(actor);u32::from(state().phase)
}
#[unsafe(no_mangle)]
pub extern "C" fn shantien_final_retain_cancel(abi:u32,actor:u32)->u32{
 if !on_game_thread()||abi!=SESSION_MAGIC||actor==0{return 0}
 let l=state();
 if l.actor!=actor||l.phase==0||l.phase>=3||l.in_scan{return 0}
 replace(Lease{phase:4,in_scan:false,..l});1
}

// The enemy sweep keeps the instance alive but does not assign its new
// room. A deck actor can stop ticking while the hunter changes areas.
#[cfg(feature="formal-original-deck")]
pub(super) fn settle_volcano(){
 let l=state();
 if l.phase!=2||l.in_scan||!on_game_thread()||singleton(0x1851fe0)!=l.roster||
    singleton(0x188ca48)!=l.system||singleton(0x18977a0)!=l.stage||
    !settled(l.system,l.stage,FINAL)||
    !crate::formal_deck::actual_hunt(Some(FINAL)){return}
 let lookup:extern "C" fn(u32,u32)->u32=unsafe{core::mem::transmute(entry(0x5ceb4))};
 if lookup(l.roster,l.slot.into())!=l.actor||!still_owns(l)||hunter_area(l)!=FINAL||
    !crate::private_host::exact_armed(l.quest,l.desc){return}
 if actor_area(l)==DECK{
   let set_area:extern "C" fn(u32,u32)=unsafe{core::mem::transmute(entry(0x6bbf4))};
   set_area(l.actor,FINAL.into());
 }
 if actor_area(l)==FINAL{
   replace(Lease{phase:3,..l});
   forge::log::prelude::info!("T156 R48 settled actor={} lease={}",l.actor,l.actor_lease);
 }
}

/// Borrow the already owned native transition, never acquire or modify it.
#[derive(Clone,Copy,PartialEq,Eq)]
pub(crate) struct AuditScope {
 pub actor:u32,pub epoch:u32,pub lease:u32,pub stage:u32,pub system:u32,pub hunter:u32,pub phase:u8,
}
impl AuditScope {
 pub fn same_session(self, other:Self)->bool {
  Self{phase:other.phase,..self}==other
 }
}
pub(crate) fn owned_audit_scope(actor:u32)->Option<AuditScope>{
 let s=state();
 (actor==s.actor && s.phase!=4 && still_owns(s)).then_some(AuditScope {
   actor:s.actor,epoch:s.epoch,lease:s.actor_lease,stage:s.stage,system:s.system,hunter:s.hunter,phase:s.phase,
 })
}

/// Borrow the exact private source scope while still on deck. Destination
/// must be pre-registered by the real map loader. A normal door is not a
/// source collapse event. A missing event carrier therefore stays dormant.
pub(super) fn original_route(actor:u32)->Option<AuditScope>{
 let l=scope(actor)?;
 if !crate::private_host::exact_armed(l.quest,l.desc)||
     !crate::private_host::final_files_present()||
     state().phase!=0||!settled(l.system,l.stage,DECK)||
     actor_area(l)!=DECK||hunter_area(l)!=DECK {return None}
 let deck=read::<u32>(l.stage+0x38c);
 let final_area=read::<u32>(l.stage+0x390);
 if deck==0||final_area==0{return None}
 // 50005C locates typed native tuples, never an authored coordinate proxy.
 // No team STU1 scripted route acknowledgement exists on the present
 // candidate, and an ordinary move list cannot prove event ownership.
 if read::<u32>(final_area+0xcc)==0{return None}
 if !crate::crash_route::prepared(deck,final_area){return None}
 Some(AuditScope{actor:l.actor,epoch:l.epoch,lease:l.actor_lease,stage:l.stage,
                 system:l.system,hunter:l.hunter,phase:0})
}

pub(super) fn trace_route(actor:u32){
 let Some(l)=scope(actor)else{forge::log::prelude::info!("T156 R48 route scope missing");return};
 let deck=read::<u32>(l.stage+0x38c);
 let dest=read::<u32>(l.stage+0x390);
 let vt=|p|if p==0{0}else{read::<u32>(p).wrapping_sub(entry(0))};
 forge::log::prelude::info!("T156 R48 route waiting areas={:?} flags={} rooms={}/{} sis={:x}/{:x} phase={}",
    areas(l),read::<u32>(l.stage+0x1a4),actor_area(l),hunter_area(l),vt(deck),vt(dest),state().phase);
}
#[cfg(feature="formal-original-deck")]
pub(super) fn adopt_settled_arrival(ctx:&MonsterContext<'_>,lease:u32,a:crate::collapse_network::Arrival)->bool{
 if state().phase!=0||!crate::collapse_network::matches_arrival(ctx,a,Some(lease)){return false}
 let Some(mut l)=scope(ctx.actor_address())else{return false};
 if l.actor_lease!=lease||!settled(l.system,l.stage,FINAL)||actor_area(l)!=FINAL||hunter_area(l)!=FINAL{return false}
 // The native actor and local player have ALREADY arrived. No set_area,
 // no retention exception, no synthetic stock transition or Transfer receipt.
 l.phase=3;replace(l);true
}
#[cfg(feature="formal-original-deck")]
pub(super) fn adopt_settled_final(ctx:&MonsterContext<'_>,lease:u32,r:crate::volcano_checkpoint::Resume)->bool{
 if state().phase!=0||!crate::volcano_checkpoint::native_matches(ctx,r){return false}
 let Some(mut l)=scope(ctx.actor_address())else{return false};
 if l.actor_lease!=lease||!settled(l.system,l.stage,FINAL)||actor_area(l)!=FINAL||hunter_area(l)!=FINAL{return false}
 l.phase=3;replace(l);true
}
pub(super) enum Request { NotSubmitted, Accepted, RetainFailed }
/// Submit only after real native motion-ended state; original GU validates
/// the authenticated transient SIS again before enqueuing the scene.
pub(super) fn request_original(id:AuditScope)->Request{
 let Some(before)=original_route(id.actor)else{return Request::NotSubmitted};
 if before!=id||!native_motion_ended(id.actor)||
     (!cfg!(feature="formal-original-deck")&&read::<[u32;2]>(entry(0x50005c))!=[0xe92d4ff0,0xe28db01c])||!install(){return Request::NotSubmitted}
 let request:extern "C" fn(u32)->u32=unsafe{core::mem::transmute(entry(0x50005c))};
 let Some(outgoing)=scope(id.actor) else{return Request::NotSubmitted};
 // Reserve actor identity before the stock call. The hook still requires
 // native pending destination and the real scoped sweep before it can act.
 replace(Lease{phase:5,..outgoing});
 let sent=crate::crash_route::submit(id,request);
 let after=state();
 if !sent&&after.phase==5&&!usable_outgoing(after){
    // A zero return alone is insufficient after entering stock code.
    // Retry only if the same native stage is still positively settled
    // on deck, with both participants and no outgoing request.
    if still_owns(after)&&settled(after.system,after.stage,DECK)&&
       actor_area(after)==DECK&&hunter_area(after)==DECK{
       replace(EMPTY);return Request::NotSubmitted
    }
    replace(Lease{phase:4,..after});return Request::RetainFailed
 }
 if after.phase==5&&usable_outgoing(after){
    replace(Lease{phase:1,..after});
 }else if !matches!(after.phase,2|3){
    if after.phase==5{replace(Lease{phase:4,..after});}
    return Request::RetainFailed
 }
 let _=crate::gpu_audit::shantien_final_audit_arm(SESSION_MAGIC,id.actor);
 Request::Accepted
}
