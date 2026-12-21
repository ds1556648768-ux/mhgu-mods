//! Declarative registration for one or more related GU monster species.
//! Definitions stay local to the plugin. Only the individual C ABI calls cross NROs.
use super::{
    MonsterKind, MonsterSelector,
    ailments::{self, AilmentRules},
    behavior::{self, BehaviorExt, BehaviorHooks, BehaviorRegistry, EmcQueryFn, MonsterDestroyFn},
    direction::{self, AttackDirection},
    emc::EmcOverlay,
    hit::{self, AttackRateBonusFn, CombatHooks, DamageCreditFn, DamageQueuedFn, HunterHitFn},
    network::{self, CheckedCodec, Codec},
    policy::BehaviorProfile,
    program::BehaviorProgram,
    services::{
        MonsterBehaviorV2, MonsterBehaviorV3, MonsterCombatV1, MonsterCombatV2, MonsterNetworkV1,
        MonsterRegistryV1,
    },
    species::{self, MonsterBase, SpeciesDefinition, SpeciesManager, notes::MonsterNote},
};
use crate::service;

service::startup_queue!(
    @ready || MonsterBehaviorV2::behavior().is_some(),
    c"mhgu::MonsterBehaviorStartupV1",
    b"MBS1",
    "Run a plugin's monster behavior or extension setup once `mhgu-sdk-runtime` is ready.",
    "# Safety\nProvider only. Call after publishing all monster services on the init thread."
);

