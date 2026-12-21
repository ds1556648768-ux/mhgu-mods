//! Shared front/rear actor lifecycle, animation and GU services.
use crate::port;
use mhgu_sdk::{
    monster::{
        self, MonsterDefinition, MonsterEntity, MonsterKind, Replication,
        ailments::{AilmentRules, HitAilment},
        species::{
            MonsterBase, Resource, SpeciesDefinition, SpeciesIcon, SpeciesName,
            notes::{MonsterNote, NoteText},
        },
    },
    particle,
    sound::{self, bgm as sdk_bgm},
    sync::Shared,
};

mod appearance;
mod attacks;
mod bgm;
mod body;
pub(crate) mod breath;
pub(crate) mod effects;
mod emc_query;
pub(crate) mod encounter;
pub(crate) mod heat;
mod hyperbeam;
pub(crate) mod meteors;
pub(crate) mod mining;
mod motion;
mod network;
pub(crate) mod playback;
mod reaction;
mod surfaces;
mod walk;
pub(crate) use walk::register as register_walk;
mod tail;

pub(crate) const fn note_text(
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

// Resource indices are local to each exported monster ARC. Do not assume
// the same numeric route, actor, or attack row in the two sets of bindings.
pub(crate) struct Assets {
    pub body: MonsterKind,
    pub tail: MonsterKind,
    pub parent_joint: u16,
    pub body_sound: sound::Bank,
    pub tail_sound: sound::Bank,
    pub effects: &'static particle::Bank,
    pub spans: &'static [port::MefSpan],
    pub physical: fn(u8) -> Option<u16>,
    pub heat_fx: [usize; 2],
    pub aura_hit: usize,
    pub beam_fx: usize,
    pub beam_rows: [u16; 2],
    pub tremor_row: u16,
    pub impact_rows: [u16; 2],
    pub breath: breath::Resources,
    pub head_drops: [&'static [mhgu_sdk::gather::GatherDropRow]; 2],
    pub meteor_fx: [usize; 4],
    pub meteor_rows: [u16; 2],
    pub surfaces: surfaces::Resources,
}

pub(crate) use surfaces::Resources as Surfaces;

pub(crate) struct Pair {
    pub assets: Assets,
    pub encounter: Shared<encounter::Encounter>,
    body: Shared<body::BodyState>,
    tail: Shared<tail::TailState>,
    heat: Shared<heat::HeatState>,
    beam: Shared<hyperbeam::BeamState>,
    shots: Shared<breath::Shots>,
    meteors: Shared<meteors::MeteorScheduler>,
    mining: Shared<mining::HeadMiningState>,
    handles: Shared<surfaces::SurfaceHandles>,
    walk: Shared<walk::Walk>,
}

impl Pair {
    pub const fn new(assets: Assets) -> Self {
        Self {
            assets,
            encounter: Shared::new(encounter::Encounter::empty()),
            body: Shared::new(body::BodyState::new()),
            tail: Shared::new(tail::TailState::new()),
            heat: Shared::new(heat::HeatState::EMPTY),
            beam: Shared::new(hyperbeam::BeamState::EMPTY),
            shots: Shared::new(breath::Shots::EMPTY),
            meteors: Shared::new(meteors::MeteorScheduler::new()),
            mining: Shared::new(mining::HeadMiningState::EMPTY),
            handles: Shared::new(surfaces::SurfaceHandles::EMPTY),
            walk: Shared::new(walk::Walk::EMPTY),
        }
    }

    pub fn is_shah(&self) -> bool {
        self.assets.body == port::SPECIES_SHAH
    }
}

pub(crate) const fn species(
    kind: MonsterKind,
    resources: &'static [Resource],
    name: NoteText,
    icon: SpeciesIcon,
    front: bool,
) -> SpeciesDefinition {
    SpeciesDefinition {
        base: MonsterBase::CommonLargeNoTerrain,
        alerts_hunters: Some(front),
        hunter_rank_points: Some(if front { 1500 } else { 0 }),
        on_create: Some(if front {
            body::on_create
        } else {
            tail::on_create
        }),
        ..SpeciesDefinition::custom(kind, resources, SpeciesName::Localized(name), icon)
    }
}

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

pub(crate) const fn entities(
    body: &'static SpeciesDefinition,
    tail: &'static SpeciesDefinition,
    note: &'static MonsterNote,
) -> [MonsterEntity; 2] {
    [
        MonsterEntity {
            note: Some(note),
            hooks: Some(&body::HOOKS),
            emc_query: Some(emc_query::body_query),
            ailments: Some(&AILMENTS),
            combat: Some(&reaction::COMBAT),
            behavior_ext: Some(&reaction::BEHAVIOR),
            on_damage_queued: Some(encounter::on_damage_queued),
            attack_rate_bonus: Some(encounter::attack_rate_bonus),
            replication: Some(Replication::Checked(&network::BODY_CODEC)),
            ..MonsterEntity::new(body)
        },
        MonsterEntity {
            hooks: Some(&tail::HOOKS),
            emc_query: Some(emc_query::tail_query),
            ailments: Some(&AILMENTS),
            combat: Some(&reaction::COMBAT),
            behavior_ext: Some(&reaction::BEHAVIOR),
            on_damage_queued: Some(encounter::on_damage_queued),
            attack_rate_bonus: Some(encounter::attack_rate_bonus),
            replication: Some(Replication::Checked(&network::TAIL_CODEC)),
            ..MonsterEntity::new(tail)
        },
    ]
}

pub(crate) fn bind(definition: &'static MonsterDefinition) -> bool {
    if let Err(err) = monster::register(definition) {
        forge::log::prelude::error!("{}: {err:?}", env!("CARGO_PKG_NAME"));
        return false;
    }
    if !sdk_bgm::register(
        definition.entities[0].species.id,
        port::BGM_STQR,
        bgm::select_track,
    ) {
        forge::log::prelude::error!("{} BattleBgmV1 unavailable", env!("CARGO_PKG_NAME"));
    }
    true
}
