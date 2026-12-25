//! Original st343 centered/paired weather SFX; no cinema stream,
//! stage transfer, combat projectiles and battle/map streamed music.
extern crate alloc;
use core::{mem::transmute,sync::atomic::{AtomicBool,AtomicU32,Ordering}};
use mhgu_sdk::{archive,hunter::Hunter,service::on_game_thread,sync::Shared};
use crate::{ambient_music,private_host,rd,runtime::entry};
const ARCHIVE_FILE:&str="nativeNX/arc/sound/shantien_st343_se/shantien_st343_se.arc";
const PATH:&core::ffi::CStr=cr"sound\shantien_st343_se\deck";
const SCENE_CUES:[u32;14]=[21,22,30,34,17,18,19,20,27,28,15,16,29,31];
const WIND_PAN:[u16;2]=[0,127];
static REGISTERED:AtomicBool=AtomicBool::new(false);
static RESOURCE:AtomicU32=AtomicU32::new(0);
static STATUS:AtomicU32=AtomicU32::new(u32::MAX);
static RETRY:AtomicBool=AtomicBool::new(false);
fn report(status:u32){
 if STATUS.swap(status,Ordering::AcqRel)!=status{
   forge::log::prelude::info!("T156 R63 deck sound load state={:#x}",status);
 }
}
fn flags(r:u32)->u32{
 if r==0{return 0}
 unsafe{AtomicU32::from_ptr((r+80)as *mut u32)}.load(Ordering::Acquire)
}
#[derive(Clone,Copy)]
struct Clock { scope:(u32,u32,u32), mode:u32, ticks:f32, deck:bool, mask:u16, foley_ticks:f32, phase2_ticks:f32, clear_ticks:f32 }
const EMPTY:Clock=Clock{scope:(0,0,0),mode:0,ticks:0.,deck:false,mask:0,foley_ticks:0.,phase2_ticks:0.,clear_ticks:0.};
static TIMER:Shared<Clock>=Shared::new(EMPTY);

fn ready(r:u32)->bool {
 r!=0&&unsafe{AtomicU32::from_ptr((r+80)as *mut u32)}
   .load(Ordering::Acquire)&0x51==1
}

pub(super) fn prepare(){
 if !on_game_thread(){return}
 if !REGISTERED.load(Ordering::Acquire){
   let path=alloc::format!("{}:/{}",forge::fs::romfs::mount_point(),ARCHIVE_FILE);
   if !forge::fs::file_exists(&path){report(0x100);return}
   if !archive::bind(archive::Route {
       namespace:c"shantien_st343_se",
       archive:cr"arc\sound\shantien_st343_se\shantien_st343_se",
       dependency:None
   }){report(0x101);return}
   REGISTERED.store(true,Ordering::Release);
 }
 preload();
}
fn preload(){
 if !REGISTERED.load(Ordering::Acquire)||!on_game_thread(){return}
 let current=RESOURCE.load(Ordering::Acquire);
 if current!=0{
   let f=flags(current)&0x51;
   report(f);
   if f&0x50==0{return}
   // Same failure cleanup as SDK CachedResource::preload. Only retry
   // once per scene session, preserving a pending native request.
   if RETRY.swap(true,Ordering::AcqRel){return}
   RESOURCE.store(0,Ordering::Release);
   let release:unsafe extern "C" fn(u32)=unsafe{transmute(entry(0x887660))};
   unsafe{release(current)};
 }
 let manager=unsafe{rd::<u32>(entry(0x2126a64))};
 if manager==0{report(0x102);return}
 let vt=unsafe{rd::<u32>(manager)};
 if vt==0{report(0x103);return}
 let slot=unsafe{rd::<u32>(vt+48)};
 if slot==0{report(0x103);return}
 // Match SDK CachedResource::request: call the live manager vtable slot.
 // ARV1 defers inner lookup (returns 0) while the private ARC mounts.
 let load:unsafe extern "C" fn(u32,u32,*const core::ffi::c_char,u32)->u32=
    unsafe{transmute(slot)};
 let r=unsafe{load(manager,entry(0x2125bec),PATH.as_ptr(),2)};
 if r!=0{RESOURCE.store(r,Ordering::Release);report(flags(r)&0x51);}
 else{report(0x104);}
}

