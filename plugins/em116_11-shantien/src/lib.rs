#![no_std]
#[path="../local/dongshu-Frontier-SDK/src/mod.rs"] mod ds_sdk;
static DS_PORT:ds_sdk::monster::Registration=ds_sdk::monster::Registration::new(ds_sdk::monster::HUNTER);
extern "C" fn ds_observe(ctx:&mhgu_sdk::monster::context::MonsterContext<'_>,hit:&mut mhgu_sdk::monster::hit::HunterHit<'_>){
    DS_PORT.observe(ctx,hit);
}

#[cfg(all(feature="native-arena-local",feature="formal-original-deck"))]
compile_error!("Only one map package may own numeric quest #11023585");
mod runtime;
mod action_batch;
mod stage_transition;
use core::ptr::{addr_of_mut,copy_nonoverlapping,read_volatile,write_volatile};
use runtime::{entry,Instance};
include!("proof_identity.rs");
const NATIVE_VTABLE_WORDS:usize=286; // team common-large base table length
const RTTI_WORDS:usize=3;
const A3_SLOT:usize=0x218/4;
const SESSION_MAGIC:u32=0x52333253;
static mut OWN_TBL:[u32;NATIVE_VTABLE_WORDS+RTTI_WORDS]=[0;NATIVE_VTABLE_WORDS+RTTI_WORDS];
static mut LOCAL:Instance=Instance::ZERO;
static mut OBJECT:u32=0;
static mut PREV_TBL:u32=0;
static mut TOKEN:u32=0;
#[inline] unsafe fn rd<T:Copy>(a:u32)->T{unsafe{read_volatile(a as *const T)}}
#[cfg(feature="native-arena-local")]
#[unsafe(no_mangle)]
#[used]
pub static SHANTIEN_M16_RELEASE_PROVENANCE: [u8; b"GU Shantien m16 | Dongshu | 0.1.0-m16.ground-contact".len()] =
    *b"GU Shantien m16 | Dongshu | 0.1.0-m16.ground-contact";
