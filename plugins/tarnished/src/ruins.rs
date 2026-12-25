//! 遗迹大剑的双手共持特大剑招式、蓄力重力爆发与战技「崩坏波」。
//! 时序取自动作库，动作值按原版物理补正换算，重力波采用面板固定伤害。
use crate::{
    ash::{LIONS_CLAW_ID, WeaponCategory},
    equipment::Set,
    media::Media,
    moveset::{
        Charge, Cue, Damage, Graph, Hit, Key::*, Links, Move, Timeline, Transfer, WorldArea,
    },
};
use mhgu_sdk::{
    combat::{collision::CachedHitShape, hit::PartPriority},
    particle, sound,
    weapon::style::{action::MotionBanks, part_motion::Socket},
};

include!("../target/assets/ruins.rs");

pub const BANK: &core::ffi::CStr = cr"player\mot\tarnished\ruins";
const HEAVY_LINKS: Links = &[(X, LIGHT_2), (Pair, CROUCH_POKE), (Skill, WAVE)];

const fn cut(frames: (u16, u16), group: u8, motion: u16, stop: u8) -> Hit {
    Hit {
        frames,
        group,
        damage: Damage::Cut { motion, stop },
    }
}

pub static SET: Set = Set {
    name: c"ruins",
    category: WeaponCategory::ColossalSword,
    graph: Graph {
        idle: IDLE,
        walk: WALK,
        charge: Some(Charge {
            hold: CHARGED_HEAVY,
            release: HEAVY,
            full: HEAVY_CHARGE_END,
        }),
        super_armor_frames: 4,
        opening_guard: None,
        transfer: TRANSFER,
        draw: &[(X, DASH), (Pair, CROUCH_POKE), (Skill, WAVE)],
        drawn: &[
            (X, LIGHT_1),
            (A, CHARGED_HEAVY),
            (Pair, CROUCH_POKE),
            (Skill, WAVE),
        ],
        transitions: &[
            (IDLE, LIGHT_1, u16::MAX, 3),
            (IDLE, CHARGED_HEAVY, u16::MAX, 0),
            (IDLE, CROUCH_POKE, u16::MAX, 3),
            (IDLE, WAVE, u16::MAX, 3),
            (IDLE, LIONS_CLAW, u16::MAX, 3),
            (LIGHT_1, LIGHT_2, LIGHT_1_TIME.chain + 12, 5),
            (LIGHT_2, LIGHT_3, LIGHT_2_TIME.chain + 10, 5),
            (CROUCH_POKE, LIGHT_2, CROUCH_POKE_TIME.chain + 10, 5),
        ],
        ashes: &[(LIONS_CLAW_ID, LIONS_CLAW)],
        moves: &[
            Move {
                slot: LIGHT_1,
                cost: 0,
                timeline: LIGHT_1_TIME,
                links: &[
                    (X, LIGHT_2),
                    (A, CHARGED_HEAVY),
                    (Pair, CROUCH_POKE),
                    (Skill, WAVE),
                ],
                // AtkParam_PC 400200: 114 -> round(60 * 114 / 125) = 55
                hits: &[cut(HIT_200, 0, 55, 4)],
                pull: None,
            },
            Move {
                slot: LIGHT_2,
                cost: 0,
                timeline: LIGHT_2_TIME,
                links: &[
                    (X, LIGHT_3),
                    (A, CHARGED_HEAVY),
                    (Pair, CROUCH_POKE),
                    (Skill, WAVE),
                ],
                // AtkParam_PC 400210: 117 -> round(60 * 117 / 125) = 56
                hits: &[cut(HIT_210, 0, 56, 4)],
                pull: None,
            },
            Move {
                slot: LIGHT_3,
                cost: 0,
                timeline: LIGHT_3_TIME,
                links: &[(Pair, CROUCH_POKE), (Skill, WAVE)],
                // AtkParam_PC 400220: 125 -> round(60 * 125 / 125) = 60
                hits: &[cut(HIT_220, 0, 60, 5)],
                pull: None,
            },
            Move {
                slot: HEAVY,
                cost: 0,
                timeline: HEAVY_TIME,
                links: HEAVY_LINKS,
                // AtkParam_PC 403300: 127 -> round(60 * 127 / 125) = 61
                hits: &[cut(HIT_300, 0, 61, 6)],
                pull: None,
            },
            Move {
                slot: CHARGED_HEAVY,
                cost: 0,
                timeline: CHARGED_HEAVY_TIME,
                links: HEAVY_LINKS,
                // AtkParam_PC 403305: 137 -> round(60 * 137 / 125) = 66,
                // plus Bullet 2275..2278 short gravity burst wave (20% fixed, 15 stun).
                hits: &[
                    cut(HIT_305, 0, 66, 7),
                    Hit {
                        frames: HIT_5,
                        group: 1,
                        damage: Damage::Fixed {
                            percent: 20,
                            stun: 15,
                            art_gain: 24,
                            world: Some(WorldArea::GroundWave {
                                radius: HEAVY_WAVE_RADIUS,
                                priority: PartPriority::BestStun,
                                start_distance: 120.,
                                step_distance: 105.,
                                steps: 3,
                                step_frames: 3.,
                                effect_route: 1,
                                sound_first: 11,
                                sound_takes: 2,
                            }),
                        },
                    },
                ],
                pull: None,
            },
            Move {
                slot: CROUCH_POKE,
                cost: 0,
                timeline: CROUCH_POKE_TIME,
                links: &[
                    (X, LIGHT_2),
                    (A, CHARGED_HEAVY),
                    (Skill, WAVE),
                ],
                hits: &[cut(HIT_330, 0, 50, 3)],
                pull: None,
            },
            Move {
                slot: DASH,
                cost: 0,
                timeline: DASH_TIME,
                links: &[
                    (X, LIGHT_2),
                    (A, CHARGED_HEAVY),
                    (Pair, CROUCH_POKE),
                    (Skill, WAVE),
                ],
                hits: &[cut(HIT_320, 0, 53, 4)],
                pull: None,
            },
            Move {
                slot: WAVE,
                cost: 150,
                timeline: WAVE_TIME,
                links: &[(X, LIGHT_1), (Pair, CROUCH_POKE)],
                // Melee slam: AtkParam_PC 303400600 (85 -> 41 MV).
                // Ground wave: Bullet 3010..3009 (7 terrain-following gravity bursts,
                // 60% fixed damage, 25 stun, shared hit serial -> max 1 hit per monster).
                hits: &[
                    cut(HIT_3900, 0, 41, 7),
                    Hit {
                        frames: HIT_3905,
                        group: 2,
                        damage: Damage::Fixed {
                            percent: 60,
                            stun: 25,
                            art_gain: 48,
                            world: Some(WorldArea::GroundWave {
                                radius: SKILL_WAVE_RADIUS,
                                priority: PartPriority::BestStun,
                                start_distance: 158.,
                                step_distance: 193.,
                                steps: 7,
                                step_frames: 4.,
                                effect_route: 2,
                                sound_first: 13,
                                sound_takes: 3,
                            }),
                        },
                    },
                ],
                pull: None,
            },
            Move {
                slot: LIONS_CLAW,
                cost: 150,
                timeline: LIONS_CLAW_TIME,
                links: &[
                    (X, LIGHT_2),
                    (A, CHARGED_HEAVY),
                    (Pair, CROUCH_POKE),
                    (Skill, WAVE),
                ],
                // AtkParam_PC 300300820: 240 -> round(60 * 240 / 125) = 115
                hits: &[cut(HIT_3000, 0, 115, 8)],
                pull: None,
            },
        ],
    },
    motions: MotionBanks::new([BANK]),
    hands: GRIPS,
    back: BACK,
    media: Media {
        shapes: CachedHitShape::new(cr"er\tarnished\ruins"),
        effects: particle::Bank::new(
            cr"effect\pel\tarnished\ruins",
            include_bytes!("../target/assets/ruins_routes.bin"),
        ),
        routes: include_bytes!("../target/assets/ruins_routes.bin"),
        sounds: sound::Bank::new(cr"sound\se\pl\tarnished\ruins"),
        edges: &EDGES,
    },
};
