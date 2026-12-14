//! Use GU's ammunition storage and Wyvern Fire timer.
use crate::{native, program, read, write};
use alloc::vec::Vec;
use mhgu_sdk::{hunter, weapon::style::action};

const AMMO: u32 = 11138;
const MAX_AMMO: u32 = 11140;
pub(super) const COOLDOWN: u32 = 13096;

struct Afterblast {
    area: u8,
    age: f32,
    position: [f32; 3],
    angles: [u32; 3],
    rounds: u8,
}

#[derive(Default)]
pub(super) struct Afterblasts(Vec<Afterblast>);

impl Afterblasts {
    pub fn queue(&mut self, area: u8, position: [f32; 3], pose: &[f32; 16], rounds: u8) {
        self.0.push(Afterblast {
            area,
            age: 0.,
            position,
            angles: mhfz_sdk::effects::world_pose_angles(pose).map(u32::from),
            rounds,
        });
    }

    pub unsafe fn advance(&mut self, actor: u32, dt: f32) {
        // GU 476564 snapshots the first blast and fires shell 49 once age
        // exceeds pl_w09_000 float 12. It survives recovery and buff expiry.
        self.0.retain_mut(|blast| unsafe {
            if hunter::area(actor) != blast.area {
                return false;
            }
            blast.age += dt;
            if blast.age <= 15. {
                return true;
            }
            let manager = read::<u32>(forge::mem::text_addr(), 0x1892550);
            if manager != 0 {
                for _ in 0..blast.rounds {
                    // GU allocates and initializes cSetupParamPl_w09_001.
                    let params = native!(0x4770b8);
                    if params == 0 {
                        break;
                    }
                    write(params, 12, actor);
                    write(params, 16, blast.position);
                    write(params, 32, blast.angles);
                    native!(0x48c4f0, manager, params, 0, 0);
                }
            }
            false
        });
    }
}

pub unsafe fn ammo(actor: u32) -> u8 {
    unsafe { read(actor, AMMO) }
}

pub unsafe fn capacity(actor: u32) -> u8 {
    unsafe { read(actor, MAX_AMMO) }
}

pub unsafe fn sync_ammo(actor: u32, count: u8) {
    unsafe { write(actor, AMMO, count.min(capacity(actor))) };
}

pub unsafe fn can_reload(actor: u32) -> bool {
    unsafe { ammo(actor) < capacity(actor) }
}

pub unsafe fn reload(actor: u32, full: bool) {
    unsafe {
        let add = if full { capacity(actor) } else { 1 };
        native!(0x2ad4f4, actor, u32::from(add));
    }
}

pub unsafe fn cooled(actor: u32) -> bool {
    unsafe { cooldown(actor) <= 0. }
}

pub unsafe fn cooldown(actor: u32) -> f32 {
    unsafe { read(actor, COOLDOWN) }
}

pub unsafe fn artillery_expert(actor: u32) -> bool {
    [175, 287]
        .into_iter()
        .any(|id| unsafe { hunter::has_skill(actor, id) })
}

// GU skillData entries 268 and 286 include Recoil Down +2 (Stonefist).
pub(super) unsafe fn reduced_recoil(actor: u32, include_first_tier: bool) -> bool {
    unsafe {
        (include_first_tier && hunter::has_skill(actor, 104))
            || [102, 103, 268, 286].into_iter().any(|id| hunter::has_skill(actor, id))
    }
}

pub(super) unsafe fn set_wyvern_cooldown(actor: u32, duration: f32) {
    unsafe {
        // 81206C9A truncates after each independent modifier.
        let mut ticks = (duration * 0.5) as u16;
        if artillery_expert(actor) {
            ticks = (f32::from(ticks) * program::WYVERN_COOLDOWN_STRONG_REDUCTION) as u16;
        }
        if hunter::has_skill(actor, 176) {
            ticks = (f32::from(ticks) * program::WYVERN_COOLDOWN_WEAK_REDUCTION) as u16;
        }
        write(actor, COOLDOWN, 2. * f32::from(ticks));
    }
}

// AA Flare's final native action fires in phase 0. After GU has queued the
// shot, use the same timer as Extreme's regular Wyvern Fire.
#[forge::hook(offset = 0x11b0244)]
unsafe fn aa_flare(actor: u32) -> u32 {
    let starting = unsafe {
        crate::active(actor)
            && matches!(action::current(actor), (action::GROUP, 135..=137))
            && read::<u8>(actor, 5) == 0
    };
    let result = original!(actor);
    if starting && unsafe { read::<u8>(actor, 5) == 1 } {
        unsafe { set_wyvern_cooldown(actor, program::timer(program::WYVERN_COOLDOWN)) };
    }
    result
}

pub fn install() {
    forge::install_hook!(forge::mem::text_addr(), aa_flare);
}

pub unsafe fn shell_type(actor: u32) -> u32 {
    unsafe { native!(0x27c708, actor, 27) % 3 }
}

pub unsafe fn consume(actor: u32, limit: u8) -> u8 {
    unsafe {
        let count = ammo(actor).min(limit);
        if count != 0 {
            native!(0x2ad4f4, actor, (-i32::from(count)) as u32);
        }
        count
    }
}
