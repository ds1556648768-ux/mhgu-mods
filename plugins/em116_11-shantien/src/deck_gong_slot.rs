//! Scope-restricted option. Never creates a second scheduler or retains a borrowed pointer.
extern crate alloc;
use core::{ffi::c_void,mem::transmute,sync::atomic::{AtomicBool,AtomicU32,Ordering}};
use mhgu_sdk::{hunter::Hunter,quest::QuestManager,service::on_game_thread,sync::Shared};
use crate::{formal_deck,private_host,rd,runtime::entry};

const LOAD:u32=0x5009e4;
const PROLOGUE:[u8;24]=[0xf0,0x4b,0x2d,0xe9,0x08,0xd0,0x4d,0xe2,0x00,0x80,0xa0,0xe1,0xa8,0x01,0x9f,0xe5,0x01,0x40,0xa0,0xe1,0xa4,0x11,0x9f,0xe5];
const STAGE:u32=0x18977a0;
const SCENE:u32=0x188ca48;
const QUEST_MANAGER:u32=0x188ad90;
const STAGE_VT:u32=0x176a6a8;
const ORDINARY_VT:u32=0x178c660;
const SDL_DTI:u32=0x21254b8;
const SLOT_OFFSET:u32=0x168;
const KEY:u32=0xae32;
const RAW:&[u8]=include_bytes!("gong_slot_exact.sdl");
const SDL_PATH:&[u8]=b"stage\\m71d\\m71a01d\\sdl\\m71a01d-a04\0";
const ARC:&core::ffi::CStr=c"nativeNX/arc/stage/m71d/a01.arc";
include!("gong_slot_identity.rs");
type Load=unsafe extern "C" fn(u32,u32,u32,u32,u32)->u32;
static INSTALLED:AtomicBool=AtomicBool::new(false);
static ACTIVE_MAP:AtomicBool=AtomicBool::new(false);
static ORIGINAL:AtomicU32=AtomicU32::new(0);
type Scope=(u32,u32,u32);
#[derive(Clone,Copy)]
struct Run { scope:Scope,hunter:u32,lease:u32,id:(u32,u32,u32) }
static PLAYING:Shared<Option<Run>>=Shared::new(None);
#[derive(Clone,Copy)]
struct NetworkRun{scope:crate::gong_network::Scope,member:mhgu_sdk::hunter::party::Member,id:(u32,u32,u32)}
static NETWORK:Shared<Option<NetworkRun>>=Shared::new(None);

