//! FRT1 lifecycle. Observers see copies on the game thread, never borrowed GU objects.
use super::runtime::{get,Actor};
use mhgu_sdk::{monster::{ActionId,context::MonsterContext},sync::Shared};
extern crate alloc;
use self::alloc::vec::Vec;

pub const SPAWN:u32=1;
pub const FRAME:u32=2;
pub const INTERRUPT:u32=4;
pub const AREA:u32=8;
pub const DEATH:u32=16;
pub const DESTROY:u32=32;
pub const CONTROL:u32=64;
pub const HIT:u32=128;
pub const RECEIPT:u32=256;
pub const INITIAL:u32=512;
#[repr(C)]
#[derive(Default,Clone,Copy)]
pub struct Sample{
    pub actor:u32,pub generation:u32,pub kind:u16,pub set_id:u16,pub revision:u8,
    pub group:u8,pub slot:u8,pub area:u8,pub controller:u16,pub local:u8,pub dead:u8,pub ended:u8,
}
#[repr(C)]
#[derive(Default,Clone,Copy)]
pub struct Event{
    pub flags:u32,pub previous:Sample,pub current:Sample,
    pub hunter:u32,pub serial:u32,
}
impl Event{pub fn has(&self,mask:u32)->bool{self.flags&mask!=0}}
pub type Observer=fn(&Event);
static LIST:Shared<Vec<Observer>>=Shared::new(Vec::new());
pub fn subscribe(f:Observer){
    LIST.with(|v|if !v.iter().any(|p|core::ptr::fn_addr_eq(*p,f)){v.push(f)});
}
pub fn unsubscribe(f:Observer){LIST.with(|v|v.retain(|p|!core::ptr::fn_addr_eq(*p,f)))}
pub(crate) fn client()->u32{core::ptr::addr_of!(LIST) as u32}
fn emit(e:Event){
    if e.flags==0{return}
    if e.has(DESTROY){super::media::retire(e.current.actor)}
    // Copy observers before callbacks. No callback runs under a registry lock.
    let single=LIST.with(|v|match v.len(){0=>Some(None),1=>Some(Some(v[0])),_=>None});
    match single{Some(Some(f))=>f(&e),None=>for f in LIST.with(|v|v.clone()){f(&e)},_=>{}}
}
fn observe(c:&MonsterContext,a:ActionId,flags:u32,hunter:u32,serial:u32){
    if let Some(api)=get(){
        let mut e=Event{flags,hunter,serial,..Default::default()};
        e.current.group=a.group;e.current.slot=a.slot;
        (api.observe)(client(),Actor::new(c),&mut e);
        emit(e);
    }
}
pub fn spawn(c:&MonsterContext){observe(c,c.current_action(),SPAWN,0,0)}
pub fn frame(c:&MonsterContext,a:ActionId){observe(c,a,FRAME,0,0)}
pub fn interrupted(c:&MonsterContext,a:ActionId){observe(c,a,INTERRUPT,0,0)}
pub fn area(c:&MonsterContext,from:u8,to:u8){
    if from!=to{observe(c,c.current_action(),AREA,from.into(),to.into())}
}
pub fn hit(c:&MonsterContext,hunter:u32,serial:u16){observe(c,c.current_action(),HIT,hunter,serial.into())}
pub fn receipt(actor:u32,hunter:u32,serial:u32){finish(actor,RECEIPT,hunter,serial)}
fn finish(actor:u32,flags:u32,hunter:u32,serial:u32){
    if let Some(api)=get(){
        let mut e=Event{flags,hunter,serial,..Default::default()};
        (api.finish)(client(),actor,&mut e);
        emit(e);
    }
}
pub fn destroy(actor:u32){finish(actor,DESTROY,0,0)}
