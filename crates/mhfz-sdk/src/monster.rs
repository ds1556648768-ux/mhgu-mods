//! Declarative registration helper for ported Frontier monsters.

pub mod target;

use mhgu_sdk::monster::{
    MonsterSelector,
    ailments::{self, AilmentRules},
    behavior::{BehaviorHooks, BehaviorRegistry, RegisterError as BehaviorError},
    direction::{self, AttackDirection},
    emc::EmcOverlay,
    hit::{self, HunterHitFn},
    policy::BehaviorProfile,
    species::{self, Error as SpeciesError, SpeciesDefinition, SpeciesManager},
};

/// Frontier EMD thresholds are already selected by source quest rank. Poison
/// first ticks once after onset and advances its resistance tier on expiry.
pub const EMD_AILMENTS: AilmentRules = AilmentRules {
    buildup: None,
    base_thresholds: true,
    allow_ground_hold: true,
    allow_capture: true,
    first_poison_tick: 2,
    hold_poison_threshold: true,
    on_reaction_enter: None,
};

/// Complete Frontier monster definition registered during [`when_ready`].
pub struct MonsterPort {
    pub species: &'static SpeciesDefinition,
    pub hooks: Option<(&'static MonsterSelector, &'static BehaviorHooks)>,
    pub profile: Option<&'static BehaviorProfile>,
    pub emc: Option<&'static EmcOverlay>,
    pub directions: Option<&'static [AttackDirection]>,
    pub on_hunter_hit: Option<HunterHitFn>,
    pub ailments: Option<&'static AilmentRules>,
}

impl MonsterPort {
    /// Minimum configuration for a ported monster; optional fields default to `None`.
    pub const fn new(species: &'static SpeciesDefinition) -> Self {
        Self {
            species,
            hooks: None,
            profile: None,
            emc: None,
            directions: None,
            on_hunter_hit: None,
            ailments: None,
        }
    }
}

/// Error returned when [`register`] fails at a sub-service step.
#[derive(Debug, PartialEq, Eq)]
pub enum RegisterError {
    Species(SpeciesError),
    BehaviorUnavailable,
    Behavior(BehaviorError),
    DirectionUnavailable,
    HitUnavailable,
    AilmentsUnavailable,
}

/// Defer monster registration until `mhgu-sdk-runtime` is ready.
pub fn when_ready(init: extern "C" fn()) {
    species::when_ready(init);
}

/// Register a ported monster's species, behavior, directions, hit hook,
/// and Frontier particle model renderer on GU's game thread.
pub fn register(port: &MonsterPort) -> Result<(), RegisterError> {
    let id = port.species.id;
    SpeciesManager::current()
        .ok_or(RegisterError::Species(SpeciesError::ServiceUnavailable))?
        .register(port.species)
        .map_err(RegisterError::Species)?;

    if port.hooks.is_some() || port.profile.is_some() || port.emc.is_some() {
        let registry = BehaviorRegistry::current().ok_or(RegisterError::BehaviorUnavailable)?;
        if let Some((selector, hooks)) = port.hooks {
            registry
                .register_hooks(selector, hooks)
                .map_err(RegisterError::Behavior)?;
        }
        if let Some(profile) = port.profile {
            registry
                .register_profile(profile)
                .map_err(RegisterError::Behavior)?;
        }
        if let Some(emc) = port.emc {
            registry
                .register_emc_overlay(emc)
                .map_err(RegisterError::Behavior)?;
        }
    }

    if let Some(directions) = port.directions
        && !direction::register(id, directions)
    {
        return Err(RegisterError::DirectionUnavailable);
    }

    if let Some(on_hunter_hit) = port.on_hunter_hit
        && !hit::register(id, on_hunter_hit)
    {
        return Err(RegisterError::HitUnavailable);
    }

    if let Some(rules) = port.ailments
        && !ailments::register(id, rules)
    {
        return Err(RegisterError::AilmentsUnavailable);
    }
    crate::effects::model::install();
    Ok(())
}
