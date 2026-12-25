//! Same native GU test pouch and gather pool, wired to R35's scoped deck
//! course. No user game hook, public facility, save, or guessed source yield.
use mhgu_sdk::{
    gather::{GatherDropRow, GatherKind, GatherNodeHandle, GatherNodeSpec},
    item::{ItemDefinition,ItemRegistry,ItemRowData,ItemText},
    service::on_game_thread, sync::Shared,
};
use crate::{binder,native,rd,SESSION_MAGIC};

const SRC_ITEM:u16=6638;
pub(super) const FIXTURE_ITEM:u16=0x7efa; // R4 offline sentinel. Never register via Forge init.
const FIXTURE_PROOF:u32=0x34337b1d;
const STOCK_MAX:u32=10; // same HD row, confirmed by source 10a96720
const PICKUP:[f32;3]=[8396.,20.,10434.];
// This fixture intentionally uses quantity=1 and 16 interactions. Neither
// is a claim about the source pickup amount or t=FF source node exhaustion.
const ROWS:[GatherDropRow;2]=[GatherDropRow::new(100,1,FIXTURE_ITEM),GatherDropRow::END];
#[derive(Clone,Copy)]
struct Ledger { actor:u32, hunter:u32, room:u32, lease:u32, pouch:u32, node:GatherNodeHandle, handle:u32 }

