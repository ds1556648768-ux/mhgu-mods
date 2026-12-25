//! Optional native GU ordinary *batch*, read-only, not interchangeable with MSD1::Event.
use super::context::MonsterContext;
use super::abi::Scope;
use crate::service;
pub const MAGIC:u32=u32::from_le_bytes(*b"MSB1");
pub const MAX_CONTRIBUTIONS:usize=32;
#[derive(Clone,Copy,Default)]
#[repr(C)]pub struct Contribution{
 pub sequence:u64,pub actor:u32,pub part:u32,pub requested:i32,pub admitted:i32,pub mode:i32,
 pub source_actor:u32,pub source_generation:u32,pub source_slot:u32,
}
#[derive(Clone,Copy,Default)]
#[repr(C)]pub struct Event{
 pub scope:Scope,pub sequence:u64,pub count:u32,pub before:u32,pub hp:u32,pub maximum:u32,
 pub total:u32,pub _reserved:u32,pub contributions:[Contribution;MAX_CONTRIBUTIONS]
}
#[repr(C)]pub struct Api{
 pub watch:extern "C" fn(&MonsterContext<'_>,&Scope)->bool,
 pub pop:extern "C" fn(&MonsterContext<'_>,&Scope,&mut Event)->bool,
 pub forget:extern "C" fn(&Scope)->bool,
 pub gaps:extern "C" fn(&MonsterContext<'_>,&Scope,&mut u32)->bool,
}
pub fn get()->Option<&'static Api>{
 unsafe{service::find_on_game_thread(c"mhgu::MonsterSettledBatchV1",MAGIC)}
}
const _:()=assert!(core::mem::size_of::<Scope>()==24 && core::mem::size_of::<Contribution>()==40 &&
 core::mem::size_of::<Event>()==1336 && core::mem::size_of::<Api>()==16);
