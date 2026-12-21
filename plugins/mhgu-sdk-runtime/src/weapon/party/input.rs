//! GU 1.4 asks whether this is the human in many unrelated places. The
//! four calls below only guard command directory setup, binding and evaluation.
//! Never set +5068. Camera, save, feedback and packet checks keep GU ownership.
use super::{Role, SLOTS, find};
use crate::gu::{gu, read, set};
use core::{
    ffi::c_void,
    sync::atomic::{AtomicU8, Ordering},
};
use mhgu_sdk::hunter::party::{Member, Sample};

static mut PLAYER: *const c_void = core::ptr::null();
static mut POLL: *const c_void = core::ptr::null();

// Capture the original ARM caller before any Rust prologue or Forge context call.
core::arch::global_asm!(
    ".syntax unified",
    ".arm",
    ".text",
    ".align 2",
    ".global mhgu_check_control",
    ".hidden mhgu_check_control",
    ".hidden mhgu_player_or_controlled",
    ".type mhgu_check_control,%function",
    "mhgu_check_control:",
    "mov r1,lr",
    "b mhgu_player_or_controlled",
);
unsafe extern "C" {
    fn mhgu_check_control();
}

#[unsafe(no_mangle)]
unsafe extern "C" fn mhgu_player_or_controlled(actor: u32, caller: u32) -> u32 {
    match caller.wrapping_sub(forge::mem::text_addr()) {
        // 29B514, 2E9B7C, 2E9C50, 2E9D54. These are BL return addresses.
        0x29b564 | 0x2e9b90 | 0x2e9c68 | 0x2e9da8 if super::simulated(actor) => 1,
        _ => unsafe {
            let original: unsafe extern "C" fn(u32) -> u32 = core::mem::transmute(PLAYER);
            original(actor)
        },
    }
}

// Hold the reentrancy guard through the GU input filter and weapon mapper,
// not just the provider call. An exit callback can retire or replace the slot.
struct Polling(Member);

impl Drop for Polling {
    fn drop(&mut self) {
        SLOTS.with(|slots| {
            let slot = &mut slots[self.0.index()];
            if slot.actor == self.0.actor && slot.generation == self.0.generation {
                slot.polling = false;
            }
        });
    }
}

unsafe extern "C" fn poll(actor: u32) {
    let Some(key) = find(actor).filter(|m| m.role == Role::Simulated) else {
        let original: unsafe extern "C" fn(u32) = unsafe { core::mem::transmute(POLL) };
        return unsafe { original(actor) };
    };
    let Some(callback) = SLOTS.with(|slots| {
        let slot = &mut slots[key.index()];
        if slot.polling {
            return None;
        }
        slot.polling = true;
        slot.aim = None;
        Some(slot.plan?.config.poll)
    }) else {
        return;
    };
    let _polling = Polling(key);
    let mut sample = Sample::default();
    let enabled = unsafe { read::<f32>(actor, 5220) <= 0. && read::<u32>(actor, 5232) == 0 };
    if enabled && let Some(callback) = callback {
        unsafe { callback(&key, &mut sample) };
    }
    if find(actor) != Some(key) {
        return;
    }
    SLOTS.with(|slots| {
        let slot = &mut slots[key.index()];
        slot.aim =
            (sample.has_aim != 0 && sample.aim.iter().all(|v| v.is_finite())).then_some(sample.aim);
    });
    unsafe {
        if !enabled {
            set(actor, 5108, [0u32; 28]);
            return;
        }
        // Same current, previous, press and release banks as GU 2A79CC,
        // without reading the physical controller or touching global UI.
        let previous = read::<u16>(actor, 5116);
        let pressed = sample.held & !previous;
        let previous_filtered = read::<u16>(actor, 5112);
        let previous_pressed = read::<u16>(actor, 5124);
        let released = previous & !sample.held;
        set(
            actor,
            5108,
            [sample.held, released, pressed, previous_filtered],
        );
        set(
            actor,
            5116,
            [sample.held, released, pressed, previous_pressed].map(u32::from),
        );
        let strength = sample.strength.min(128);
        let view = if strength != 0 && read::<u32>(forge::mem::text_addr(), 0x2126504) != 0 {
            gu!(0x27f4fc, actor) as u16
        } else {
            0
        };
        let angle = if strength == 0 {
            0
        } else {
            sample.yaw.wrapping_sub(view).wrapping_add(0x4000)
        };
        set(actor, 5132, [angle, 0, strength, 0]);
        // 27CA28 owns the persistent combo latch at +5188 and its timer.
        set(actor, 5140, [0u32; 12]);
        set(actor, 5180, sample.arts & 7);
        set(actor, 9536, 0u32);
        gu!(0x27ebbc, actor);
        if find(actor) != Some(key) {
            return;
        }
        let before = read::<u32>(actor, 9472);
        gu!(0x27ca28, actor);
        if find(actor) != Some(key) {
            return;
        }
        isolate_stick_click(actor, before);
        let map: unsafe extern "C" fn(u32) = core::mem::transmute(read::<u32>(read(actor, 0), 556));
        map(actor);
        if find(actor) != Some(key) {
            return;
        }
        for (offset, bank) in [(5140, sample.common), (5156, sample.weapon)] {
            let current: [u32; 4] = read(actor, offset);
            set(
                actor,
                offset,
                core::array::from_fn::<_, 4, _>(|i| current[i] | bank[i]),
            );
        }
        // Apply the same restricted-command mask as the end of 2A79CC.
        if read::<f32>(actor, 10400) > 0. || read::<u8>(actor, 4200) & 0x20 != 0 {
            for id in [10, 11, 12, 23, 79, 18, 19, 15, 16] {
                gu!(0x285e08, actor, id);
            }
        }
    }
}