fn bytes(p:u32,want:&[u8])->bool{
 p!=0 && unsafe{core::slice::from_raw_parts(p as *const u8,want.len())}==want
}
fn sdl_identity(resource:u32)->bool{crate::deck_scene_sdl::matches(resource,RAW,2)}
struct Resource(u32);
impl Drop for Resource{
 fn drop(&mut self){
   let f:extern "C" fn(u32)=unsafe{transmute(entry(0x887660))};
   f(self.0);
 }
}
fn lookup()->Option<Resource>{
 let manager=unsafe{rd::<u32>(entry(0x18571e8))};
 if manager==0{return None}
 let f:extern "C" fn(u32,u32,u32)->u32=unsafe{transmute(entry(0x152960))};
 let ptr=f(manager,KEY,entry(SDL_DTI));
 (ptr!=0).then(||Resource(ptr))
}
fn owned(stage:u32)->bool{
 if !ACTIVE_MAP.load(Ordering::Acquire) || !on_game_thread() || stage==0 ||
    unsafe{rd::<u32>(entry(STAGE))}!=stage ||
    unsafe{rd::<u32>(stage)}!=entry(STAGE_VT) ||
    unsafe{rd::<u32>(entry(STAGE_VT)+0x30)}!=entry(LOAD) ||
    unsafe{rd::<u16>(stage+418)}&1!=0 {return false}
 let scene=unsafe{rd::<u32>(entry(SCENE))};
 let q=unsafe{rd::<u32>(entry(QUEST_MANAGER))};
 if scene==0||q==0||unsafe{rd::<[u8;2]>(scene+72)}!=[2,1]{return false}
 let d=unsafe{rd::<u32>(q+164)};
 d!=0&&formal_deck::quest_level(unsafe{rd::<u32>(d+8)}).is_some()&&matches!(unsafe{rd::<u8>(d+16)},2|71)
}
unsafe extern "C" fn intercept(stage:u32,slot:u32,key:u32,mode:u32,cycle:u32)->u32 {
 let ptr=ORIGINAL.load(Ordering::Acquire);
 if ptr==0{return 0}
 let original:Load=unsafe{transmute(ptr)};
 if slot!=5||key!=KEY{
   return unsafe{original(stage,slot,key,mode,cycle)}
 }
 let our_map=owned(stage);
 let Some(resource)=lookup()else{
   return if our_map {0}else{unsafe{original(stage,slot,key,mode,cycle)}}
 };
 let own_path=bytes(resource.0+8,SDL_PATH);
 // Outside our unique map, preserve stock resources verbatim. An owned
 // R58 asset never fall-throughs to its default autoplay, even if called
 // during an unsupported initial scene/descriptor or on a stale slot.
 if !our_map {
   return if own_path{0}else{unsafe{original(stage,slot,key,mode,cycle)}}
 }
 if !own_path || mode!=0||cycle!=1||unsafe{rd::<u32>(stage+SLOT_OFFSET)}!=0{
   return 0
 }
 if !sdl_identity(resource.0){
   forge::log::prelude::error!("T156 st343 slot5 rejected before enqueue: wrong bundled SDL or object");
   return 0
 }
 // Keep the identical resource retained across the original's lookup.
 let live=unsafe{original(stage,slot,key,1,0)};
 if live!=0&&unsafe{rd::<u32>(stage+SLOT_OFFSET)}==live&&
    unsafe{rd::<[u8;2]>(live+64)}==[1,0]&&unsafe{rd::<u32>(live+84)}==resource.0{
    forge::log::prelude::info!("T156 st343 slot5 validated, paused before original enqueue");
 }
 live
}
// QST1 read_romfs has a 1 MiB limit. Reuse identical SDK native read-only
// file imports with bounded chunks and verify the complete mounted file.
struct ArcFile(u32);
impl Drop for ArcFile {
 fn drop(&mut self){
  let close:extern "C" fn(u32)=unsafe{transmute(entry(0x13f046c))};
  close(self.0);
 }
}
fn verify_arc()->bool{
 let Ok(path)=alloc::ffi::CString::new(alloc::format!("{}:/{}",forge::fs::romfs::mount_point(),ARC.to_str().unwrap_or("")))else{return false};
 let open:extern "C" fn(&mut u32,*const core::ffi::c_char,i32)->u32=unsafe{transmute(entry(0x13f04b4))};
 let size:extern "C" fn(&mut i64,u32)->u32=unsafe{transmute(entry(0x13f043c))};
 let read:extern "C" fn(&mut usize,u32,i64,*mut u8,usize)->u32=unsafe{transmute(entry(0x13f0448))};
 let mut handle=0u32;
 let rc=open(&mut handle,path.as_ptr(),1);
 if rc!=0{forge::log::prelude::error!("T156 R60 deck open rc={:#x}",rc);return false}
 let file=ArcFile(handle);
 let mut len=0i64;
 let rc=size(&mut len,file.0);
 if rc!=0||len!=ARC_LEN as i64{forge::log::prelude::error!("T156 R60 deck size rc={:#x} actual={} expected={}",rc,len,ARC_LEN);return false}
 let mut scratch=alloc::vec![0u8;65536];
 let mut hash=2166136261u32;
 let mut pos=0usize;
 while pos<ARC_LEN{
  let request=(ARC_LEN-pos).min(scratch.len());
  let mut count=0usize;
  let rc=read(&mut count,file.0,pos as i64,scratch.as_mut_ptr(),request);
  if rc!=0||count!=request{forge::log::prelude::error!("T156 R60 deck read pos={} rc={:#x} count={} expected={}",pos,rc,count,request);return false}
  for &b in &scratch[..count]{hash=(hash^u32::from(b)).wrapping_mul(16777619)}
  pos+=count;
 }
 forge::log::prelude::info!("T156 R60 deck seal len={} fnv={:08x} expected={:08x}",pos,hash,ARC_FNV);
 hash==ARC_FNV
}
pub(super) fn prepare(_manager:&QuestManager)->bool{
 if !on_game_thread(){forge::log::prelude::error!("T156 R60 deck init outside game thread");return false}
 if !verify_arc(){return false}
 if INSTALLED.load(Ordering::Acquire){return ORIGINAL.load(Ordering::Acquire)!=0}
 let addr=entry(LOAD);
 if !bytes(addr,&PROLOGUE){forge::log::prelude::error!("T156 R60 slot5 native prologue mismatch at {:08x}",addr);return false}
 let mut old:*const c_void=core::ptr::null();
 let handle=unsafe{forge::sys::hook::forge_hook_create(addr as *const c_void,intercept as *const c_void,&mut old)};
 if old.is_null()||old as u32==addr{forge::log::prelude::error!("T156 R60 slot5 native hook original unavailable");return false}
 ORIGINAL.store(old as u32,Ordering::Release);
 let ok=handle.target as u32==addr&&handle.detour==intercept as *const c_void&&handle.original==old;
 INSTALLED.store(ok,Ordering::Release);
 forge::log::prelude::info!("T156 R60 slot5 hook receipt={}",ok);
 ok
}
pub(super) fn mark_registered(){ACTIVE_MAP.store(true,Ordering::Release);}

