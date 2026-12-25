//! Existing GU deck scheduler. Never constructs/starts a scheduler or retains its pointer.
use core::{mem::transmute,sync::atomic::{AtomicU32,Ordering}};
use mhgu_sdk::{service::on_game_thread,sync::Shared};
use crate::{formal_deck,private_host,rd,runtime::entry};

pub(super) type Scope = (u32,u32,u32);
static ACCEPTED:Shared<Option<(Scope,(u32,u32),u32,bool)>>=Shared::new(None);

const STAGE: u32 = 0x18977a0;
const SCENE: u32 = 0x188ca48;
const STAGE_VT: u32 = 0x176a6a8;
const ORDINARY_SCHEDULER_VT: u32 = 0x178c660;
const SDL_SLOT_1: u32 = 0x158; // 505B34, stage+0x154+4*1.
const RESOURCE_MANAGER: u32 = 0x18571e8; // 500A00/500A0C.
const SDL_RESOURCE_DTI: u32 = 0x21254b8; // 500A04/500A10.
const DAY_CARRIER_2_DECK_A00: u32 = 0xada7 + 65*2 + 5;
const DAY_STAGE_FLAG: u32 = 0x1a2;
const SCHEDULER_RESOURCE: u32 = 0x54;
const RATE: u32 = 0x3c;
const FRAME: u32 = 0x34;
const LAST: u32 = 0x38;
const RUNNING_LOOP: [u8;2] = [0,1];
const ROWS: u32 = 88;
const TICKS: u32 = 90;
const RAW:&[u8]=include_bytes!("rotor_slot_exact.sdl");
fn rotor_sdl(resource:u32)->bool {crate::deck_scene_sdl::matches_motion(resource,RAW,9,3)}

/// Input comes only from the same live original em116 trigger/expiry producer.
/// Event 8/9 resets the native NSO rotation clock exactly once per real serial.
pub(super) fn apply(scope:Scope,owner:(u32,u32),serial:u32,fast:bool)->bool {
 if serial==0||!on_game_thread() || !formal_deck::actual_hunt(Some(formal_deck::DECK)) ||
    private_host::ambient_session()!=Some(scope) { return false }
 let Some((_,lease,quest,desc,..))=crate::native::source_identity(owner.0)else{return false};
 if lease!=owner.1||(quest,desc)!=(scope.0,scope.1){return false}
 if let Some((s,prev_owner,old,id))=ACCEPTED.with(|last|*last){
  if s==scope && prev_owner==owner && serial==old{return id==fast}
 }
 let stage=unsafe{rd::<u32>(entry(STAGE))};
 let scene=unsafe{rd::<u32>(entry(SCENE))};
 if stage==0||scene==0||
    unsafe{rd::<u32>(stage)}!=entry(STAGE_VT)||
    unsafe{rd::<u32>(entry(STAGE_VT)+0x30)}!=entry(0x5009e4)||
    unsafe{rd::<[u8;2]>(scene+0x48)}!=[2,formal_deck::DECK]||
    unsafe{rd::<u16>(stage+DAY_STAGE_FLAG)}&1!=0 {return false}
 let scheduler=unsafe{rd::<u32>(stage+SDL_SLOT_1)};
 if scheduler==0 || unsafe{rd::<u32>(scheduler)}!=entry(ORDINARY_SCHEDULER_VT) ||
    unsafe{rd::<[u8;2]>(scheduler+0x40)}!=RUNNING_LOOP ||
    unsafe{rd::<u32>(scheduler+0x30)}!=ROWS {return false}
 let bound=unsafe{rd::<u32>(scheduler+SCHEDULER_RESOURCE)};
 if bound==0 || unsafe{AtomicU32::from_ptr((bound+80)as *mut u32)}.load(Ordering::Acquire)&0x51!=1{return false}
 let want=if fast{2f32.to_bits()}else{1f32.to_bits()};
 let old=unsafe{rd::<u32>(scheduler+RATE)};
 if old!=1f32.to_bits()&&old!=2f32.to_bits(){return false}
 let manager=unsafe{rd::<u32>(entry(RESOURCE_MANAGER))};
 if manager==0{return false}
 let lookup:extern "C" fn(u32,u32,u32)->u32=unsafe{transmute(entry(0x152960))};
 let release:extern "C" fn(u32)=unsafe{transmute(entry(0x887660))};
 let wanted=lookup(manager,DAY_CARRIER_2_DECK_A00,entry(SDL_RESOURCE_DTI));
 if wanted==0{return false}
 let same=wanted==bound;
 release(wanted); // The original 500B38 releases this very lookup; scheduler still owns +54.
 if !same{return false}
 let vt=unsafe{rd::<u32>(bound)};
 if vt==0{return false}
 let rows_ptr=unsafe{rd::<u32>(vt+0x40)};
 let duration_ptr=unsafe{rd::<u32>(vt+0x44)};
 if rows_ptr==0||duration_ptr==0{return false}
 let count:extern "C" fn(u32)->u32=unsafe{transmute(rows_ptr)};
 let duration:extern "C" fn(u32)->u32=unsafe{transmute(duration_ptr)};
 if count(bound)!=ROWS||duration(bound)!=TICKS||!rotor_sdl(bound){return false}
 if unsafe{rd::<u32>(entry(STAGE))}!=stage||
    unsafe{rd::<u32>(stage+SDL_SLOT_1)}!=scheduler||
    unsafe{rd::<u32>(scheduler+SCHEDULER_RESOURCE)}!=bound||
    unsafe{rd::<u32>(scheduler+RATE)}!=old{return false}

 // 81F57DB6 -> 81F53976 opcode 2 selects the rotation lane and zeroes its
 // sampled clock. Match the GU loop/instance startup (966270 and 966880).
 // The same owned live scheduler stays linked; no extra graph or reload.
 unsafe{
  core::ptr::write_volatile((scheduler+FRAME)as *mut u32,0f32.to_bits());
  core::ptr::write_volatile((scheduler+LAST)as *mut u32,(-1f32).to_bits());
  core::ptr::write_volatile((scheduler+RATE)as *mut u32,want);
 }
 ACCEPTED.with(|last|*last=Some((scope,owner,serial,fast)));
 forge::log::prelude::info!("T156 st343 NSO544 propeller native scheduler rate {}",if fast{2}else{1});
 true
}
