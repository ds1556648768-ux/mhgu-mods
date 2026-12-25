//! R46 local GPU handoff tracer. Reads actual game-owned state only.
//! Enabled explicitly with an existing R44 solo lease; not a transition or graphics hook.
use core::sync::atomic::{AtomicBool,AtomicU32,Ordering};
use mhgu_sdk::{service::on_game_thread,sync::Shared};
use crate::{SESSION_MAGIC,rd,runtime::entry,handoff::{self,AuditScope}};

const MAIN:&[u8]=b"arc\\stage\\m71d\\a02";
const MAIN_COUNT:u8=if cfg!(feature="formal-original-deck"){22}else{23};
fn ui_path(system:u32)->Option<&'static [u8]>{
 #[cfg(feature="formal-original-deck")]
 return match read::<u8>(system+165){
   1=>Some(br"eng\arc\stage\mapUI\m71d\a02_ui_eng"),
   7=>Some(br"chT\arc\stage\mapUI\m71d\a02_ui_chT"),
   8=>Some(br"chS\arc\stage\mapUI\m71d\a02_ui_chS"),
   _=>None,
 };
 #[cfg(not(feature="formal-original-deck"))]
 {let _=system;Some(br"jpn\arc\stage\mapUI\m71d\a02_ui_jpn")}
}
const NONE:u8=0;
const PENDING:u8=1;
const READY:u8=2;
const FAILED:u8=3;
const SHAPE:u8=4;
const DUPLICATE:u8=5;
#[derive(Clone,Copy,PartialEq,Eq)]
struct ArcState {status:u8,flags:u8,total:u8,children_ready:u8}
impl ArcState {
 const EMPTY:Self=Self{status:NONE,flags:0,total:0,children_ready:0};
 fn packed(self)->u32 {u32::from_le_bytes([self.status,self.flags,self.total,self.children_ready])}
}
#[derive(Clone,Copy)]
struct Queue {main:ArcState,ui:ArcState,count:u16,unknown_pending:bool}
impl Queue {
 const EMPTY:Self=Self{main:ArcState::EMPTY,ui:ArcState::EMPTY,count:0,unknown_pending:false};
 fn complete(self)->bool {
  self.main.status==READY && self.ui.status==READY &&
  self.main.total==MAIN_COUNT && self.ui.total==4 &&
  self.main.children_ready==MAIN_COUNT && self.ui.children_ready==4 && !self.unknown_pending
 }
}
#[derive(Clone,Copy)]
struct Trace{
 identity:Option<AuditScope>,scene:u32,
 observed:u32,scene_snapshot:u32,actor_snapshot:u32,
 queue:Queue,ready_seen:bool,advanced_to_six:bool,commit:u8,final_seen:bool,closed:u8,
 pixels:[u32;4],
}
impl Trace {
 const EMPTY:Self=Self{identity:None,scene:0,observed:0,scene_snapshot:0,actor_snapshot:0,
 queue:Queue::EMPTY,ready_seen:false,advanced_to_six:false,commit:0,final_seen:false,closed:0,pixels:[0;4]};
}
static TRACE:Shared<Trace>=Shared::new(Trace::EMPTY);
static INSTALLED:AtomicBool=AtomicBool::new(false);
fn read<T:Copy>(address:u32)->T { unsafe{rd(address)} }
fn flags(address:u32)->u32 {
 // Same Acquire read and 0x51 contract as team SDK weapon/resource.rs.
 unsafe{AtomicU32::from_ptr((address+0x50) as *mut u32)}.load(Ordering::Acquire)
}
fn native_archive(a:u32)->bool {
 a!=0 && read::<u32>(a)!=0 && read::<u32>(read::<u32>(a)+0x2c)==entry(0xb39f58)
}
fn eq_path(address:u32,s:&[u8])->bool {
 s.iter().enumerate().all(|(i,&x)|read::<u8>(address+i as u32)==x)&&read::<u8>(address+s.len()as u32)==0
}
fn spec(res:u32,count:u8)->ArcState {
 let f=flags(res);
 // On a worker, do not read rArchive details until successful Acquire readiness.
 let mut out=ArcState{status:PENDING,flags:f as u8,total:0,children_ready:0};
 if f&0x51==0{return out;}
 if f&0x51!=1 {out.status=FAILED;return out;}
 let n=read::<u32>(res+0x68);let p=read::<u32>(res+0x64);
 if n!=u32::from(count)||p==0 {out.status=SHAPE;return out;}
 out.status=READY;out.total=count;
 for i in 0..n {
  let child=read::<u32>(p+4*i);
  if child!=0 && flags(child)&0x51==1 {out.children_ready=out.children_ready.saturating_add(1);}
 }
 out
}
fn queue(system:u32)->Queue{
 let Some(ui)=ui_path(system)else{return Queue::EMPTY};
 let mgr=read::<u32>(entry(0x18571e8));if mgr==0{return Queue::EMPTY}
 let n=read::<u32>(mgr+0x40);
 let cap=read::<u32>(mgr+0x44);
 let list=read::<u32>(mgr+0x4c);
 if n>cap||cap>1024||list==0 {return Queue{unknown_pending:true,..Queue::EMPTY};}
 let mut result=Queue{count:n as u16,..Queue::EMPTY};
 for i in 0..n {
  let row=read::<u32>(list+4*i);
  if row==0 {result.unknown_pending=true;continue}
  let p=read::<u32>(row+4);
  if p==0 {result.unknown_pending=true;continue}
  if !native_archive(p) {result.unknown_pending=true;continue}
  let store=|a:&mut ArcState,count| {
   if a.status==NONE {*a=spec(p,count)}
   else{*a=ArcState{status:DUPLICATE,..ArcState::EMPTY};}
  };
  if eq_path(p+8,MAIN){store(&mut result.main,MAIN_COUNT)}
  else if eq_path(p+8,ui){store(&mut result.ui,4)}
  else if flags(p)&0x51!=1 {result.unknown_pending=true;}
 }
 result
}
fn observe(t:&mut Trace,s:AuditScope,scene:u32,post:bool){
 let [room,next,prev]=read::<[u8;3]>(s.system+0x49);
 let state=read::<u8>(scene+5);
 let stage_flags=read::<u32>(s.stage+0x1a4);
 let actor=read::<u8>(s.actor+0x1054);
 let hunter=read::<u8>(s.hunter+0x1054);
 let before_room=t.scene_snapshot as u8;let before_step=(t.scene_snapshot>>24)as u8;
 t.scene_snapshot=u32::from_le_bytes([room,next,prev,state]);
 t.actor_snapshot=u32::from_le_bytes([actor,hunter,s.phase,stage_flags as u8]);
 if room==1&&next==2&&matches!(state,4|5|6) {
  t.queue=queue(s.system);
  if !post&&state==5 {t.ready_seen=t.queue.complete();}
 }
 if post&&before_step==5&&state==6&&room==1&&next==2&&before_room==1 {
  t.advanced_to_six=t.ready_seen;
 }
 // Report 1: actual native latch, but no prior fully witnessed accept;
 // 2: the strict two-resource success was observed BEFORE native advance.
 if post&&room==2&&before_room==1&&t.commit==0{
  t.commit=if t.advanced_to_six&&s.phase>=2{2}else{1};
 }
 if room==2&&next==255&&prev==255&&actor==2&&hunter==2&&stage_flags==1&&t.commit==2{
  t.final_seen=true;
  for (j,a) in [s.hunter,s.actor].into_iter().enumerate(){
   let [x,_,z]=read::<[f32;3]>(a+0x40);
   t.pixels[j*2]=((x-583.0)*(240.0/15000.0)).to_bits();
   t.pixels[j*2+1]=((z-3298.0)*(240.0/15000.0)).to_bits();
  }
 }
}
#[unsafe(no_mangle)]
pub extern "C" fn shantien_final_audit_arm(abi:u32,actor:u32)->u32{
 if abi!=SESSION_MAGIC||!on_game_thread(){return 0}
 let Some(s)=handoff::owned_audit_scope(actor) else{return 0};
 if s.phase!=1||TRACE.with(|t|t.identity.is_some()){return 0}
 if !INSTALLED.load(Ordering::Acquire) {
  let base=entry(0);
  if read::<[u32;2]>(base+0x69fb68)!=[0xe92d4ff0,0xe28db01c]{return 0}
  if !INSTALLED.swap(true,Ordering::AcqRel){forge::install_hook!(base,watch_scene);}
 }
 TRACE.with(|t|*t=Trace{identity:Some(s),..Trace::EMPTY});1
}
#[forge::hook(offset=0x69fb68)]
unsafe fn watch_scene(scene:u32)->u32{
 let prior=TRACE.with(|t|*t);
 if !on_game_thread()||prior.closed!=0||scene==0||prior.scene!=0&&prior.scene!=scene {
  return original!(scene);
 }
 let Some(id)=prior.identity else {return original!(scene);};
 let Some(active)=handoff::owned_audit_scope(id.actor).filter(|s|s.same_session(id)) else {
  TRACE.with(|t|t.closed=1);return original!(scene);
 };
 TRACE.with(|t|{t.scene=scene;t.observed=t.observed.saturating_add(1);observe(t,active,scene,false)});
 let result=original!(scene);
 if let Some(after)=handoff::owned_audit_scope(id.actor).filter(|s|s.same_session(id)) {
  TRACE.with(|t|{if t.closed==0{observe(t,after,scene,true)}});
 } else {TRACE.with(|t|t.closed=1);}
 result
}
#[unsafe(no_mangle)]
pub extern "C" fn shantien_final_audit_read(abi:u32,actor:u32,field:u32)->u32{
 if abi!=SESSION_MAGIC||!on_game_thread(){return 0}
 TRACE.with(|t|{
  let Some(id)=t.identity else {return 0};
  if id.actor!=actor{return 0;}
  if t.closed==0&&!handoff::owned_audit_scope(actor).is_some_and(|s|s.same_session(id)){t.closed=1;}
  match field {
   1=>t.observed,2=>t.scene_snapshot,3=>t.actor_snapshot,
   4=>t.queue.main.packed(),5=>t.queue.ui.packed(),
   6=>u32::from(t.queue.count)|(u32::from(t.queue.unknown_pending)<<16),
   7=>u32::from(t.ready_seen)|(u32::from(t.advanced_to_six)<<1)|
      (u32::from(t.commit)<<8)|(u32::from(t.final_seen)<<16)|(u32::from(t.closed)<<24),
   8..=11=>t.pixels[(field-8)as usize],
   _=>0
  }
 })
}
#[unsafe(no_mangle)]
pub extern "C" fn shantien_final_audit_close(abi:u32,actor:u32)->u32{
 if abi!=SESSION_MAGIC||!on_game_thread(){return 0}
 TRACE.with(|t|{
  if t.identity.is_some_and(|s|s.actor==actor) {*t=Trace::EMPTY;1}else{0}
 })
}
