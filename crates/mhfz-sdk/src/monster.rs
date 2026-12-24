//! Declarative registration helper for ported Frontier monsters.

pub mod target;

use mhgu_sdk::monster::ailments::AilmentRules;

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

/// Register the GU definition and opt in to the Frontier particle renderer.
pub fn register_port(
    definition: &mhgu_sdk::monster::MonsterDefinition,
) -> Result<(), mhgu_sdk::monster::RegisterError> {
    mhgu_sdk::monster::register(definition)?;
    crate::effects::model::install();
    Ok(())
}