/// Original station9 cue39 / class22 subtype17 cue14; same mounted
/// rSoundRequest as deck ambience. Use SDK's actual hunter-owned
/// positional queue ABI, not the nonspatial weather command.
pub(super) fn gong_cue(hunter:Hunter<'_>,cue:u32,position:[f32;3])->bool{
 if !matches!(cue,14|39)||!on_game_thread()||hunter.area()!=1||
    !hunter.in_displayed_area()||!position.into_iter().all(f32::is_finite){return false}
 prepare();
 let bank=RESOURCE.load(Ordering::Acquire);
 let engine=unsafe{rd::<u32>(entry(0x1896f5c))};
 if !ready(bank)||engine==0 {
   forge::log::prelude::info!("T156 R63 gong voice not ready cue={} resource={} engine={}",cue,ready(bank),engine!=0);return false
 }
 let id=4096+cue;
 let lookup:extern "C" fn(u32,u32)->u32=unsafe{transmute(entry(0xb68280))};
 let req=lookup(bank,id);
 if req==0||unsafe{rd::<u16>(req)}!=id as u16 {
   forge::log::prelude::info!("T156 R63 gong voice missing request cue={}",cue);return false
 }
 let queue:unsafe extern "C" fn(u32,u32,u32,u32,u32,u32)->u32=unsafe{transmute(entry(0x4eeaa4))};
 unsafe{queue(engine,7,bank,id,hunter.actor_address(),position.as_ptr() as u32)};
 true // accepted by SDK queue ABI, not proof of audible playback.
}

fn stop(mask:u16){
 if mask==0{return}
 let bank=RESOURCE.load(Ordering::Acquire);
 let audio=unsafe{rd::<u32>(entry(0x1896f38))};
 if audio==0||!ready(bank){return}
 let end:extern "C" fn(u32,u32,u32,u32,u32)->u32=
   unsafe{transmute(entry(0xbf0e04))};
 for (i,cue) in SCENE_CUES.into_iter().enumerate(){if mask&(1<<i)!=0{end(audio,bank,4096+cue,u32::MAX,0);}}
}

fn submit(cue:u32)->bool{
 let bank=RESOURCE.load(Ordering::Acquire);
 if !ready(bank){return false}
 let audio=unsafe{rd::<u32>(entry(0x1896f38))};
 if audio==0{return false}
 let lookup:extern "C" fn(u32,u32)->u32=unsafe{transmute(entry(0xb68280))};
 let id=4096+cue;
 let r=lookup(bank,id);
 if r==0||unsafe{rd::<u16>(r)}!=id as u16||unsafe{rd::<u32>(r+4)}!=1||
     unsafe{rd::<u16>(r+108)}!=3{return false}
 if matches!(cue,15|17|19|27){
   let right_cue=4096+cue+1;
   let right=lookup(bank,right_cue);
   if right==0||unsafe{rd::<u32>(right+4)}!=1||
      unsafe{rd::<u16>(right+108)}!=3||
      unsafe{rd::<u16>(r+28)}!=right_cue as u16||
      unsafe{rd::<u8>(r+24)}!=8||unsafe{rd::<u8>(right+24)}!=8||
      unsafe{rd::<u16>(right+28)}!=u16::MAX||
      [unsafe{rd::<u16>(r+32)},unsafe{rd::<u16>(right+32)}]!=WIND_PAN||
      unsafe{rd::<u8>(r+12)}!=0||unsafe{rd::<u8>(right+12)}!=0||
      unsafe{rd::<u16>(r+14)}==unsafe{rd::<u16>(right+14)}{return false;}
 }
 // The original nonspatial native SE command uses a resolved SRQR.
 // Play and exact-resource/cue Stop share the same native FIFO, so a
 // last-tick request cannot start after the matching queued retirement.
 let push:extern "C" fn(u32,u32,u32,u32,u32,u32)->u32=
   unsafe{transmute(entry(0xbf0770))};
 push(audio,bank,id,u32::MAX,0,0);
 true
}