/// Exactly one replication mode per species. Checked codecs can reject stale actions.
pub enum Replication {
    Native(&'static Codec),
    Checked(&'static CheckedCodec),
}

/// A species and its opt-in capabilities. Selectors default to the exact variant.
pub struct MonsterEntity {
    pub species: &'static SpeciesDefinition,
    pub note: Option<&'static MonsterNote>,
    pub selector: MonsterSelector,
    pub hooks: Option<&'static BehaviorHooks>,
    /// Per-actor-class extensions are scoped to the exact CommonLarge species.
    pub behavior_ext: Option<&'static BehaviorExt>,
    pub combat: Option<&'static CombatHooks>,
    pub profile: Option<&'static BehaviorProfile>,
    pub program: Option<&'static BehaviorProgram>,
    pub emc: Option<&'static EmcOverlay>,
    pub emc_query: Option<EmcQueryFn>,
    pub directions: Option<&'static [AttackDirection]>,
    pub on_hunter_hit: Option<HunterHitFn>,
    pub on_damage_queued: Option<DamageQueuedFn>,
    pub on_damage_credit: Option<DamageCreditFn>,
    pub attack_rate_bonus: Option<AttackRateBonusFn>,
    pub ailments: Option<&'static AilmentRules>,
    pub replication: Option<Replication>,
}

impl MonsterEntity {
    pub const fn new(species: &'static SpeciesDefinition) -> Self {
        Self {
            species,
            selector: MonsterSelector::for_species(species.id),
            note: None,
            hooks: None,
            behavior_ext: None,
            combat: None,
            profile: None,
            program: None,
            emc: None,
            emc_query: None,
            directions: None,
            on_hunter_hit: None,
            on_damage_queued: None,
            on_damage_credit: None,
            attack_rate_bonus: None,
            ailments: None,
            replication: None,
        }
    }

    fn needs_behavior(&self) -> bool {
        self.hooks.is_some()
            || self.profile.is_some()
            || self.program.is_some()
            || self.emc.is_some()
    }

    fn validate(&self) -> Result<(), RegisterError> {
        let id = self.species.id;
        let matches = |s: MonsterSelector| {
            s.kind.base_id() == id.base_id()
                && !s.kind.is_small()
                && s.sub_kind.get().is_none_or(|sub| sub == id.sub_id())
        };
        if !id.is_valid_large()
            || (matches!(self.species.base, MonsterBase::Native(_))
                && (self.replication.is_some()
                    || self.combat.is_some()
                    || self.behavior_ext.is_some()))
            || (self.hooks.is_some() && !matches(self.selector))
            || self.profile.is_some_and(|p| !matches(p.selector))
            || self.program.is_some_and(|p| p.kind != id)
            || self.emc.is_some_and(|p| p.kind != id)
        {
            return Err(RegisterError::InvalidEntity(id));
        }
        // Check the complete set before publishing any species, including on older runtimes.
        if self.note.is_some() && MonsterRegistryV1::notes().is_none() {
            return Err(RegisterError::Unavailable("notes"));
        }
        if self.needs_behavior() && MonsterBehaviorV2::behavior().is_none() {
            return Err(RegisterError::Unavailable("behavior"));
        }
        if self.behavior_ext.is_some() && MonsterBehaviorV3::current().is_none() {
            return Err(RegisterError::Unavailable("behavior_ext"));
        }
        if self.combat.is_some() && MonsterCombatV2::current().is_none() {
            return Err(RegisterError::Unavailable("combat"));
        }
        if self.emc_query.is_some() && MonsterBehaviorV2::query().is_none() {
            return Err(RegisterError::Unavailable("emc_query"));
        }
        if self.directions.is_some() && MonsterCombatV1::directions().is_none() {
            return Err(RegisterError::Unavailable("directions"));
        }
        if self.ailments.is_some() && MonsterCombatV1::ailments().is_none() {
            return Err(RegisterError::Unavailable("ailments"));
        }
        if self.on_hunter_hit.is_some() && MonsterCombatV1::hit().is_none() {
            return Err(RegisterError::Unavailable("hunter_hit"));
        }
        if (self.on_damage_queued.is_some()
            || self.on_damage_credit.is_some()
            || self.attack_rate_bonus.is_some())
            && MonsterCombatV1::damage().is_none()
        {
            return Err(RegisterError::Unavailable("damage"));
        }
        match self.replication {
            Some(Replication::Native(_)) if MonsterNetworkV1::replication().is_none() => {
                Err(RegisterError::Unavailable("replication"))
            }
            Some(Replication::Checked(_)) if MonsterNetworkV1::checked().is_none() => {
                Err(RegisterError::Unavailable("checked replication"))
            }
            _ => Ok(()),
        }
    }

    fn bind(&'static self, manager: &SpeciesManager) -> Result<(), RegisterError> {
        let id = self.species.id;
        if let Some(note) = self.note {
            manager
                .register_note(id, note)
                .map_err(|e| RegisterError::Note(id, e))?;
        }
        if self.needs_behavior() {
            let api = BehaviorRegistry::current().ok_or(RegisterError::Unavailable("behavior"))?;
            let failed = |e| RegisterError::Behavior(id, e);
            if let Some(hooks) = self.hooks {
                api.register_hooks(&self.selector, hooks).map_err(failed)?;
            }
            if let Some(profile) = self.profile {
                api.register_profile(profile).map_err(failed)?;
            }
            if let Some(program) = self.program {
                api.register_program(program).map_err(failed)?;
            }
            if let Some(overlay) = self.emc {
                api.register_emc_overlay(overlay).map_err(failed)?;
            }
        }
        let check = |name, ok| {
            if ok {
                Ok(())
            } else {
                Err(RegisterError::Rejected(id, name))
            }
        };
        if let Some(callbacks) = self.behavior_ext {
            let api =
                MonsterBehaviorV3::current().ok_or(RegisterError::Unavailable("behavior_ext"))?;
            check("behavior_ext", (api.register)(id, callbacks))?;
        }
        if let Some(callbacks) = self.combat {
            let api = MonsterCombatV2::current().ok_or(RegisterError::Unavailable("combat"))?;
            check("combat", (api.register)(id, callbacks))?;
        }
        if let Some(query) = self.emc_query {
            check("emc_query", behavior::bind_emc_query(id, query))?;
        }
        if let Some(rows) = self.directions {
            check("directions", direction::bind(id, rows))?;
        }
        if let Some(hit) = self.on_hunter_hit {
            check("hunter_hit", hit::bind(id, hit))?;
        }
        if let Some(rules) = self.ailments {
            check("ailments", ailments::bind(id, rules))?;
        }
        if let Some(f) = self.on_damage_queued {
            check("damage_queued", hit::bind_damage_queued(id, f))?;
        }
        if let Some(f) = self.on_damage_credit {
            check("damage_credit", hit::bind_damage_credit(id, f))?;
        }
        if let Some(f) = self.attack_rate_bonus {
            check("attack_rate_bonus", hit::bind_attack_rate_bonus(id, f))?;
        }
        match self.replication {
            Some(Replication::Native(codec)) => check("replication", network::bind(id, codec)),
            Some(Replication::Checked(codec)) => {
                check("checked replication", network::bind_checked(id, codec))
            }
            None => Ok(()),
        }
    }
}

/// Entities share one setup callback. The destroy observer receives every actor
/// and must filter by identity before releasing any plugin-owned state.
pub struct MonsterDefinition {
    pub entities: &'static [MonsterEntity],
    pub on_destroy: Option<MonsterDestroyFn>,
}

impl MonsterDefinition {
    pub const DEFAULT: Self = Self {
        entities: &[],
        on_destroy: None,
    };
}

#[derive(Debug, PartialEq, Eq)]
pub enum RegisterError {
    Empty,
    Duplicate(MonsterKind),
    InvalidEntity(MonsterKind),
    Occupied(MonsterKind),
    Unavailable(&'static str),
    Species(MonsterKind, species::Error),
    Note(MonsterKind, species::Error),
    Behavior(MonsterKind, behavior::RegisterError),
    Rejected(MonsterKind, &'static str),
    DestroyObserver,
}

/// Call once from when_ready. Preflight IDs and availability, then install
/// all species before binding callbacks. Runtime conflicts are not rolled back.
pub fn register(definition: &MonsterDefinition) -> Result<(), RegisterError> {
    let entities = definition.entities;
    if entities.is_empty() {
        return Err(RegisterError::Empty);
    }
    let manager = SpeciesManager::current().ok_or(RegisterError::Unavailable("species"))?;
    if definition.on_destroy.is_some() && MonsterBehaviorV2::destroy().is_none() {
        return Err(RegisterError::Unavailable("on_destroy"));
    }
    for (i, entity) in entities.iter().enumerate() {
        let id = entity.species.id;
        if entities[..i].iter().any(|other| other.species.id == id) {
            return Err(RegisterError::Duplicate(id));
        }
        entity.validate()?;
        if !manager.is_available(id) {
            return Err(RegisterError::Occupied(id));
        }
    }
    for entity in entities {
        manager
            .register(entity.species)
            .map_err(|e| RegisterError::Species(entity.species.id, e))?;
    }
    if let Some(destroy) = definition.on_destroy
        && !behavior::bind_destroy(destroy)
    {
        return Err(RegisterError::DestroyObserver);
    }
    for entity in entities {
        entity.bind(&manager)?;
    }
    Ok(())
}
