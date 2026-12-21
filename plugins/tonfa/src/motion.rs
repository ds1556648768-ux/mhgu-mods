use mhfz_sdk::{
    action::Step,
    motion::{MotionBanks, play_step},
};
use mhgu_sdk::{
    character::Character,
    weapon::style::{
        PASS,
        action::NO_MOTION,
        part_motion::{Clip, Motions, OffhandTemplate, Pose, Socket},
    },
};

pub static SHEATHE: mhgu_sdk::weapon::style::remote::Sheathe =
    mhfz_sdk::motion::sheathe_motions(&[crate::program::SPRINT], 1010);
const PRIVATE: u32 = 0x10000;
pub const WHETSTONE: u32 = 5255;
static BANKS: MotionBanks = MotionBanks::new([
    cr"player\mot\frontier_tf\0",
    cr"player\mot\frontier_tf\2",
    cr"player\mot\frontier_tf\4",
]);
const PART_BANKS: &[&core::ffi::CStr] = &[
    cr"weapon\frontier\tonfa\w11w\0",
    cr"weapon\frontier\tonfa\w11w\1",
    cr"weapon\frontier\tonfa\w11w\2",
    cr"weapon\frontier\tonfa\w11t1\0",
];
pub static PRIMARY: Motions = Motions {
    banks: PART_BANKS,
    select,
    socket: Some(primary_socket),
};
static OFFHAND_MOTIONS: Motions = Motions {
    banks: PART_BANKS,
    select,
    socket: Some(offhand_socket),
};
pub static OFFHAND_TEMPLATE: OffhandTemplate = OffhandTemplate {
    motions: &OFFHAND_MOTIONS,
    overlay: Some(crate::piston::layer),
};

fn source(request: u32) -> Option<u16> {
    Some(match request {
        5001..=5007 => (request - 4000) as u16,
        5009 => 1009,
        WHETSTONE => 1210,
        _ if request >> 16 == 1 => request as u16,
        _ => return None,
    })
}
pub unsafe fn current_clip(actor: u32) -> Option<u16> {
    unsafe { BANKS.decode(actor, Character::from_raw(actor)?.packed_motion()) }
}
pub extern "C" fn finish_ground_motion(slot: u16, phase: u8, motion: u32) -> bool {
    matches!(
        (slot, phase, motion),
        (1, 1, 5002) | (2, 1, 5003) | (3, 1, 5009)
    )
}
fn pose_clip(pose: Pose) -> Option<u16> {
    if pose.motion == 5003 {
        return unsafe { current_clip(pose.actor) }.or(Some(1003));
    }
    source(pose.motion)
}
extern "C" fn select(pose: Pose) -> Clip {
    // FZ 81731BD8 selects slot 1 for both hands during common hunter motions.
    // Slot 0 belongs to hunter clip 1000 and rotates the weapon on its own.
    let id = pose_clip(pose).unwrap_or(1001);
    Clip {
        bank: ((id - 1000) / 200) as u8,
        slot: (id % 100) as u8,
    }
}
pub fn roar(motion: u32) -> bool {
    matches!(motion, 1011 | 1012 | 1085 | 1086)
}
pub fn on_back(clip: Option<u16>, drawn: bool, roar: bool, frame: f32, offhand: bool) -> bool {
    // 819070E2 selects the back for each hand independently during these clips.
    match clip {
        Some(1002) => frame < 10.,
        Some(1003) => frame >= if offhand { 66. } else { 38. },
        Some(1009) => frame >= if offhand { 56. } else { 66. },
        Some(1010) => frame >= if offhand { 56. } else { 68. },
        Some(clip @ (1209 | 1210)) => {
            let end = if clip == 1209 { 246. } else { 332. };
            let (from, to) = if offhand { (20., end + 8.) } else { (12., end) };
            !(from..to).contains(&frame)
        }
        _ => !drawn || roar,
    }
}
fn socket(pose: Pose, frame: f32, offhand: bool) -> Socket {
    let back = on_back(
        pose_clip(pose),
        pose.drawn,
        roar(pose.motion),
        frame,
        offhand,
    );
    // 8191A764 and 8191A802 select one of the four 32-byte records
    // at 825B55EC. Both back sockets are relative to the pelvis (FZ 2).
    const SOCKETS: [Socket; 4] = [
        Socket {
            joint: 8,
            offset: [8.6, 0.0, 10.0],
            rotation: [0.707106797, 0.0, 0.0, 0.707106766],
            scale: 1.0,
            blend_motion: true,
        },
        Socket {
            joint: 12,
            offset: [-8.6, 0.0, 10.0],
            rotation: [-3.1e-08, 0.707106797, 0.707106766, -3.1e-08],
            scale: 1.0,
            blend_motion: true,
        },
        Socket {
            joint: 0,
            offset: [17.5, -9.0, -3.0],
            rotation: [0.417550221, 0.555181088, 0.551448436, 0.461877035],
            scale: 0.9,
            blend_motion: true,
        },
        Socket {
            joint: 0,
            offset: [-17.5, -9.0, -3.0],
            rotation: [0.55144844, 0.461877078, 0.417550225, 0.555181045],
            scale: 0.9,
            blend_motion: true,
        },
    ];
    SOCKETS[2 * usize::from(back) + usize::from(offhand)]
}
extern "C" fn primary_socket(p: Pose, f: f32, _: f32) -> Socket {
    socket(p, f, false)
}
extern "C" fn offhand_socket(p: Pose, f: f32, _: f32) -> Socket {
    socket(p, f, true)
}

pub unsafe extern "C" fn encode(actor: u32, request: u32) -> u32 {
    // GU's common guard handlers select recoil clips from the carrier weapon.
    // FZ w11 uses 1450 for 2:11/60 and 1451 for 2:10.
    let clip = match request {
        5211 if unsafe { mhgu_sdk::weapon::style::action::current(actor) } == (32, 3) => Some(1450),
        5212 | 5213 if matches!(unsafe { mhgu_sdk::weapon::style::action::current(actor) }, (32, 4 | 5)) => Some(1451),
        _ if unsafe { mhfz_sdk::motion::sprint_sheathe(actor, request, &SHEATHE) } => Some(1010),
        _ => source(request),
    };
    clip.and_then(|id| unsafe { BANKS.encode(actor, id) })
        .map_or(if request >> 16 == 1 { NO_MOTION } else { PASS }, u32::from)
}
pub unsafe extern "C" fn decode(actor: u32, packed: u32) -> u32 {
    unsafe { BANKS.decode(actor, packed as u16) }.map_or(PASS, |id| match id {
        1210 => WHETSTONE,
        1010 => 5003,
        1001..=1007 | 1009 => 4000 + u32::from(id),
        _ => PRIVATE | u32::from(id),
    })
}
pub unsafe fn play(actor: u32, step: Step) -> Option<u16> {
    unsafe {
        play_step(
            actor,
            PRIVATE | u32::from(step.clip),
            step.start,
            step.blend,
        )
    }
}
pub unsafe extern "C" fn preload(actor: u32) {
    if mhgu_sdk::hunter::party::member(actor).is_some_and(|m| m.role.controlled())
        && unsafe { mhgu_sdk::hunter::is_quest(actor) }
    {
        crate::battle::begin_hunt(actor);
    }
    unsafe {
        BANKS.bind_for_hunt(actor, [1002, 1211, 1401]);
        crate::media::preload();
        crate::fx::preload();
        crate::gauge::ART.preload();
    }
}
