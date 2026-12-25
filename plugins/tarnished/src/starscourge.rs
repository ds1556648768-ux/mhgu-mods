//! 碎星大剑的双持轻攻击、重攻击和战技「唤星」。时序取自动作库，动作值和耐力按 GU 设置。
use crate::{
    ash::{LIONS_CLAW_ID, WeaponCategory},
    equipment::Set,
    media::Media,
    moveset::{
        Charge, Cue, Damage, Graph, Hit, Key::*, Links, Move, Pull, Timeline, Transfer, WorldArea,
    },
};
use mhgu_sdk::{
    combat::{collision::CachedHitShape, hit::PartPriority},
    particle, sound,
    weapon::style::{action::MotionBanks, part_motion::Socket},
};

include!("../target/assets/starscourge.rs");

pub const BANK: &core::ffi::CStr = cr"player\mot\tarnished\starscourge";
const HEAVY_LINKS: Links = &[(X, LIGHT_3), (Pair, ADVANCING_CUTS), (Skill, CRY)];

const fn cut(frames: (u16, u16), group: u8, motion: u16, stop: u8) -> Hit {
    Hit {
        frames,
        group,
        damage: Damage::Cut { motion, stop },
    }
}

const fn gravity(
    frames: (u16, u16),
    group: u8,
    percent: u8,
    stun: u8,
    art_gain: u16,
    world: Option<WorldArea>,
) -> Hit {
    Hit {
        frames,
        group,
        damage: Damage::Fixed {
            percent,
            stun,
            art_gain,
            world,
        },
    }
}

pub static SET: Set = Set {
    name: c"starscourge",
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
        opening_guard: Some((CRY, 28)),
        transfer: TRANSFER,
        draw: &[(X, DASH), (Pair, ADVANCING_CUTS), (Skill, CRY)],
        drawn: &[
            (X, LIGHT_1),
            (A, CHARGED_HEAVY),
            (Pair, ADVANCING_CUTS),
            (Skill, CRY),
        ],
        transitions: &[
            (IDLE, LIGHT_1, u16::MAX, 3),
            (IDLE, CHARGED_HEAVY, u16::MAX, 0),
            (IDLE, CRY, u16::MAX, 3),
            (IDLE, LIONS_CLAW, u16::MAX, 3),
            (LIGHT_1, LIGHT_2, LIGHT_1_TIME.chain + 14, 5),
            (LIGHT_2, LIGHT_3, LIGHT_2_TIME.chain + 10, 5),
            (CRY, CRY_FOLLOWUP, CRY_TIME.chain + 19, 3),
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
                    (Pair, ADVANCING_CUTS),
                    (Skill, CRY),
                ],
                hits: &[cut(HIT_3931, 1, 16, 2), cut(HIT_3930, 0, 18, 2)],
                pull: None,
            },
            Move {
                slot: LIGHT_2,
                cost: 0,
                timeline: LIGHT_2_TIME,
                links: &[
                    (X, LIGHT_3),
                    (A, CHARGED_HEAVY),
                    (Pair, ADVANCING_CUTS),
                    (Skill, CRY),
                ],
                hits: &[cut(HIT_3935, 0, 19, 2), cut(HIT_3936, 1, 19, 2)],
                pull: None,
            },
            Move {
                slot: LIGHT_3,
                cost: 0,
                timeline: LIGHT_3_TIME,
                links: &[(Pair, ADVANCING_CUTS), (Skill, CRY)],
                hits: &[cut(HIT_3941, 1, 34, 3), cut(HIT_3940, 0, 34, 4)],
                pull: None,
            },
            Move {
                slot: HEAVY,
                cost: 0,
                timeline: HEAVY_TIME,
                links: HEAVY_LINKS,
                hits: &[cut(HIT_100, 0, 60, 6)],
                pull: None,
            },
            Move {
                slot: CHARGED_HEAVY,
                cost: 0,
                timeline: CHARGED_HEAVY_TIME,
                links: HEAVY_LINKS,
                // Shared colossal sword attacks 400100 / 400105 use 125 / 165.
                hits: &[cut(HIT_105, 0, 79, 6)],
                pull: None,
            },
            Move {
                slot: ADVANCING_CUTS,
                cost: 0,
                timeline: ADVANCING_CUTS_TIME,
                links: &[(X, DASH), (Skill, CRY)],
                hits: &[cut(HIT_3955, 0, 24, 2), cut(HIT_3956, 1, 24, 3)],
                pull: None,
            },
            Move {
                slot: DASH,
                cost: 0,
                timeline: DASH_TIME,
                links: &[
                    (X, LIGHT_3),
                    (A, CHARGED_HEAVY),
                    (Pair, ADVANCING_CUTS),
                    (Skill, CRY),
                ],
                hits: &[cut(HIT_3945, 0, 31, 2), cut(HIT_3946, 1, 39, 3)],
                pull: None,
            },
            Move {
                slot: CRY,
                cost: 150,
                timeline: CRY_TIME,
                links: &[(Skill, CRY_FOLLOWUP), (X, LIGHT_3), (Pair, ADVANCING_CUTS)],
                // The five simultaneous gravity checks share one area contact in GU.
                hits: &[gravity(HIT_3900, 3, 15, 5, 20, None)],
                pull: Some(Pull {
                    frames: (HIT_3900.0, PULL_END),
                    radius: PULL_RADIUS,
                    stop: 86.,
                }),
            },
            Move {
                slot: CRY_FOLLOWUP,
                cost: 120,
                timeline: CRY_FOLLOWUP_TIME,
                links: &[(Pair, ADVANCING_CUTS)],
                hits: &[
                    cut(HIT_3910, 0, 43, 8),
                    cut(HIT_3911, 1, 43, 8),
                    gravity(
                        HIT_3915,
                        4,
                        60,
                        25,
                        48,
                        Some(WorldArea::Sphere {
                            radius: SHOCK_RADIUS,
                            priority: PartPriority::BestStun,
                        }),
                    ),
                ],
                pull: None,
            },
            Move {
                slot: LIONS_CLAW,
                cost: 150,
                timeline: LIONS_CLAW_TIME,
                links: &[
                    (X, LIGHT_3),
                    (A, CHARGED_HEAVY),
                    (Pair, ADVANCING_CUTS),
                    (Skill, CRY),
                ],
                // AtkParam_PC 300300820 uses 240 physical correction vs 125 for R2 (60 MV): round(60 * 240 / 125) = 115.
                hits: &[cut(HIT_3000, 0, 115, 8)],
                pull: None,
            },
        ],
    },
    motions: MotionBanks::new([BANK]),
    hands: GRIPS,
    back: BACK,
    media: Media {
        shapes: CachedHitShape::new(cr"er\tarnished\starscourge"),
        effects: particle::Bank::new(
            cr"effect\pel\tarnished\starscourge",
            include_bytes!("../target/assets/starscourge_routes.bin"),
        ),
        routes: include_bytes!("../target/assets/starscourge_routes.bin"),
        sounds: sound::Bank::new(cr"sound\se\pl\tarnished\starscourge"),
        edges: &EDGES,
    },
};