fn existing()->Option<(u32,u32,u32)>{
 let stage=unsafe{rd::<u32>(entry(STAGE))};
 if !owned(stage){return None}
 let slot=unsafe{rd::<u32>(stage+SLOT_OFFSET)};
 if slot==0||unsafe{rd::<u32>(slot)}!=entry(ORDINARY_VT)||unsafe{rd::<u8>(slot+65)}!=0{return None}
 let resource=lookup()?;
 if unsafe{rd::<u32>(slot+84)}!=resource.0||!sdl_identity(resource.0){return None}
 Some((stage,slot,resource.0))
}
fn set_mode(slot:u32,mode:u32){
 let f:extern "C" fn(u32,u32)->u32=unsafe{transmute(entry(0x966140))};
 f(slot,mode);
}
fn reset(slot:u32){
 // Native 966880 clock initialization, without rebuilding the live graph.
 unsafe{
   core::ptr::write_volatile((slot+0x34)as *mut f32,0.);
   core::ptr::write_volatile((slot+0x38)as *mut f32,-1.);
 }
}
pub(super) fn start(scope:Scope,lease:u32,hunter:u32)->bool{
 if lease==0||!formal_deck::actual_hunt(Some(1))||private_host::ambient_session()!=Some(scope){return false}
 let Some(id)=existing()else{return false};
 if NETWORK.with(|p|p.is_some()){return false}
 let old=PLAYING.with(|p|*p);
 if let Some(run)=old{
   if run.id!=id||run.scope!=scope||run.lease!=lease||run.hunter!=hunter{return false}
 }else if unsafe{rd::<u8>(id.1+64)}!=1{return false}
 reset(id.1);
 set_mode(id.1,0);
 if unsafe{rd::<[u8;2]>(id.1+64)}!=[0,0]{return false}
 PLAYING.with(|p|*p=Some(Run{scope,hunter,lease,id}));
 forge::log::prelude::info!("T156 st343 NSO586 finite event5 started from accepted original F48");
 true
}
pub(super) fn start_network(scope:crate::gong_network::Scope,member:mhgu_sdk::hunter::party::Member)->bool{
 if crate::gong_network::scope()!=Some(scope)||!member.current()||PLAYING.with(|p|p.is_some())||NETWORK.with(|p|p.is_some()){return false}
 let Some(id)=existing()else{return false};
 if unsafe{rd::<u8>(id.1+64)}!=1{return false}
 reset(id.1);set_mode(id.1,0);
 if unsafe{rd::<[u8;2]>(id.1+64)}!=[0,0]{return false}
 NETWORK.with(|p|*p=Some(NetworkRun{scope,member,id}));true
}
fn step_network(area:u8){
 let Some(run)=NETWORK.with(|p|*p)else{return};
 if area!=1||existing()!=Some(run.id){NETWORK.with(|p|*p=None);return}
 let slot=run.id.1;
 if unsafe{rd::<f32>(slot+0x38)}<300.&&crate::gong_network::scope()==Some(run.scope)&&run.member.current(){return}
 set_mode(slot,1);reset(slot);NETWORK.with(|p|*p=None);
}
pub(super) fn step(area:u8){
 step_network(area);
 let Some(run)=PLAYING.with(|p|*p)else{return};
 if area!=1 || existing()!=Some(run.id){PLAYING.with(|p|*p=None);return}
 let slot=run.id.1;
 let terminal=unsafe{rd::<f32>(slot+0x38)}>=300.;
 let cancelled=private_host::ambient_session()!=Some(run.scope)||!formal_deck::actual_hunt(Some(1))
   ||!unsafe{Hunter::local()}.is_some_and(|h|h.actor_address()==run.hunter&&h.is_quest()&&unsafe{h.is_alive()});
 if !terminal&&!cancelled{return}
 set_mode(slot,1);
 reset(slot);
 PLAYING.with(|p|*p=None);
 forge::log::prelude::info!("T156 st343 NSO586 finite event5 released lease={} terminal={}",run.lease,terminal);
}