static LEDGER:Shared<Option<Ledger>>=Shared::new(None);
fn native_entry(offset:u32)->u32 {forge::mem::text_addr()+offset}
fn pouch()->u32 {unsafe{rd(native_entry(0x18584b8))}}
fn gather_manager()->u32 {unsafe{rd(native_entry(0x1889ec0))}}
fn count(value:u32)->u32 {
 let f:unsafe extern "C" fn(u32,u32)->u32=unsafe{core::mem::transmute(native_entry(0x19c21c))};
 unsafe{f(value,u32::from(FIXTURE_ITEM))}
}
pub(super) fn local_count(hunter:u32)->u32 {
 let f:unsafe extern "C" fn(u32,u32)->u32=unsafe{core::mem::transmute(native_entry(0x28813c))};
 unsafe{f(hunter,u32::from(FIXTURE_ITEM))}
}
fn add(value:u32,change:i32)->u32 {
 let f:unsafe extern "C" fn(u32,u32,i32,u32)->u32=unsafe{core::mem::transmute(native_entry(0x19bbe8))};
 unsafe{f(value,u32::from(FIXTURE_ITEM),change,0)}
}
fn approved(l:Ledger,actor:u32)->bool{
 l.actor==actor&&pouch()==l.pouch&&native::binder_owner_scope(actor)==Some((l.lease,l.hunter,l.room))
}
fn read(actor:u32)->Option<Ledger>{
 let l=LEDGER.with(|l|*l)?;
 approved(l,actor).then_some(l)
}
pub(super) fn in_use(actor:u32)->bool{LEDGER.with(|v|v.is_some_and(|v|v.actor==actor))}
pub(super) fn should_purge(actor:u32,lease:u32)->bool{
 let l=LEDGER.with(|l|*l);
 l.is_some_and(|l|l.lease==lease&&!approved(l,actor))
}
pub(super) fn release(lease:u32) {
 let l=LEDGER.with(|l|{if l.is_some_and(|s|s.lease==lease){l.take()}else{None}});
 let Some(l)=l else{return};
 l.node.unregister();
 // A new quest / character may already have provided another bag. Never
 // dereference an old bag or clear any non-fixture item. In a stable local
 // bag, remove only our isolated article using the real signed engine path.
 if pouch()==l.pouch {
   let n=count(l.pouch);
   if n>0&&n<=STOCK_MAX{let _=add(l.pouch,-(n as i32));}
 }
}
#[unsafe(no_mangle)]
pub extern "C" fn shantien_binder_lab_open(actor:u32,abi:u32,sandbox:u32)->u32 {
 if !on_game_thread()||abi!=SESSION_MAGIC||sandbox!=FIXTURE_PROOF||
    LEDGER.with(|l|l.is_some()) {return 0}
 let Some((lease,hunter,room))=native::binder_scope(actor)else{return 0};
 let p=pouch();
 if p==0||gather_manager()==0||binder::read(actor,abi,0)==0||
    binder::read(actor,abi,1)!=0||count(p)!=0||
    unsafe{rd::<u32>(hunter+0x13cc)}!=1{return 0}
 let Some(reg)=ItemRegistry::current()else{return 0};
 if !reg.is_available(FIXTURE_ITEM){return 0}
 let mut row=ItemRowData::material(FIXTURE_ITEM,4,0,30,11);
 row.max_carry=STOCK_MAX as u8;
 row.show_window=true; // Native GU in-quest selector. Neither original ammo row is changed.
 let item=ItemDefinition{data:row,name:ItemText::Localized([None,Some(c"Shantien Binder Ammo"),None,None,None,None,None,Some(c"天翔龍拘束彈"),Some(c"天翔龙束缚弹")]),
     description:ItemText::Single(c"Dedicated Shantien cannon ammunition. Cloud development only.")};
 if reg.register(&item).is_err(){return 0}
 let spec=GatherNodeSpec{area:room as u8,position:PICKUP,radius:200.,height:120.,count:16,
    lifetime_frames:-1.,kind:GatherKind::Carve,drops:&ROWS};
 let Some(node)=GatherNodeHandle::spawn(&spec)else{return 0};
 let handle=u32::from(node.raw() as u16)+1;
 let v=Ledger{actor,hunter,room,lease,pouch:p,node,handle};
 LEDGER.with(|l|*l=Some(v));1
}
#[unsafe(no_mangle)]
pub extern "C" fn shantien_binder_lab_read(actor:u32,abi:u32,what:u32)->u32{
 if !on_game_thread()||abi!=SESSION_MAGIC{return 0}
 let Some(l)=read(actor)else{return 0};
 match what {0=>l.handle,1=>u32::from(FIXTURE_ITEM),2=>local_count(l.hunter),_=>0}
}
fn lottery(l:Ledger)->Option<u8>{
 if !l.node.is_active(){return None}
 let m=gather_manager();
 if m==0{return None}
 let get_node:unsafe extern "C" fn(u32,i32)->u32=unsafe{core::mem::transmute(native_entry(0x31b16c))};
 let select:unsafe extern "C" fn(u32,*mut u16,*mut u8)->u32=unsafe{core::mem::transmute(native_entry(0x319318))};
 let node=unsafe{get_node(m,l.node.raw().into())};
 if node==0{return None}
 let mut id=0;let mut n=0;
 (unsafe{select(node,&mut id,&mut n)}==1&&id==FIXTURE_ITEM&&n==1).then_some(n)
}
#[unsafe(no_mangle)]
pub extern "C" fn shantien_binder_lab_gather(actor:u32,abi:u32,serial:u32)->u32{
 if !on_game_thread()||abi!=SESSION_MAGIC{return 0}
 let Some(l)=read(actor)else{return 0};
 let b=local_count(l.hunter);
 if b!=count(l.pouch)||b>=STOCK_MAX{return 0}
 // Validate geometry and ticket prior to the native chance/award. Scope and
 // node guard are live; the actual gather phase/input remains an opt-in
 // fixture invocation, not a GU A-button wrapper.
 if binder::reserve(actor,abi,serial,u32::from(SRC_ITEM),0,0,b)==0{return 0}
 if let Some(n)=lottery(l){let _=add(l.pouch,i32::from(n));}
 let out=local_count(l.hunter);
 binder::commit(actor,abi,serial,u32::from(SRC_ITEM),out)
}
#[unsafe(no_mangle)]
pub extern "C" fn shantien_binder_lab_fire(actor:u32,abi:u32,serial:u32,facility:u32,aim:i32)->u32{
 if crate::binder_facility::is_bound(actor){return 0}
 native_fire(actor,abi,serial,facility,aim)
}
pub(super) fn native_fire(actor:u32,abi:u32,serial:u32,facility:u32,aim:i32)->u32{
 native_fire_using(actor,abi,serial,facility,aim,|pouch|{let _=add(pouch,-1);})
}
pub(super) fn native_fire_using(actor:u32,abi:u32,serial:u32,facility:u32,aim:i32,debit:impl FnOnce(u32))->u32{
 if !on_game_thread()||abi!=SESSION_MAGIC||!(6..=8).contains(&facility){return 0}
 let Some(l)=read(actor)else{return 0};
 let b=local_count(l.hunter);
 if b==0||b>STOCK_MAX||b!=count(l.pouch){return 0}
 if binder::reserve(actor,abi,serial,u32::from(SRC_ITEM),facility,aim,b)==0{return 0}
 debit(l.pouch);
 let out=local_count(l.hunter);
 let outcome=binder::commit(actor,abi,serial,u32::from(SRC_ITEM),out);
 // Restore only this private item if its native debit was observed but
 // dispatch failed. Ordinary ammo and other bag entries never participate.
 if outcome!=2&&out+1==b {let _=add(l.pouch,1);}
 outcome
}
