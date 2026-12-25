pub const NAME:&core::ffi::CStr=c"GUHunterContactV1";
pub const MAGIC:u32=u32::from_le_bytes(*b"HCM1");
#[repr(C)]
#[derive(Clone,Copy,PartialEq,Eq)]
pub struct Life{pub quest_epoch:u32,pub actor_epoch:u32,pub actor_key:u32,pub gu_species:u16}
#[repr(C)]
#[derive(Clone,Copy)]
pub struct Contact{
 pub life:Life,pub contact_seq:u64,pub accepted_queue_amount:u32,
 pub gu_part:u32,pub hunter_slot:u8, // 255 unavailable
 pub source_category:u8, // 1 melee, 2 bowgun, 3 bow, 0 unknown (roster-verified direct only)
 pub element_channel:u16, // raw mask, 65535 unknown
 pub physical:f32,pub elemental:f32, // NaN absent
 pub outcome:u32, // 0 unknown, 1 classified, 2 reserved for proven non-wearing
}
pub type Listener=extern "C" fn(Contact);
#[repr(C)]
pub struct Api{
 pub bind:extern "C" fn(Life,Listener)->bool,
 pub retire:extern "C" fn(Life)->bool,
 pub end:extern "C" fn(u32)->bool,
}

pub const COORD:&core::ffi::CStr=c"GUContactCoordinatorV1";
pub const COORD_MAGIC:u32=u32::from_le_bytes(*b"HQC1");
#[repr(C)]
pub struct Coordinator{pub start:extern "C" fn(u32)->u32}
