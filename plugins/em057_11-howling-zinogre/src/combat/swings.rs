//! Owner-attached SDT strikes from the Vita clip virtuals. Frame is the MOT
//! crossing passed in s0 to 81D97044. The asset builder subtracts the initial
//! update from the lifetime passed to 81E17EEC, leaving attack.1 active 30 Hz ticks.
use crate::port::*;
use mhgu_sdk::monster::context::AttackChannel;

pub(super) struct Swing {
    pub clip: u16,
    pub frame: u32,
    pub attack: (u16, u32),
    pub flags: u32,
    // Vita mode bit 4 ties the shell to the pose. Mode 8 has no action channel.
    pub channel: Option<AttackChannel>,
}

const fn swing(clip: u16, frame: u32, attack: (u16, u32), flags: u32) -> Swing {
    Swing {
        clip,
        frame,
        attack,
        flags,
        channel: Some(AttackChannel::Primary),
    }
}

const fn timed(clip: u16, frame: u32, attack: (u16, u32)) -> Swing {
    Swing {
        channel: None,
        ..swing(clip, frame, attack, 0)
    }
}

// Family 146's row 4 initializer (82723DBC[4] -> 81E18EE0) adds thunder at
// level three. Row 25 carries its own element in HDE. Other body rows use
// 81E18AF2 and keep their original attribute.
const CHARGED: u32 = 0x40;
pub(super) const SWINGS: &[Swing] = &[
    swing(8, 8, ATTACK_STEP_FIRST, 0),
    swing(8, 26, ATTACK_STEP_SECOND, 0),
    swing(9, 8, ATTACK_STEP_SECOND, 0),
    swing(9, 26, ATTACK_STEP_FIRST, 0),
    swing(37, 12, ATTACK_STEP_FIRST, 0),
    swing(37, 30, ATTACK_STEP_SECOND, 0),
    swing(38, 12, ATTACK_STEP_SECOND, 0),
    swing(38, 30, ATTACK_STEP_FIRST, 0),
    swing(112, 66, ATTACK_ROAR_112, 0),
    swing(135, 8, ATTACK_RUSH_135, CHARGED),
    swing(136, 2, ATTACK_RUSH_136, CHARGED),
    swing(141, 112, ATTACK_FOLLOWUP_164, CHARGED),
    swing(142, 2, ATTACK_RUSH_142_145, CHARGED),
    swing(144, 112, ATTACK_SLAM_151, CHARGED),
    swing(145, 2, ATTACK_RUSH_142_145, CHARGED),
    swing(150, 64, ATTACK_RUSH_150, CHARGED),
    Swing {
        channel: Some(AttackChannel::Secondary),
        ..swing(150, 114, ATTACK_RUSH_142_145, CHARGED)
    },
    swing(151, 72, ATTACK_SLAM_151, CHARGED),
    swing(153, 8, ATTACK_RUSH_153_175, CHARGED),
    swing(154, 58, ATTACK_FOREBODY, 0),
    swing(155, 76, ATTACK_TAIL_SWEEP, 0),
    swing(156, 74, ATTACK_SLAM_156, CHARGED),
    swing(164, 44, ATTACK_FOLLOWUP_164, CHARGED),
    timed(172, 100, ATTACK_TAIL_AND_LEGS),
    timed(173, 142, ATTACK_BODY_BURST),
    swing(175, 44, ATTACK_RUSH_153_175, CHARGED),
    swing(178, 146, ATTACK_RUSH_178, 0),
    timed(181, 100, ATTACK_TAIL_AND_LEGS),
    swing(183, 130, ATTACK_ROAR_183, 0),
    swing(193, 60, ATTACK_BODY_193, 0),
    timed(195, 116, ATTACK_BODY_BURST),
];
