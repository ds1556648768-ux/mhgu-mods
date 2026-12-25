use core::ffi::CStr;
pub const NAME:&CStr=c"dongshu::FrontierSkillsV1";
pub const MAGIC:u32=u32::from_le_bytes(*b"FSK1");
#[repr(C)]
#[derive(Clone,Copy)]
pub struct Grant {pub tree:u32,pub level:i32,pub frames:u32}
#[repr(C)]
#[derive(Clone,Copy,Default)]
pub struct SkillState {
    pub tree:u32,pub flags:u32,pub equipped_points:i32,pub equipped_level:i32,pub granted_level:i32,
    pub effective_level:i32,pub rank:u32,pub progress:u32,pub remaining_frames:u32,pub auxiliary_frames:u32,
    pub grant_frames:u32,pub attack:i32,pub defense:i32,pub affinity:i32,pub critical_add_bps:i32,
    pub physical_zone:i32,pub element_zone:i32,pub multiplier_bps:u32,pub parameter:i32,pub auxiliary:i32,
}
#[repr(C)]
pub struct Api {
    pub version:u32,pub size:u32,
    pub open_source:unsafe extern "C" fn(*mut u32)->u32,
    pub close_source:extern "C" fn(u32)->u32,
    pub set_group:unsafe extern "C" fn(u32,u32,*const Grant,u32)->u32,
    pub revoke_group:extern "C" fn(u32,u32)->u32,
    pub query:unsafe extern "C" fn(u32,u32,u32,u32,*mut SkillState)->u32,
    pub trigger:extern "C" fn(u32,u32,u32,u32)->u32,
}
