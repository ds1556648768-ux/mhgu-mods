//! Dalamadur (蛇王龙 / ダラ・アマデュラ, MH4U `uEm024` + `uEm083`) dual-entity plugin for MHGU 1.4.
//!
//! Registers:
//! - `em090_00` (`MonsterKind::large(90, 0)`, icon `14024`) — Dalamadur front body
//! - `em091_00` (`MonsterKind::large(91, 0)`, icon `14083`) — Dalamadur rear / severable tail
//! - Hunter's Notes entry (Elder Dragon family `13`, danger `8`, non-capturable)
//! - 2-phase battle BGM (`mhgu::BattleBgmV1`: `bgm_em090_00.stqr`, track `1` -> `2` on `k01` break)
//! - EMC `0x6F` species query handlers (`mhgu::MonsterQueryV1`) for both entities
//! - Dual-entity behavior hooks, shared HP pool + lethal gate, Blast-only ailment rules,
//!   dynamic climbable surfaces, blue-flame heat aura, sweeping hyperbeam, meteor rain,
//!   and Shattered Omen / head mining nodes.
#![no_std]
extern crate alloc;

use core::sync::atomic::{AtomicBool, Ordering};
use mhgu_sdk::{
    monster::{
        MonsterSelector,
        ailments::{self, AilmentRules, HitAilment},
        behavior::{self, BehaviorRegistry},
        hit,
        network,
        species::{
            self, SpeciesDefinition, SpeciesIcon, SpeciesManager, SpeciesName,
            notes::{MonsterNote, NoteText, NoteUnlock},
        },
    },
    sound::bgm as sdk_bgm,
};

mod appearance;
mod bgm;
mod body;
mod effects;
mod emc_query;
mod heat;
mod hyperbeam;
mod meteors;
mod mining;
#[allow(dead_code)]
#[path = "../target/assets/bindings.rs"]
pub(crate) mod port;
mod shared;
mod surfaces;
mod tail;

const fn note_text(
    jpn: &'static core::ffi::CStr,
    eng: &'static core::ffi::CStr,
    ch_t: &'static core::ffi::CStr,
    ch_s: &'static core::ffi::CStr,
) -> NoteText {
    [
        Some(jpn),
        Some(eng),
        None,
        None,
        None,
        None,
        None,
        Some(ch_t),
        Some(ch_s),
    ]
}

static SPECIES_BODY_DEF: SpeciesDefinition = SpeciesDefinition {
    alerts_hunters: Some(true),
    hunter_rank_points: Some(1500),
    on_create: Some(body::on_create),
    ..SpeciesDefinition::custom(
        port::SPECIES_BODY,
        port::RESOURCES_BODY,
        SpeciesName::Localized(note_text(
            c"ダラ・アマデュラ",
            c"Dalamadur",
            c"蛇王龍",
            c"蛇王龙",
        )),
        SpeciesIcon::Texture {
            code: 14024,
            path: c"GUI\\mh4u\\species\\em090_00",
        },
    )
};

static SPECIES_TAIL_DEF: SpeciesDefinition = SpeciesDefinition {
    alerts_hunters: Some(false),
    hunter_rank_points: Some(0),
    on_create: Some(tail::on_create),
    ..SpeciesDefinition::custom(
        port::SPECIES_TAIL,
        port::RESOURCES_TAIL,
        SpeciesName::Localized(note_text(
            c"ダラ・アマデュラ",
            c"Dalamadur",
            c"蛇王龍",
            c"蛇王龙",
        )),
        SpeciesIcon::Texture {
            code: 14083,
            path: c"GUI\\mh4u\\species\\em091_00",
        },
    )
};

// GU MonsterNote family 13 = Elder Dragon (古龍種, verified on em012/em013/em027/em072/em084 at 0x162D9F0).
static NOTE: MonsterNote = MonsterNote {
    description: note_text(
        c"おとぎ話に語られる巨大な古龍。\r\n千剣山に巻き付くほどの巨躯を持ち、\r\n一振りで山々を砕く圧倒的な力を誇る。",
        c"A colossal Elder Dragon spoken of in ancient\r\nmyths. Coiled around Speartip Crag, a single\r\nsweep of its body can shatter mountains.",
        c"傳說於古老神話中的超巨大古龍。\r\n盤踞千劍山的龐大身軀僅一擊便足以\r\n粉碎群山，並能召喚落星與蒼藍烈焰。",
        c"传说于古老神话中的超巨大古龙。\r\n盘踞千剑山的庞大身躯仅一击便足以\r\n粉碎群山，并能召唤落星与苍蓝烈焰。",
    ),
    tips: note_text(
        c"盤踞中は身体を登って背びれや頭を攻撃可能。\r\n胸部の蒼炎による熱ダメージや横掃光線、\r\n落下する凶星に注意。罠・捕獲・毒・麻痺・睡眠は無効。",
        c"Climb its coiled body to strike the back and head.\r\nBeware blue-flame heat, sweeping hyperbeams,\r\nand falling meteors. Immune to traps and ailments except Blast.",
        c"盤踞時可攀爬蛇軀攻擊背鰭與頭部。\r\n需警惕胸口蒼炎熱傷、橫掃光束與落星隕石。\r\n陷阱、捕獲與爆破以外的異常狀態均無效。",
        c"盘踞时可攀爬蛇躯攻击背鳍与头部。\r\n需警惕胸口苍炎热伤、横扫光束与落星陨石。\r\n陷阱、捕获与爆破以外的异常状态均无效。",
    ),
    unlock: NoteUnlock::AfterHunt,
    family: Some(13),
    danger: 8,
    capturable: false,
};