/// Actual 10D1BAEA group7, no positional arg; authored SRQR remains non-spatial.
pub(super) fn storm_voice(cue:u32)->bool{
 if !matches!(cue,29..=31){return false}prepare();submit(cue)
}
pub(super) fn stop_storm(voices:u8){
 let mut mask=0;for (i,n) in [12u16,2,13].into_iter().enumerate(){if voices&(1<<i)!=0{mask|=1<<n;}}
 stop(mask);
}
fn crosses(start:f32,end:f32,first:f32,div:f32)->bool{
 if end<=start{return false}
 let next=if start<=first{first}else{first+div*libm::ceilf((start-first)/div)};
 start<=next&&next<end
}

pub(super) fn step(area:u8){
 let scope=private_host::ambient_session();
 let mut s=TIMER.with(|p|*p);
 if scope!=Some(s.scope){
   #[cfg(feature="formal-original-deck")]
   if s.scope!=(0,0,0){crate::deck_storm::clear();}
   stop(s.mask);
   RETRY.store(false,Ordering::Release);
   s=Clock{scope:scope.unwrap_or((0,0,0)),..EMPTY};
 }
 let system=unsafe{rd::<u32>(entry(0x188ca48))};
 let hunter=unsafe{Hunter::local()};
 let committed=scope.is_some()&&area<=2&&system!=0&&
    unsafe{rd::<[u8;2]>(system+72)}==[2,area]&&
    hunter.is_some_and(|h|h.area()==area&&h.in_displayed_area());
 let on_deck=committed&&area==1;
 if !on_deck&&s.deck{stop(s.mask);s.mask=0;}
 s.deck=on_deck;
 if !committed{
   TIMER.with(|p|*p=s);
   return
 }
 if on_deck{prepare();}
 let accepted=ambient_music::stage_mode(s.scope);
 // Original 1138BF94 advances the map mode clock before 1138C190
 // checks source st343. Other committed rooms advance time but do not
 // replay missed deck cues on return.
 if accepted!=s.mode{s.mode=accepted;s.ticks=0.;}
 let data=hunter.unwrap().character().scene_frames()*0.5;
 if !data.is_finite()||data<=0.||data>16.{
   TIMER.with(|p|*p=s);
   return
 }
 let next=s.ticks+data;
 let events:&[(f32,u32)]=match s.mode{1=>&[(95.,21),(104.,22),(185.,30)],2=>&[(4.,34)],_=>&[]};
 crate::ds_sdk::performance::cues(events,s.ticks,next,on_deck,|cue|{
   if submit(cue){
     if let Some(i)=SCENE_CUES.iter().position(|c|*c==cue){s.mask|=1<<i;}
   }
 });
 if on_deck{
   // Original 1138C1AA skips only the new 15/16 request while the
   // event camera is owned; +58 advances unconditionally on the deck.
   // The pre-phase-1 opening film is not integrated. Preserve time from
   // deck arrival but do not emit there until its source guard is bound.
   let end=s.clear_ticks+data;
   if s.mode!=0&&crosses(s.clear_ticks,end,0.,270.)&&
       crate::binder_camera::ordinary_deck_view(&hunter.unwrap())&&submit(15){
     s.mask|=(1<<10)|(1<<11);
   }
   s.clear_ticks=end;
   // Original 1138C226: shared deck-only +0x54 counter advances after
   // mode 1 tick 72, or immediately during mode 2; it survives mode 1->2.
   let flow=match s.mode{1=>(next-s.ticks.max(72.)).max(0.),2=>data,_=>0.};
   let end=s.foley_ticks+flow;
   if s.foley_ticks==0.&&end>0.&&submit(17){s.mask|=(1<<4)|(1<<5);}
   if crosses(s.foley_ticks,end,300.,180.)&&submit(19){s.mask|=(1<<6)|(1<<7);}
   s.foley_ticks=end;
   // Original 1138C2D6: independent deck-only +0x50 counter, phase 2 only.
   if s.mode==2 {
     let storm_end=s.phase2_ticks+data;
     if crosses(s.phase2_ticks,storm_end,0.,180.)&&submit(27){s.mask|=(1<<8)|(1<<9);}
     s.phase2_ticks=storm_end;
   }
 }
 s.ticks=next;
 TIMER.with(|p|*p=s);
}

pub(super) fn clear(){
 let s=TIMER.with(|p|{let s=*p;*p=EMPTY;s});
 stop(s.mask);
 #[cfg(feature="formal-original-deck")]
 crate::deck_storm::clear();
}
