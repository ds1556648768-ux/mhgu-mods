//! Off-build GU bridge for original 23585d0's non-positional collapse.
//! Uses a real rStageInfoSet from our archive, not a fake Ready object.
use crate::handoff::AuditScope;
#[cfg(feature="original-collapse-development")]
mod dev {
 use core::{ffi::c_char,mem::transmute,ptr::write_volatile,sync::atomic::{AtomicU32,Ordering}};
 use mhgu_sdk::{archive,quest::QuestManager,service::on_game_thread,sync::Shared};
 use crate::{handoff::AuditScope,rd,runtime::entry};

 const PATH:&core::ffi::CStr=cr"stage\shantien_collapse_private\event_sis";
 const PACK:&core::ffi::CStr=cr"arc\stage\shantien_collapse_private";
 const SOURCE_PACK:&core::ffi::CStr=c"nativeNX/arc/stage/shantien_collapse_private.arc";
 const ANCHOR:[f32;3]=crate::stage_transition::ROUTE.hunter;
 static HANDLE:Shared<u32>=Shared::new(0);
 static RETRIED:Shared<bool>=Shared::new(false);
 // Diagnostic only: observe native climb action and original high-cylinder,
 // never force the action or alter the terrain/door test.
 #[cfg(feature="formal-original-deck")]
 static CAMP_CLIMB:Shared<Option<(u16,u16)>>=Shared::new(None);
 fn get<T:Copy>(a:u32)->T{unsafe{rd(a)}}
 fn put<T:Copy>(a:u32,value:T){unsafe{write_volatile(a as *mut T,value)}}
 fn read_ready(a:u32)->bool{
  a!=0&&unsafe{AtomicU32::from_ptr((a+0x50) as *mut u32)}.load(Ordering::Acquire)&0x51==1
 }
 fn sis(a:u32)->bool {
  if !read_ready(a){return false}
  let table=get::<u32>(a);
  // GU 4FB384..394 loads the table base and stores base + 8.
  table==entry(0x176a4f4)&&get::<u32>(table+0x2c)==entry(0x4fbae0)
 }
 pub(super) fn release(){
  if !on_game_thread(){return}
  let old=HANDLE.with(core::mem::take);
  RETRIED.with(|r|*r=false);
  #[cfg(feature="formal-original-deck")] CAMP_CLIMB.with(|r|*r=None);
  if old==0{return}
  let drop:extern "C" fn(u32)=unsafe{transmute(entry(0x887660))};drop(old);
 }
 fn obtain()->Option<u32>{
  let old=HANDLE.with(|t|*t);
  if old!=0{
   let flags=unsafe{AtomicU32::from_ptr((old+0x50)as *mut u32)}.load(Ordering::Acquire)&0x51;
   if flags&0x50==0{return sis(old).then_some(old)}
   // Team CachedResource::preload clears FAILED/CANCELED instead of
   // indefinitely keeping a resource which never becomes Ready.
   if RETRIED.with(|r|core::mem::replace(r,true)){return None}
   HANDLE.with(|h|*h=0);
   let drop:extern "C" fn(u32)=unsafe{transmute(entry(0x887660))};drop(old);
   forge::log::prelude::warn!("T156 R64 collapse event SIS reload after native failed/cancelled flags={:#x}",flags);
  }
  let m=get::<u32>(entry(0x2126a64));
  if m==0||!cfg!(feature="formal-original-deck")&&get::<[u32;2]>(entry(0x4fce9c))!=[0xe59f0004,0xe79f0000]{return None}
  let q=QuestManager::current()?;
  let Ok(Some(bytes))=q.read_romfs(SOURCE_PACK)else{return None};
  if !bytes.starts_with(b"ARC\0")||!archive::bind(archive::Route{
    namespace:c"shantien_collapse_private",archive:PACK,dependency:None,
  }){return None}
  let vt=get::<u32>(m);
  if vt==0{return None}
  let slot=get::<u32>(vt+48);
  if slot==0{return None}
  // Same manager virtual dispatch used by team CachedResource::request;
  // native loader may be the existing ARV1 route handler. The resulting
  // resource still has to pass the original SIS vtable/Ready/row checks.
  let load:extern "C" fn(u32,u32,*const c_char,u32)->u32=unsafe{transmute(slot)};
  let dti:extern "C" fn()->u32=unsafe{transmute(entry(0x4fce9c))};
  let ty=dti();
  if ty==0{return None}
  let new=load(m,ty,PATH.as_ptr(),2);
  if new==0{return None}
  HANDLE.with(|t|*t=new);
  forge::log::prelude::info!("T156 R64 collapse event SIS queued flags={:#x}",unsafe{AtomicU32::from_ptr((new+0x50)as *mut u32)}.load(Ordering::Acquire)&0x51);
  sis(new).then_some(new)
 }
 struct Event{deck:u32,carrier:u32,row:u32}
 fn event(deck:u32,arrival:u32)->Option<Event>{
  if !on_game_thread()||!sis(deck)||!sis(arrival){return None}
  let np=get::<u32>(arrival+0xcc);let many=get::<u32>(arrival+0xd8);
  if np==0||np>64||many==0{return None}
  let mut valid=0;
  for i in 0..np{
   let row=get::<u32>(many+4*i);
   if row!=0&&get::<[u8;2]>(row+0x20)==[0,1]{
    if get::<[f32;3]>(row+0x10)!=ANCHOR||get::<u16>(row+0x22)!=crate::stage_transition::ROUTE.yaw{return None}
    valid+=1;
   }
  }
  if valid!=1{return None}
  let tab=get::<u32>(deck+0xc4);let moves=get::<u32>(deck+0xb8);
  if moves>64||(moves>0&&tab==0){return None}
  for i in 0..moves{
   let p=get::<u32>(tab+4*i);
   if p==0||get::<u8>(p+0x21)==2{return None} // no ordinary walking exit to the volcano
  }
  let (carrier,row)=private_move(deck,arrival)?;
  Some(Event{deck,carrier,row})
 }
 fn private_move(deck:u32,arrival:u32)->Option<(u32,u32)>{
  let carrier=obtain()?;
  if carrier==deck||carrier==arrival||get::<u32>(carrier+0xb8)!=1||get::<u32>(carrier+0xcc)!=0{return None}
  let base=get::<u32>(carrier+0xc4);
  if base==0{return None}
  let row=get::<u32>(base);
  if row==0||get::<u32>(row+4)!=0||get::<[u8;4]>(row+0x20)!=[0,2,0,0]||
      get::<[f32;3]>(row+0x10)!=[0.;3]||get::<[f32;2]>(row+0x24)!=[1.,1.]{return None}
  Some((carrier,row))

 }
 pub(super) fn prepared(deck:u32,arrival:u32)->bool{event(deck,arrival).is_some()}
 struct Restore{slot:u32,deck:u32,row:u32,prior:[u32;3],destination:u8}
 impl Drop for Restore{
  fn drop(&mut self){
   put(self.slot,self.deck);
   put(self.row+0x21,self.destination);
   put(self.row+0x10,self.prior);
  }
 }
 #[cfg(feature="formal-original-deck")]
 include!("camp_binding_r36.rs");

