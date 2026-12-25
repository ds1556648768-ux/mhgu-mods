//! Exact shared RNP1 native quest transport; no duplicate packet hooks.
#[derive(Clone,Copy,Default)]
#[repr(C)] pub(super) struct QuestScope{pub quest:u32,pub generation:[u32;4],pub departed:u8,pub loaded:u8,pub local:u8,pub authority:u8}
#[repr(C)] pub(super) struct Record{pub scope:QuestScope,pub sender:u32,pub sender_generation:u32,pub channel:u32,pub words:[u32;5],pub sender_slot:u8,pub sender_area:u8,pub reserved:u16}
#[repr(C)] pub(super) struct Rnp{pub scope:extern "C" fn(&mut QuestScope)->bool,pub bind:extern "C" fn(u32,extern "C" fn(&Record))->bool,pub send:extern "C" fn(u8,u32,&[u32;5])->bool}
const _:()={assert!(core::mem::size_of::<QuestScope>()==24);assert!(core::mem::size_of::<Record>()==60);};
pub(super) fn rnp()->Option<&'static Rnp>{unsafe{mhgu_sdk::service::find_on_game_thread(c"mhgu::QuestPeerTransportV1",u32::from_le_bytes(*b"RNP1"))}}
