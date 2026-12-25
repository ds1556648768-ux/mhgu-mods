//! Private integration at the exact GU stock cannon interactions. Ordinary
//! ammunition and every nonmatching device run their original routines.
use core::sync::atomic::{AtomicBool,Ordering};
use mhgu_sdk::{service::on_game_thread,sync::Shared};
use crate::{binder,binder_pouch,native,rd,SESSION_MAGIC};

const ENABLE_COOKIE:u32=0x34338c4e;
const SOURCE_DECK:u32=343;
const GU_KIND:u32=0x1764e10; // true uShellSt004 runtime vtable
const STOCK_INVENTORY:u32=0x3015e0;
const NO_DEVICE:Device=Device{ptr:0,param:0,index:0,source:0};
const ANCHORS:[[f32;3];3]=[[7975.6,49.,7111.],[6469.,49.,9145.],[9481.,49.,9145.]];
#[derive(Clone,Copy)]
struct Device{ptr:u32,param:u32,index:u32,source:u32}
#[derive(Clone,Copy)]
struct Facility{actor:u32,hunter:u32,area:u32,lease:u32,stage:u32,devices:[Device;3],mount:u32,accepted:u32,rejected:u32}
const EMPTY:Facility=Facility{actor:0,hunter:0,area:255,lease:0,stage:0,devices:[NO_DEVICE;3],mount:0,accepted:0,rejected:0};
#[derive(Clone,Copy)]
struct Window{actor:u32,hunter:u32,lease:u32,device:u32,source:u32,armed:bool,used:bool}
static FACILITIES:Shared<Facility>=Shared::new(EMPTY);
static FIRING:Shared<Option<Window>>=Shared::new(None);
static ENABLED:AtomicBool=AtomicBool::new(false);
fn entry(off:u32)->u32{forge::mem::text_addr()+off}
fn stage()->u32{unsafe{rd(entry(0x18977a0))}}
fn nth(m:u32,n:u32)->u32{
 if m==0||n>7{return 0}
 let f:unsafe extern "C" fn(u32,u32)->u32=unsafe{core::mem::transmute(entry(0x5041a8))};
 unsafe{f(m,n)}
}
fn source(ptr:u32,area:u32)->Option<usize>{
 if ptr==0||unsafe{rd::<u32>(ptr)}!=entry(GU_KIND)||unsafe{rd::<u8>(ptr+0x1054)} as u32!=area{return None}
 let p=unsafe{rd::<[f32;3]>(ptr+64)};
 ANCHORS.iter().position(|a|p.into_iter().zip(*a).all(|(x,y)|(x-y).abs()<0.2))
}
fn active(s:Facility)->bool{
 s.actor!=0&&s.stage==stage()&&binder_pouch::in_use(s.actor)&&
 native::binder_scope(s.actor)==Some((s.lease,s.hunter,s.area))
}
fn validate(s:Facility,device:u32)->Option<Device>{
 if !active(s)||device==0{return None}
 let d=*s.devices.iter().find(|d|d.ptr==device)?;
 if nth(s.stage,d.index)!=device||source(device,s.area)? as u32+6!=d.source||
     unsafe{rd::<u32>(device+0x136c)}!=d.param||
     unsafe{rd::<u32>(device+0x15a8)}!=d.index{return None}
 Some(d)
}
pub(super) fn is_bound(actor:u32)->bool{FACILITIES.with(|s|s.actor==actor&&s.lease!=0)}
pub(super) fn release(lease:u32){
 FACILITIES.with(|s|if s.lease==lease{*s=EMPTY});
 FIRING.with(|w|{if w.is_some_and(|w|w.lease==lease){*w=None}});
}
#[unsafe(no_mangle)]
pub extern "C" fn shantien_binder_facility_enable(actor:u32,abi:u32,source_stage:u32,gate:u32)->u32{
 if !on_game_thread()||abi!=SESSION_MAGIC||source_stage!=SOURCE_DECK||gate!=ENABLE_COOKIE{return 0}
 let Some((lease,hunter,area))=native::binder_scope(actor)else{return 0};
 if !binder_pouch::in_use(actor){return 0}
 let m=stage();if m==0||FACILITIES.with(|s|s.lease!=0){return 0}
 let mut out=Facility{actor,hunter,area,lease,stage:m,..EMPTY};
 for index in 0..8{
  let ptr=nth(m,index);let Some(j)=source(ptr,area)else{continue};
  let param=unsafe{rd::<u32>(ptr+0x136c)};
  if out.devices[j].ptr!=0||unsafe{rd::<u32>(ptr+0x15a8)}!=index||param==0{return 0}
  out.devices[j]=Device{ptr,param,index,source:j as u32+6};
 }
 if out.devices.iter().any(|d|d.ptr==0){return 0}
 FACILITIES.with(|s|*s=out);
 if !ENABLED.swap(true,Ordering::AcqRel){
  let base=forge::mem::text_addr();
  forge::install_hook!(base,mount);
  forge::install_hook!(base,fire_action);
  forge::install_hook!(base,actor_pouch);
  forge::install_hook!(base,select_ammunition);
  forge::install_hook!(base,quest_input);
  crate::binder_hud::install();
  crate::binder_camera::install();
 }
 1
}
#[unsafe(no_mangle)]
pub extern "C" fn shantien_binder_facility_read(actor:u32,abi:u32,what:u32)->u32{
 if !on_game_thread()||abi!=SESSION_MAGIC{return 0}
 let s=FACILITIES.with(|s|*s);
 if s.actor!=actor||!active(s){return 0}
 match what{0=>s.mount,1=>s.accepted,2=>s.rejected,6..=8=>s.devices[(what-6)as usize].ptr,_=>0}
}
fn read_mount(hunter:u32)->u32{unsafe{rd::<u32>(hunter+0x32d0)}}
fn alias(hunter:u32)->bool{(unsafe{rd::<u16>(hunter+0x2520)})==binder_pouch::FIXTURE_ITEM}
fn physical_state(hunter:u32)->u8{unsafe{rd::<u8>(hunter+5)}}
fn u16_at(a:u32,off:u32)->u16{unsafe{rd::<u16>(a+off)}}
#[forge::hook(offset=0x2d9720)]
unsafe fn mount(hunter:u32,mode:u32)->u32{
 let s=FACILITIES.with(|s|*s);
 if s.hunter!=hunter||!active(s){return original!(hunter,mode)}
 let entering=physical_state(hunter)==0&&mode==0;
 let out=original!(hunter,mode);
 if entering {
  let ptr=read_mount(hunter);
  let seen=if physical_state(hunter)==1&&validate(s,ptr).is_some(){ptr}else{0};
  FACILITIES.with(|s|s.mount=seen);
 }else if read_mount(hunter)!=s.mount || !matches!(u16_at(hunter,0x250a),0x91|0x92|0x93){
  FACILITIES.with(|s|s.mount=0);
 }
 out
}
#[forge::hook(offset=0x2d9ad8)]
unsafe fn fire_action(hunter:u32)->u32{
 let s=FACILITIES.with(|s|*s);
 // Crucially all original items (including 1731) take an entirely unedited
 // branch. Only the privately owned test item opens the debit window.
 if s.hunter!=hunter || !binder_pouch::in_use(s.actor) || !alias(hunter){return original!(hunter)}
 if physical_state(hunter)!=0{return original!(hunter)}
 let ptr=read_mount(hunter);
 let Some(d)=validate(s,ptr)else{FACILITIES.with(|s|s.rejected=s.rejected.saturating_add(1));return 0};
 if s.mount!=ptr || u16_at(hunter,0x2506)!=1||u16_at(hunter,0x250a)!=0x93||
    unsafe{rd::<f32>(hunter+0x14b8)}!=0.||
    unsafe{rd::<u8>(ptr+0x15c4)}!=0{FACILITIES.with(|s|s.rejected=s.rejected.saturating_add(1));return 0}
 let vt=unsafe{rd::<u32>(hunter)};
 if vt==0||unsafe{rd::<u32>(vt+0x360)}!=entry(STOCK_INVENTORY){return 0}
 let started=FIRING.with(|w|if w.is_none(){
   *w=Some(Window{actor:s.actor,hunter,lease:s.lease,device:ptr,source:d.source,armed:true,used:false});true
 }else{false});
 if !started{return 0}
 // Original GU must still accept the input action, set its action state and
 // request its own consumption before any private shot is emitted.
 let r=original!(hunter);
 FIRING.with(|w|{w.take();});
 r
}
#[forge::hook(offset=0x28806c)]
unsafe fn actor_pouch(hunter:u32,item:u32,count:i32,flags:u32)->u32{
 let pending=FIRING.with(|w|{
   let q=w.as_mut()?;
   if q.hunter!=hunter||item!=u32::from(binder_pouch::FIXTURE_ITEM)||count!=-1||flags!=0||!q.armed{return None}
   let before=*q;q.used=true;Some(before)
 });
 let Some(w)=pending else{return original!(hunter,item,count,flags)};
 let s=FACILITIES.with(|s|*s);
 if w.used||s.actor!=w.actor||s.lease!=w.lease||s.mount!=read_mount(hunter)||
    validate(s,w.device).is_none_or(|d|d.source!=w.source){return 7}
 let serial=binder::next_receipt(w.lease);
 let mut native_status=7;
 let fired=binder_pouch::native_fire_using(w.actor,SESSION_MAGIC,serial,w.source,0,|_|{
   native_status=original!(hunter,item,count,flags);
 })==2;
 FACILITIES.with(|s|if fired{s.accepted=s.accepted.saturating_add(1)}else{s.rejected=s.rejected.saturating_add(1)});
 if fired{native_status}else{7}
}

