use mhgu_sdk::monster::ailments::{AilmentRules, HitAilment};

pub(super) static RULES: AilmentRules = AilmentRules {
    buildup: Some(buildup),
    allow_ground_hold: false,
    allow_capture: false,
    on_reaction_enter: Some(crate::reaction::enter),
    ..mhfz_sdk::monster::EMD_AILMENTS
};

// 8168A920..8168AA22 adjusts each pending weapon dose before accumulation.
// Head stun has its own hit channel. Capture tranq passes through at full value.
extern "C" fn buildup(ailment: HitAilment, amount: i16) -> i16 {
    if amount > 0 && ailment != HitAilment::Tranq {
        (amount / 2).max(1)
    } else {
        amount
    }
}
