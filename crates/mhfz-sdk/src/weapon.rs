//! Frontier weapons share one equipment group. A member composes these
//! services with its own input, action graph, resources and lifecycle.
use mhgu_sdk::combat::{
    hit::{self, HitHooks},
    melee,
};
use mhgu_sdk::weapon::{
    controller::{ControllerGroup, Exit, HunterController, Suspend, Update},
    style::{Style, manual, movement, preload, remote, rules},
};

/// Same identity and priority in every independently loaded weapon NRO.
pub static GROUP: ControllerGroup = ControllerGroup::new(u32::from_le_bytes(*b"MHFZ"), 0);

/// Converted assets reserve bank 0 for the player's full-detail effects
/// and bank 1..=4 for the corresponding GU slot of every other hunter.
pub fn effect_bank(actor: u32) -> usize {
    use mhgu_sdk::hunter::party::{self, Role};
    party::member(actor)
        .filter(|m| m.role != Role::Player)
        .map_or(0, |m| m.index() + 1)
}

/// Shared Frontier defaults. Members opt in to the motions their tables replace.
#[deprecated(note = "use Rules::EMPTY and Components::bind_hits")]
#[allow(deprecated)]
pub const RULES: rules::Rules = rules::Rules {
    deflection: Some(crate::combat::deflection),
    ..rules::Rules::EMPTY
};

/// World heading for an opener that consumes the free-movement update.
/// GU 2E5810 normally calls 27F678 before the next collision pass. Sample
/// the same stick and camera without changing the actor until GU accepts.
///
/// # Safety
/// The actor must be the local quest hunter on the game thread.
pub unsafe fn ground_facing(actor: u32) -> u16 {
    unsafe { movement::yaw(actor).wrapping_sub(movement::relative_stick_yaw(actor).unwrap_or(0)) }
}

pub extern "C" fn draw_sheathe(slot: u16, phase: u8, motion: u32) -> bool {
    matches!((slot, phase, motion), (1, 1, 5002) | (2, 1, 5003))
}

pub extern "C" fn draw_sheathe_roll(slot: u16, phase: u8, motion: u32) -> bool {
    draw_sheathe(slot, phase, motion) || matches!((slot, phase, motion), (6, 2, 5012 | 5013))
}

pub const fn controller(id: u32, update: Update, suspend: Suspend, exit: Exit) -> HunterController {
    HunterController {
        suspend: Some(suspend),
        ..HunterController::new(&GROUP, id, update, exit)
    }
}

/// Use the converted DAT pair for every contact, without a per-plugin lookup.
pub extern "C" fn fixed_weights<const PAIR: u16>(
    _: melee::StrikeSource,
    _: melee::DamageKind,
) -> melee::HitzoneWeights {
    let [cut, blunt] = PAIR.to_le_bytes();
    melee::HitzoneWeights { cut, blunt }
}

pub struct Components {
    pub rules: &'static rules::Rules,
    pub strike_weights: melee::StrikeWeights,
    pub preload: preload::Prepare,
    pub playback: &'static remote::Playback,
    pub sheathe: Option<&'static remote::Sheathe>,
    pub manual: &'static str,
}

impl Components {
    /// Bind a style with per-hunter state for player, replay and simulation.
    /// # Safety
    /// Same contract as bind. Callbacks must also support concurrent hunters.
    #[deprecated(note = "use Components::bind_multi_hits")]
    #[allow(deprecated)]
    pub unsafe fn bind_multi(self, style: &'static Style) -> bool {
        unsafe { self.bind(style) && mhgu_sdk::hunter::party::enable_style(style.id) }
    }

    /// Bind once, immediately after registering the style or expanded weapon.
    /// # Safety
    /// All callbacks and resources must remain resident for the hunt.
    #[deprecated(note = "use Components::bind_hits")]
    #[allow(deprecated)]
    pub unsafe fn bind(self, style: &'static Style) -> bool {
        let weights = melee::bind_strike_weights(style.id, self.strike_weights);
        unsafe { self.bind_components(style) && weights }
    }

    /// # Safety
    /// Call once after registering a style. All callbacks must stay resident.
    pub unsafe fn bind_hits(self, style: &'static Style, mut hooks: HitHooks) -> bool {
        hooks.weights = Some(self.strike_weights);
        hooks.deflection.get_or_insert(crate::combat::deflection);
        unsafe { self.bind_components(style) && hit::bind(style.id, &hooks) }
    }

    /// # Safety
    /// As for bind_hits, with isolated state for each controlled hunter.
    pub unsafe fn bind_multi_hits(self, style: &'static Style, hooks: HitHooks) -> bool {
        unsafe { self.bind_hits(style, hooks) && mhgu_sdk::hunter::party::enable_style(style.id) }
    }

    unsafe fn bind_components(self, style: &'static Style) -> bool {
        let id = style.id;
        let manual = manual::bind(id, self.manual);
        let rules = rules::bind(id, self.rules);
        let preload = unsafe { preload::bind(id, self.preload) };
        let sheathe = self
            .sheathe
            .is_none_or(|s| unsafe { remote::bind_sheathe(id, s) });
        let playback = unsafe { remote::bind_playback(id, self.playback) };
        crate::effects::model::install();
        manual && rules && preload && sheathe && playback
    }
}