/// GU gear-use selector. Preserve original logic for every other item and only
/// register the native ballista action response when the original proximity
/// record leads to this lease's actual staged shell, not an item-ID substitute.
#[forge::hook(offset=0x2f80f8)]
unsafe fn select_ammunition(hunter:u32,group:*mut u16,action:*mut u16,flags:*mut u16,
                            _direction:*mut u32,item:u32,option:*mut u16,node_out:*mut u32)->u32{
 if item!=u32::from(binder_pouch::FIXTURE_ITEM){
  return original!(hunter,group,action,flags,_direction,item,option,node_out)
 }
 let s=FACILITIES.with(|s|*s);
 if s.hunter!=hunter||!active(s)||group.is_null()||action.is_null()||flags.is_null()||
    option.is_null()||node_out.is_null()||binder_pouch::local_count(hunter)==0{return 0}
 let get:unsafe extern "C" fn(u32,u32)->u32=unsafe{core::mem::transmute(entry(0x2fad3c))};
 let visible:unsafe extern "C" fn(u32)->u32=unsafe{core::mem::transmute(entry(0x319244))};
 let in_range:unsafe extern "C" fn(u32,*const f32)->u32=unsafe{core::mem::transmute(entry(0x319278))};
 let mode:unsafe extern "C" fn(u32,u32)->u32=unsafe{core::mem::transmute(entry(0x2a9f30))};
 let n=unsafe{get(hunter,8)};
 let m: u32=unsafe{rd(entry(0x1889ec0))};
 let find:unsafe extern "C" fn(u32,u32,*const f32,u32)->u32=unsafe{core::mem::transmute(entry(0x31b1ac))};
 if m==0||n==0||unsafe{find(m,s.area,(hunter+64)as *const f32,8)}!=n{return 0}

 if n==0||unsafe{rd::<u32>(n+100)}!=8||unsafe{rd::<u8>(n+0x55)} as u32!=s.area||
    unsafe{visible(n)}!=1||unsafe{in_range(n,(hunter+64)as *const f32)}!=1{return 0}
 let id=unsafe{rd::<u8>(n+0x58)} as u32;
 let Some(d)=s.devices.iter().copied().find(|d|validate(s,d.ptr).is_some()&&
       unsafe{rd::<u32>(d.ptr+0x15a4)}==id)else{return 0};
 let p=unsafe{rd::<[f32;3]>(n+4)};
 let v=unsafe{rd::<[f32;3]>(hunter+64)};
 let a=ANCHORS[(d.source-6)as usize];
 if !v.into_iter().all(f32::is_finite)||!p.into_iter().zip(a).all(|(x,y)|(x-y).abs()<0.2)||
    v.into_iter().zip(a).map(|(x,y)|(x-y)*(x-y)).sum::<f32>()>180.*180.||
    unsafe{rd::<u8>(d.ptr+0x15c4)}!=0||unsafe{mode(hunter,id)}!=0{return 0}
 // Matches the original single-player selector branch 0x2f902c exactly.
 unsafe{group.write(1);action.write(0x91);flags.write(0x0c);option.write(0);node_out.write(n);}
 1
}
/// GU player common input update after the sPad native sampling.
#[forge::hook(offset=0x2a79cc)]
unsafe fn quest_input(hunter:u32)->u32{
 let out=original!(hunter);
 let s=FACILITIES.with(|s|*s);
 if hunter==s.hunter&&active(s){
   crate::binder_pull::native_input(s.actor,s.hunter,s.lease);
 }
 out
}
