//! Standalone ARM32 Forge example. Request this mode from a local quest event.
#![no_std]

use mhgu_sdk::{
    character::Character,
    weapon::{
        controller::{self, ControllerGroup, ExitReason, HunterController},
        style::{Input, action},
    },
};

static GROUP: ControllerGroup = ControllerGroup::new(u32::from_le_bytes(*b"DEMO"), 10);
static MODE: HunterController = HunterController {
    slot: 0x8102,
    packet_group: 0x8102,
    enter: Some(enter),
    resume: Some(enter),
    ..HunterController::new(&GROUP, 1, update, exit)
};

unsafe extern "C" fn enter(actor: u32, _peer: bool, value: u16) -> bool {
    if value != 1 {
        return false;
    }
    unsafe {
        if action::play_motion(actor, 5003, 0., 4.).is_none() {
            return false;
        }
        action::start_weapon_state(actor);
    }
    true
}

unsafe extern "C" fn update(actor: u32, _input: &Input) -> u32 {
    if unsafe { Character::from_raw(actor) }
        .is_none_or(|character| character.motion_frame().complete())
    {
        controller::FINISH
    } else {
        0
    }
}

unsafe extern "C" fn exit(_actor: u32, _reason: ExitReason) {
    // No resources retained. On Retired the actor is only an identity.
}

/// # Safety
/// Call for a live local quest hunter on the game thread.
pub unsafe fn request(actor: u32) -> bool {
    unsafe { MODE.start(actor, 1) }
}

extern "C" fn install() {
    if !unsafe { MODE.register() } {
        forge::log::prelude::error!("Controller group, slot or packet group unavailable");
    }
}

#[forge::entry]
fn start() {
    controller::when_ready(install);
}
