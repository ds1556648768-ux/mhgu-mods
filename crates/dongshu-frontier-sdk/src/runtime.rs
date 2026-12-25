//! Frozen Frontier Runtime v1 table. Calls are synchronous on the GU game thread.
//! Only actor addresses and hit serials cross the module boundary.
use super::{hunter,crystal::Policy,performance::Loop};
use mhgu_sdk::{particle,service,monster::{context::MonsterContext,world::WorldAttack}};
pub const NAME:&core::ffi::CStr=c"dongshu::RuntimeV1";
pub const MAGIC:u32=u32::from_le_bytes(*b"FRT1");
pub const VERSION:u32=1;
#[repr(C)]
#[derive(Clone,Copy,Default)]
pub struct Shot{pub id:u32,pub at:[f32;3],pub yaw:u16,pub life:u32,pub speed:f32,pub multiplier:f32}
#[repr(transparent)]
#[derive(Clone,Copy)]
pub struct Actor<'a>(u32,core::marker::PhantomData<&'a ()>);
impl<'a> Actor<'a>{
    pub(crate) fn new(ctx:&'a MonsterContext<'_>)->Self{Self(ctx.actor_address(),core::marker::PhantomData)}
    pub fn address(self)->u32{self.0}
}
#[repr(C)]
pub struct Api{
    pub version:u32,pub size:u32,
    pub spawn:extern "C" fn(Actor<'_>,&WorldAttack,u16)->u32,
    pub keep:extern "C" fn(Actor<'_>,u32,&[f32;3],bool)->bool,
    pub cancel:extern "C" fn(Actor<'_>,u32),
    pub step:extern "C" fn(Actor<'_>,&mut Shot,u32),
    pub steps:extern "C" fn(&mut f32,f32)->u32,
    pub distance:extern "C" fn(f32,f32,f32)->f32,
    pub inside:extern "C" fn(&[f32;3],&[f32;3],f32,f32)->bool,
    pub exposure:extern "C" fn(&mut f32,f32,f32,bool)->i32,
    pub watch:extern "C" fn(particle::OnRelease)->bool,
    pub stop:unsafe extern "C" fn(u32),
    pub pose:unsafe extern "C" fn(u32,&[f32;3],&[u16;3]),
    pub fx_begin:extern "C" fn()->u32,
    pub fx_claim:unsafe extern "C" fn(u32,u32,u32,u32),
    pub fx_alive:extern "C" fn(u32,u32)->bool,
    pub fx_drop:extern "C" fn(u32,u32),
    pub fx_retire:extern "C" fn(u32,u32),
    pub fx_pose:extern "C" fn(u32,u32,&[f32;3],&[u16;3]),
    pub music:extern "C" fn(u32,u32,u32,u32,u32,bool)->u32,
    pub loop_cue:unsafe extern "C" fn(*const Loop,u32,u8,u8,bool,bool)->u32,
    pub cue_due:extern "C" fn(f32,f32,f32,bool)->bool,
    pub audio_window:extern "C" fn(u8,u16,u16,f32,u32,&mut f32)->u8,
    pub send:extern "C" fn(Actor<'_>,&[u32;4])->bool,
    pub credit:extern "C" fn(Actor<'_>,u8)->bool,
    pub sequence:extern "C" fn()->u32,
    pub issue:extern "C" fn(u32)->u16,
    pub accept:extern "C" fn(u32,Actor<'_>,u16)->bool,
    pub forget:extern "C" fn(u32),
    pub hit:extern "C" fn(u32,u32,u16),
    pub retire:extern "C" fn(u32,&mut [u32;2]),
    pub settle:extern "C" fn(u32,u32,u16,&hunter::Event,bool,bool)->u8,
    pub ready:extern "C" fn()->bool,
    pub probe:extern "C" fn(&hunter::Life,&hunter::Event,&hunter::Rule,&Policy)->hunter::Protection,
    pub review:extern "C" fn(&hunter::Receipt,&hunter::Protection,&Policy)->bool,
    pub report:extern "C" fn(&hunter::Receipt,&hunter::Protection),
    pub clear:extern "C" fn(hunter::Life),
    pub update:extern "C" fn(&hunter::HunterStep,&Policy,bool,&mut hunter::CrystalCompletion)->bool,
    pub observe:extern "C" fn(u32,Actor<'_>,&mut super::lifecycle::Event),
    pub finish:extern "C" fn(u32,u32,&mut super::lifecycle::Event),
    pub transfer:extern "C" fn(u32,Actor<'_>,u32,&mut super::network::Transfer)->bool,
}
pub fn get()->Option<&'static Api>{
    if !service::on_game_thread(){return None}
    use core::sync::atomic::{AtomicPtr,Ordering};
    static FOUND:AtomicPtr<Api>=AtomicPtr::new(core::ptr::null_mut());
    if let Some(p)=unsafe{FOUND.load(Ordering::Acquire).as_ref()}{return Some(p)}
    let h=unsafe{service::find_on_game_thread::<[u32;2]>(NAME,MAGIC)}?;
    if h[0]!=VERSION || h[1]<core::mem::size_of::<Api>() as u32{return None}
    let api=unsafe{service::find_on_game_thread::<Api>(NAME,MAGIC)}?;
    FOUND.store(core::ptr::from_ref(api).cast_mut(),Ordering::Release);
    Some(api)
}
const _:()={
    assert!(core::mem::offset_of!(Api,observe)==152);
    assert!(core::mem::size_of::<super::lifecycle::Sample>()==24);
    assert!(core::mem::size_of::<super::lifecycle::Event>()==60);
    assert!(core::mem::size_of::<super::network::Transfer>()==56);
    assert!(core::mem::size_of::<Api>()==164);
    assert!(core::mem::size_of::<Shot>()==32);
    assert!(core::mem::size_of::<WorldAttack>()==32);
};

// Monster readiness and FRT1 readiness have independent load orders.
// Only startup callbacks live here. No hunter, monster or borrow is retained.
extern crate alloc;
type Init=extern "C" fn();
#[repr(C)]
struct Queue{enqueue:extern "C" fn(Init),drain:extern "C" fn()}
const PENDING:&core::ffi::CStr=c"dongshu::RuntimeStartupV1";
const QUEUE:u32=u32::from_le_bytes(*b"FRQ1");
static WAIT:mhgu_sdk::sync::Shared<alloc::vec::Vec<Init>>=mhgu_sdk::sync::Shared::new(alloc::vec::Vec::new());
extern "C" fn enqueue(init:Init){
    WAIT.with(|list|if !list.iter().any(|f|core::ptr::fn_addr_eq(*f,init)){list.push(init)});
}
extern "C" fn drain(){
    for init in WAIT.with(core::mem::take){init()}
}
static LOCAL:Queue=Queue{enqueue,drain};
pub fn defer(init:Init)->bool{startup(init).is_some()}
pub fn startup(init:Init)->Option<&'static str>{
    if get().is_some(){return None}
    if !service::on_game_thread(){return Some("off game thread")}
    if unsafe{service::find_on_game_thread::<[u32;2]>(NAME,MAGIC)}.is_some(){return Some("incompatible FRT1 table")}
    unsafe{
        if let Some(q)=service::find_on_game_thread::<Queue>(PENDING,QUEUE){(q.enqueue)(init)}
        else if service::publish(PENDING,QUEUE,&LOCAL){enqueue(init)}
        else{return Some("startup queue unavailable")}
    }
    Some("waiting for frontier_combat_runtime.nro")
}
pub fn finish_startup(){
    if get().is_some() && let Some(q)=unsafe{service::find_on_game_thread::<Queue>(PENDING,QUEUE)}{(q.drain)()}
}
