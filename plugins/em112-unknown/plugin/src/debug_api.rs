use core::ffi::CStr;
pub const NAME: &CStr = c"dongshu::Unknown23605DebugHudV1";
pub const MAGIC:u32 = u32::from_le_bytes(*b"UHD1");
pub const NONE:u32 = u32::MAX;
pub const ADMITTED:u32=1;
pub const WAIT:u32=2;
pub const NATIVE:u32=4;
pub const HIDDEN:u32=8;
#[repr(C)]
#[derive(Clone,Copy)]
pub struct Snapshot {
    pub actor:u32, pub phase:u32, pub source:u32, pub raw_source:u32,
    pub macro_id:u32, pub pc:u32, pub action:u32, pub segment:u32,
    pub expected:u32, pub actual:u32, pub start:u32, pub handoff:u32,
    pub sample:f32, pub flags:u32,
}
impl Snapshot {
    pub const EMPTY:Self=Self{actor:0,phase:0,source:NONE,raw_source:NONE,macro_id:NONE,pc:NONE,action:NONE,
        segment:NONE,expected:NONE,actual:NONE,start:0,handoff:NONE,sample:0.,flags:HIDDEN};
}
#[repr(C)]
pub struct Api { pub receive: unsafe extern "C" fn(*const Snapshot) }