 #[cfg(feature="formal-original-deck")]
 pub(crate) fn camp_exit(room:u8){
  if !on_game_thread()||!matches!(room,1|2){return}
  let Some(hunter)=(unsafe{mhgu_sdk::hunter::Hunter::local()})else{return};
  let [x,y,z]=hunter.character().position();
  let [cx,bottom,cz,radius,height]=CYLINDER;
  let dx=x-cx;let dz=z-cz;
  let inside=dx*dx+dz*dz<=radius*radius;
  let action=hunter.current_action();
  let climbing=hunter.is_quest()&&inside&&action.0==1&&mhgu_sdk::weapon::style::movement::CLIMBS.contains(&action.1);
  let current=climbing.then_some(action);
  if CAMP_CLIMB.with(|last|core::mem::replace(last,current))!=current&&climbing{
   forge::log::prelude::info!("T156 R66 camp native climb group={} slot={} pos={:?} source_gate_y={}",action.0,action.1,[x,y,z],bottom);
  }
  if !(y>=bottom&&y<bottom+height&&inside){return}
  let system=get::<u32>(entry(0x188ca48));
  let stage=get::<u32>(entry(0x18977a0));
  if system==0||stage==0||!crate::handoff::settled(system,stage,0){return}
  let slot=stage+0x388;
  let camp=get::<u32>(slot);let target=get::<u32>(slot+4*u32::from(room));
  if !sis(camp)||!sis(target)||get::<u32>(camp+0xb8)!=0{return}
  let count=get::<u32>(target+0xcc);let list=get::<u32>(target+0xd8);
  if list==0||count!=u32::from(room)+1{return}
  let (pos,yaw)=GATES[usize::from(room-1)];
  let mut found=false;
  for i in 0..count{
    let r=get::<u32>(list+4*i);
    if r==0{return}
    if get::<[u8;2]>(r+0x20)==[0,0]{
      if found||get::<[f32;3]>(r+0x10)!=pos||get::<u16>(r+0x22)!=yaw{return}
      found=true;
    }
  }
  if !found{return}
  let Some((carrier,row))=private_move(camp,target)else{return};
  // Apply the HD cylinder first. The stock request still checks the
  // live hunter and arrival link, and owns the actual transfer.
  let back=Restore{slot,deck:camp,row,prior:get(row+0x10),destination:2};
  put(row+0x10,[x,y,z]);put(row+0x21,room);put(slot,carrier);
  let request:extern "C" fn(u32)->u32=unsafe{transmute(entry(0x50005c))};
  let accepted=request(stage)==1;
  drop(back);
  if accepted{forge::log::prelude::info!("T156 camp exit requested room={} native_action={:?} pos={:?}",room,action,[x,y,z]);}
 }
 pub(super) fn submit(id:AuditScope,request:extern "C" fn(u32)->u32)->bool{
  submit_local(id.stage,id.hunter,request)
 }
 pub(crate) fn submit_local(stage:u32,hunter:u32,request:extern "C" fn(u32)->u32)->bool{
  let Some(f)=event(get(stage+0x38c),get(stage+0x390))else{return false};
  let hunter_vt=get::<u32>(hunter);
  let center=get::<[f32;3]>(hunter+0x40);
  let check=if hunter_vt==entry(0x1748534){entry(0x268b08)}
            else if hunter_vt==entry(0x17491bc){entry(0x2ae580)}else{return false};
  if get::<u32>(hunter_vt+0x378)!=check||
      !center.into_iter().all(|v|v.is_finite()&&v.abs()<100000.){return false}
  // Original event requests the transfer from anywhere on the active
  // deck; the GU adapter therefore checks capsule at the *actual* live
  // hunter, without editing hunter position or any continuous door.
  let back=Restore{slot:stage+0x38c,destination:2,deck:f.deck,row:f.row,prior:get(f.row+0x10)};
  put(f.row+0x10,center);
  put(stage+0x38c,f.carrier);
  let accepted=request(stage)==1;
  drop(back);
  accepted
 }
}

#[cfg(feature="original-collapse-development")]
pub(super) fn prepared(deck:u32,arrival:u32)->bool{dev::prepared(deck,arrival)}
#[cfg(not(feature="original-collapse-development"))]
pub(super) fn prepared(_deck:u32,_arrival:u32)->bool{false}
#[cfg(feature="original-collapse-development")]
pub(super) fn submit(id:AuditScope,f:extern "C" fn(u32)->u32)->bool{dev::submit(id,f)}
#[cfg(not(feature="original-collapse-development"))]
pub(super) fn submit(_id:AuditScope,_f:extern "C" fn(u32)->u32)->bool{false}
#[cfg(feature="original-collapse-development")]
pub(super) fn release(){dev::release()}
#[cfg(not(feature="original-collapse-development"))]
pub(super) fn release(){}

#[cfg(feature="formal-original-deck")]
pub(super) use dev::{camp_exit,submit_local};
