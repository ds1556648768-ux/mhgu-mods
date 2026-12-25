//! dongshu-Frontier SDK for GU 1.4 ARM32. Consumer bindings only.
#![allow(dead_code)]
pub mod runtime;
pub mod monster;
pub mod ai;
pub mod world;
pub mod status;
pub mod media;
pub mod map_audio;
pub mod stage;
pub mod motion_clock;
pub mod hunter;
pub mod hit_receipt;
pub mod contact;
pub mod skills;
pub mod weapon;
use mhgu_sdk::service;

pub fn contacts() -> Option<&'static contact::Api> {
    unsafe { service::find_on_game_thread(contact::NAME,contact::MAGIC) }
}
pub fn coordinator() -> Option<&'static contact::Coordinator> {
    unsafe { service::find_on_game_thread(contact::COORD,contact::COORD_MAGIC) }
}
pub fn skill_api() -> Option<&'static skills::Api> {
    // Check only the common header before interpreting the function table.
    unsafe { versioned(skills::NAME, skills::MAGIC, 1, false) }
}
unsafe fn versioned<T>(name:&'static core::ffi::CStr, magic:u32, version:u32, size_first:bool) -> Option<&'static T> {
    let header=unsafe {service::find_on_game_thread::<[u32;2]>(name,magic)}?;
    let [v,n]=if size_first {[header[1],header[0]]} else {*header};
    if v!=version || (n as usize)<core::mem::size_of::<T>() {return None}
    unsafe {service::find_on_game_thread::<T>(name,magic)}
}

const _:()={
    use core::mem::{size_of,offset_of};
    assert!(size_of::<usize>()==4);
    assert!(size_of::<hunter::Api>()==44);
    assert!(size_of::<contact::Api>()==12 && size_of::<contact::Coordinator>()==4);
    assert!(size_of::<contact::Life>()==16 && offset_of!(contact::Contact,contact_seq)==16);
    assert!(size_of::<skills::Api>()==32 && offset_of!(skills::Api,trigger)==28);
    assert!(size_of::<skills::Grant>()==12 && size_of::<skills::SkillState>()==80);
    assert!(offset_of!(skills::SkillState,multiplier_bps)==68);
};

pub mod crystal;
pub mod network;
pub mod performance;
pub mod origin;
pub mod arena;
pub mod predation;
pub mod emc;
pub mod transition;

pub mod lifecycle;
pub mod visual_clock;
pub mod archive_preload;
