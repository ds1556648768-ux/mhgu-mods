//! Map BGM selection within the bank already loaded by GU.
use mhgu_sdk::service;

pub const NAME: &core::ffi::CStr = c"dongshu::MapBgmV1";
pub const MAGIC: u32 = u32::from_le_bytes(*b"MBG1");
pub const MAX_CUES: usize = 4;

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Key {
    pub quest: u32,
    pub logical_map: u32,
    pub night: u32,
    pub carrier: u32,
    pub area: u32,
    pub original: u32,
}

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Cue {
    pub request: u32,
    pub kind: u32,
    pub tracks: u32,
    pub wave: u32,
}

impl Cue {
    pub const EMPTY: Self = Self { request: 0, kind: 0, tracks: 0, wave: 0 };
}

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Rule {
    pub key: Key,
    pub stream_mode: u32,
    pub cue_count: u32,
    pub cues: [Cue; MAX_CUES],
}

/// Called synchronously on the game thread after Runtime verifies the loaded
/// bank and its registered cue rows. Return original or one verified request.
pub type Select = extern "C" fn(&Key) -> u32;

#[repr(C)]
pub struct Api {
    pub register: extern "C" fn(&Rule, Select) -> bool,
    pub unregister: extern "C" fn(&Key, Select) -> bool,
}

pub fn api() -> Option<&'static Api> {
    unsafe { service::find_on_game_thread(NAME, MAGIC) }
}
