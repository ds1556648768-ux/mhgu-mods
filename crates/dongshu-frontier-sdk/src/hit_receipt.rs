//! Observations from the existing native monster-to-hunter settlement call.
use super::hunter::Life;
use mhgu_sdk::{monster::{context::MonsterContext,hit::HunterHit},service};

pub const NAME: &core::ffi::CStr = c"dongshu::FrontierNativeHitV1";
pub const MAGIC: u32 = u32::from_le_bytes(*b"FNH1");

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Action {
    pub group: u16,
    pub slot: u16,
    pub motion: u16,
    pub phase: u8,
    pub waiting: u8,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Recoil {
    pub count: u32,
    pub kind: u32,
    pub yaw: u32,
    pub result: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ContactPose {
    pub incoming_yaw: u16,
    pub hunter_yaw: u16,
    pub airborne: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Report {
    pub life: Life,
    pub owner: u32,
    pub owner_epoch: u32,
    pub row: u32,
    pub serial: u32,
    pub attack_generation: u32,
    pub native_result: u32,
    pub pose: ContactPose,
    pub flags: u32,
    pub evade_before: f32,
    pub hp_before: i16,
    pub hp_after: i16,
    pub before: Action,
    pub after: Action,
    pub recoil: Recoil,
}

pub type Listener = extern "C" fn(&Report);

#[repr(C)]
pub struct Api {
    pub watch: extern "C" fn(u32, u32, u32, u32, Listener) -> bool,
    pub contact: extern "C" fn(&Life, u32, u32, &ContactPose) -> bool,
}

pub fn api() -> Option<&'static Api> {
    unsafe { service::find_on_game_thread(NAME, MAGIC) }
}

/// Invoke from the team's monster hit callback with the previously admitted
/// hunter Life. A true return confirms correlation with pending, only.
pub fn capture(life: Life, ctx: &MonsterContext<'_>, hit: &HunterHit<'_>) -> bool {
    if life.hunter != hit.hunter().actor_address() {
        return false
    }
    api().is_some_and(|a| (a.contact)(&life, ctx.actor_address(), hit.hit_serial().into(), &ContactPose {
        incoming_yaw:hit.incoming_yaw(),hunter_yaw:hit.hunter_yaw(),
        airborne:u32::from(hit.is_hunter_airborne()),
    }))
}