#[cfg(feature="native-arena-local")]
#[used]
static SHANTIEN_M16_CREDIT: [u8; "鍐绘爲".len()] = [0xe5, 0x86, 0xbb, 0xe6, 0xa0, 0x91];
#[forge::entry]
fn start() {
    #[cfg(feature="native-arena-local")]
    core::hint::black_box((&SHANTIEN_M16_RELEASE_PROVENANCE, &SHANTIEN_M16_CREDIT));
    private_host::queue();
}
#[unsafe(no_mangle)]
pub extern "C" fn shantien_native_abi()->u32 {SESSION_MAGIC}
/// Offline game-thread lease. Caller owns the constructed test actor and
/// must detach before destroying it.
pub unsafe extern "C" fn shantien_pilot_attach(actor:u32, input_type:u32, lease:u32)->u32 {
 if input_type!=SESSION_MAGIC||lease==0||actor==0||unsafe{OBJECT!=0} {return attach_wait("session")}
 // PC Recomp does not expose reliable original ARM prologues here.
 // stage_battle checks the reference ELF before packing the formal build.
 #[cfg(not(feature="formal-original-deck"))]
 if unsafe{rd::<u32>(entry(0x82f80))!=0xe92d4ff0||rd::<u32>(entry(0x855d8))!=0xe3a00000||rd::<u32>(entry(0x97ddc))!=0xe92d4ff0}{return attach_wait("image")}
 let table=unsafe{rd::<u32>(actor)};
 let st=unsafe{rd::<u32>(actor+5160)};
 let bdd=unsafe{rd::<u32>(actor+30156)};
 let tune=unsafe{rd::<u32>(actor+30188)};
 if table==0||st==0||bdd==0||tune==0||unsafe{rd::<u8>(actor+29728)}==0 {return attach_wait("resources")}
 let raw=unsafe{rd::<u32>(bdd+100)};
 if raw==0||unsafe{rd::<u32>(raw)!=0x00444442||rd::<u32>(raw+8)!=BODY_WORDS||rd::<u32>(bdd+104)!=raw+16} {return attach_wait("body_layout")}
 let mut f:u32=2166136261;
 for i in 0..44*(BODY_WORDS+1) {
   f=(f^u32::from(unsafe{rd::<u8>(raw+16+i)})).wrapping_mul(16777619);
 }
 if f!=BDD_FNV {return attach_wait("body_data")}
 let limit=unsafe{rd::<u32>(tune+104)};
 let head=unsafe{rd::<u32>(tune+112)};
 if limit==0||head==0||unsafe{rd::<u16>(limit)!=500||rd::<u16>(limit+10)!=700||rd::<u8>(head)!=20||rd::<u8>(head+1)!=40} {return attach_wait("tuning")}
 unsafe {
   let own=addr_of_mut!(OWN_TBL).cast::<u32>().add(RTTI_WORDS);
   copy_nonoverlapping((table as *const u32).sub(RTTI_WORDS),own.sub(RTTI_WORDS),NATIVE_VTABLE_WORDS+RTTI_WORDS);
   own.add(A3_SLOT).write(shantien_command_addr());
   if runtime::shantien_bind(addr_of_mut!(LOCAL),actor,lease)!=1 {return attach_wait("bind")}
   PREV_TBL=table;OBJECT=actor;TOKEN=lease;
   write_volatile(actor as *mut u32,own as u32);
 }
 1
}
fn attach_wait(reason:&'static str)->u32{
 #[cfg(feature="formal-original-deck")]
 if native::trace_attach(){forge::log::prelude::info!("T156 R47 attachment pending {}",reason);}
 let _=reason;
 0
}
fn shantien_command_addr()->u32 {private_command as *const () as u32}
unsafe extern "C" fn private_command(actor:u32,opcode:u32,band:u32)->u32{
 if !native::can_dispatch(actor){return 0}
 unsafe{runtime::shantien_command(actor,opcode,band)}
}
pub unsafe extern "C" fn shantien_pilot_step(actor:u32,lease:u32)->u32 {
 if actor==0||actor!=unsafe{OBJECT}||lease!=unsafe{TOKEN}{return 0}
 // Kept for hosts without the observer; never invent the monster's roster slot.
 unsafe{runtime::shantien_tick(actor,lease)}
}
pub unsafe extern "C" fn shantien_pilot_detach(actor:u32,lease:u32)->u32 {
 if actor==0||actor!=unsafe{OBJECT}||lease!=unsafe{TOKEN}{return 0}
 unsafe{
   let own=addr_of_mut!(OWN_TBL).cast::<u32>().add(RTTI_WORDS) as u32;
   projectile::clear_owner(actor,lease);
   runtime::shantien_observed_cancel(actor,lease);
   runtime::recovery::shantien_recovery_exit(actor,lease,1);
   runtime::retire(&mut *addr_of_mut!(LOCAL),9);
   if rd::<u32>(actor)==own{write_volatile(actor as *mut u32,PREV_TBL)}
   runtime::CURRENT=core::ptr::null_mut();
   addr_of_mut!(LOCAL).write(Instance::ZERO);
   OBJECT=0;PREV_TBL=0;TOKEN=0;
 }
 1
}

/// New host callback: dispatch once per bound actor after native clip selection,
/// before advancing the motion clock. The authoritative native roster index is
/// supplied by the owner. The previous lease-only step remains source compatible.
pub unsafe extern "C" fn shantien_pilot_after_selection(actor:u32,lease:u32,slot:u32)->u32 {
 if actor==0||actor!=unsafe{OBJECT}||lease!=unsafe{TOKEN}||slot>=10{return 0}
 let rr=unsafe{rd::<u32>(entry(0x1851fe0))};
 let lookup:extern "C" fn(u32,u32)->u32=unsafe{core::mem::transmute(entry(0x5ceb4))};
 if rr==0||lookup(rr,slot)!=actor{
   unsafe{runtime::shantien_observed_cancel(actor,lease);runtime::recovery::shantien_recovery_exit(actor,lease,1)};
   return 0
 }
 if unsafe{runtime::shantien_observed_step(actor,lease,slot)}==1 {return 9}
 unsafe{runtime::shantien_tick(actor,lease)}
}
pub unsafe extern "C" fn shantien_pilot_accepted_reaction(actor:u32,lease:u32)->u32{
 if actor==0||actor!=unsafe{OBJECT}||lease!=unsafe{TOKEN}{return 0}
 unsafe{runtime::shantien_observed_cancel(actor,lease);runtime::shantien_reaction(actor,lease)}
}