static SELECTOR_BODY: MonsterSelector = MonsterSelector::for_species(port::SPECIES_BODY);
static SELECTOR_TAIL: MonsterSelector = MonsterSelector::for_species(port::SPECIES_TAIL);

// MH4U ETD+0x40..0x68: Dalamadur is immune to traps, capture, poison, sleep, paralysis, and tranq;
// only Blast (initial 140, +75, cap 2015, 300 dmg) applies.
extern "C" fn filter_ailment(kind: HitAilment, amount: i16) -> i16 {
    match kind {
        HitAilment::Blast => amount,
        _ => 0,
    }
}

static AILMENTS: AilmentRules = AilmentRules {
    buildup: Some(filter_ailment),
    base_thresholds: true,
    allow_ground_hold: false,
    allow_capture: false,
    first_poison_tick: 0,
    hold_poison_threshold: false,
    on_reaction_enter: None,
};

static SPECIES_BOUND: AtomicBool = AtomicBool::new(false);
static BEHAVIOR_BOUND: AtomicBool = AtomicBool::new(false);

extern "C" fn bind_species() {
    if SPECIES_BOUND.load(Ordering::Acquire) {
        return;
    }
    let Some(manager) = SpeciesManager::current() else {
        return;
    };
    if let Err(err) = manager.register(&SPECIES_BODY_DEF) {
        forge::log::prelude::error!("em090-dalamadur body species: {err:?}");
        return;
    }
    if let Err(err) = manager.register(&SPECIES_TAIL_DEF) {
        forge::log::prelude::error!("em090-dalamadur tail species: {err:?}");
        return;
    }
    if let Err(err) = manager.register_note(port::SPECIES_BODY, &NOTE) {
        forge::log::prelude::error!("em090-dalamadur note: {err:?}");
    }
    if !sdk_bgm::register(port::SPECIES_BODY, port::BGM_STQR, bgm::select_track) {
        forge::log::prelude::error!("em090-dalamadur BattleBgmV1 unavailable");
    }
    if !ailments::register(port::SPECIES_BODY, &AILMENTS)
        || !ailments::register(port::SPECIES_TAIL, &AILMENTS)
    {
        forge::log::prelude::error!("em090-dalamadur ailments registration failed");
    }
    if !hit::register_damage_queued(port::SPECIES_BODY, shared::on_damage_queued)
        || !hit::register_damage_queued(port::SPECIES_TAIL, shared::on_damage_queued)
        || !hit::register_attack_rate_bonus(port::SPECIES_BODY, shared::attack_rate_bonus)
        || !hit::register_attack_rate_bonus(port::SPECIES_TAIL, shared::attack_rate_bonus)
    {
        forge::log::prelude::error!("em090-dalamadur damage hooks unavailable");
    }
    if !network::register_checked(port::SPECIES_BODY, &shared::BODY_CODEC)
        || !network::register_checked(port::SPECIES_TAIL, &shared::TAIL_CODEC)
    {
        forge::log::prelude::error!("em090-dalamadur MonsterReplication registration failed");
    }
    SPECIES_BOUND.store(true, Ordering::Release);
    bind_behavior();
}

extern "C" fn bind_behavior() {
    if BEHAVIOR_BOUND.load(Ordering::Acquire) {
        return;
    }
    let Some(registry) = BehaviorRegistry::current() else {
        return;
    };
    if let Err(err) = registry.register_hooks(&SELECTOR_BODY, &body::HOOKS) {
        forge::log::prelude::error!("em090-dalamadur body hooks: {err:?}");
        return;
    }
    if let Err(err) = registry.register_hooks(&SELECTOR_TAIL, &tail::HOOKS) {
        forge::log::prelude::error!("em090-dalamadur tail hooks: {err:?}");
        return;
    }
    if !behavior::register_emc_query(port::SPECIES_BODY, emc_query::body_query)
        || !behavior::register_emc_query(port::SPECIES_TAIL, emc_query::tail_query)
    {
        forge::log::prelude::error!("em090-dalamadur MonsterQueryV1 unavailable");
        return;
    }
    if !behavior::observe_destroy(shared::on_actor_destroyed) {
        forge::log::prelude::error!("em090-dalamadur MonsterDestroyV1 unavailable");
    }
    BEHAVIOR_BOUND.store(true, Ordering::Release);
}

#[allow(clippy::not_unsafe_ptr_arg_deref)]
#[forge::entry]
fn start() {
    species::when_ready(bind_species);
    behavior::when_ready(bind_behavior);
}