// GU 27CA28 reads the stick click directly from the system pad even when
// all low buttons came from the actor. Drop only that gesture's effects
// before +556 reads the common bank. Leave the physical controller untouched.
unsafe fn isolate_stick_click(actor: u32, before: u32) {
    unsafe {
        let pad: u32 = read(forge::mem::text_addr(), 0x188c670);
        if pad == 0 || (read::<u8>(pad, 27551) | read::<u8>(pad, 27559)) & 4 == 0 {
            return;
        }
        let held: u16 = read(actor, 5108);
        let pressed: u16 = read(actor, 5112);
        let mut common: [u32; 4] = read(actor, 5140);
        set(actor, 9509, 0u8);
        // Normal shoulder dash sets 0 and 31 together. The toggle sets only 0.
        if common[0] & (1 << 31) == 0 {
            common[0] &= !1;
            common[2] &= !(1 << (79 - 64));
        }
        if pressed & 0x10 == 0 {
            common[0] &= !((1 << 13) | (1 << 14));
        }
        const LATCH: u32 = 1 << 17;
        let settings: u32 = read(forge::mem::text_addr(), 0x1897f78);
        let mut latch = before & LATCH;
        if pressed & 0x10 != 0 {
            latch = LATCH;
        }
        if held & 0x10 == 0 {
            common[2] &= !((1 << (85 - 64)) | (1 << (92 - 64)));
            common[2] |= 1 << (86 - 64);
            if settings != 0 && read::<u8>(settings, 17403) == 1 {
                latch = 0;
            }
        } else if latch == 0 {
            common[2] &= !(1 << (92 - 64));
        }
        set(actor, 9472, (read::<u32>(actor, 9472) & !LATCH) | latch);
        set(actor, 5140, common);
    }
}

// Avoid a hot 27BCD0 detour for installations that never request simulation.
pub(super) fn install_once() -> bool {
    static STATE: AtomicU8 = AtomicU8::new(0);
    if let Err(previous) = STATE.compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire) {
        return previous == 2;
    }
    let base = forge::mem::text_addr();
    let ready = unsafe {
        forge::sys::hook::forge_hook_create(
            (base + 0x27bcd0) as *const _,
            mhgu_check_control as *const _,
            &raw mut PLAYER,
        );
        forge::sys::hook::forge_hook_create(
            (base + 0x27c97c) as *const _,
            poll as *const _,
            &raw mut POLL,
        );
        !PLAYER.is_null() && !POLL.is_null()
    };
    if ready {
        STATE.store(2, Ordering::Release);
    }
    ready
}