mod native;
#[cfg(feature="formal-original-deck")]
mod body_network;
#[cfg(feature="formal-original-deck")]
mod primary_contact_network;
mod stationary_world_network;
#[cfg(feature="formal-original-deck")]
mod storm_network;
#[cfg(feature="formal-original-deck")]
mod gong_network;
#[cfg(feature="formal-original-deck")]
mod quest_party;
#[cfg(feature="formal-original-deck")]
mod source_checkpoint;
#[cfg(feature="formal-original-deck")]
mod collapse_checkpoint;
#[cfg(feature="formal-original-deck")]
mod collapse_movie;
#[cfg(feature="formal-original-deck")]
mod formation_checkpoint;
#[cfg(feature="formal-original-deck")]
mod volcano_checkpoint;
#[cfg(feature="formal-original-deck")]
mod party_route;
#[cfg(feature="formal-original-deck")]
mod quest_peer;
#[cfg(feature="formal-original-deck")]
mod collapse_network;
#[cfg(feature="formal-original-deck")]
mod deck_propeller;
#[cfg(feature="formal-original-deck")]
mod deck_propeller_rate;
#[cfg(feature="formal-original-deck")]
mod deck_scene_sdl;
#[cfg(feature="formal-original-deck")]
mod deck_cannon;
mod resources;

mod presentation;
#[cfg(feature="formal-original-deck")]
mod original_motion_fx;
#[cfg(feature="formal-original-deck")]
mod world_child_fx;
#[cfg(feature="formal-original-deck")]
mod terrain_column;

mod landing;
mod stagger;

mod phase;
mod midphase_core;
mod midphase_live;
mod midphase_sweep;
mod flight_contact;
mod flight_fx;
mod midphase_successors;
mod midphase_patrol;
mod original_turn;

mod binder;
mod binder_pouch;
mod binder_pull;
mod binder_facility;

mod binder_hud;
mod binder_camera;
mod handoff;
mod gpu_audit;

#[cfg(feature="original-collapse-development")]
mod deck_ground;
#[cfg(feature="original-collapse-development")]
mod deck_charge;
#[cfg(feature="original-collapse-development")]
mod deck_later;
mod private_host;
#[cfg(feature="formal-original-deck")]
mod formal_deck;
#[cfg(feature="formal-original-deck")]
mod shared_world_api;
#[cfg(feature="formal-original-deck")]
mod world_special;
#[cfg(feature="formal-original-deck")]
fn deck_ground_identity_for_world(actor:u32)->Option<u32>{runtime::special_world_hts(actor)}
#[cfg(feature="formal-original-deck")]
mod deck_cloud;
#[cfg(feature="formal-original-deck")]
mod deck_weather;
#[cfg(feature="formal-original-deck")]
mod deck_storm;
#[cfg(feature="formal-original-deck")]
mod source_visual_clock;
#[cfg(feature="formal-original-deck")]
mod deck_sky;
mod projectile;

mod final_live;
#[cfg(feature="original-collapse-development")]
mod volcano_opening;
#[cfg(feature="original-collapse-development")]
mod volcano_shell;
#[cfg(feature="original-collapse-development")]
mod volcano_beam;
#[cfg(feature="original-collapse-development")]
mod volcano_fx;
#[cfg(feature="original-collapse-development")]
mod volcano_voice;
#[cfg(feature="original-collapse-development")]
mod battle_music;
#[cfg(feature="original-collapse-development")]
mod ambient_music;
#[cfg(feature="original-collapse-development")]
mod deck_scene_audio;

mod crash_route;

mod air_courage;
#[cfg(feature="formal-original-deck")]
mod deck_gong;

#[cfg(feature="gong-native-slot")]
mod deck_gong_slot;
