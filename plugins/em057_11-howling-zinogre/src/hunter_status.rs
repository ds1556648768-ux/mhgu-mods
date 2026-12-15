//! Adapt Howling's hunter reactions and ailments at GU's confirmed hit.
use mhgu_sdk::monster::{context::MonsterContext, hit::HunterHit};

pub(super) extern "C" fn on_hunter_hit(ctx: &MonsterContext<'_>, hit: &mut HunterHit<'_>) {
    crate::lightning::trace_contact(ctx, hit);
    // SDT 14 is em057_11's only GU 24. Vita's airborne reaction table
    // (81746C66) reduces 151 to 2. Change only this hunter's record.
    if hit.reaction() == 24 && hit.is_hunter_airborne() {
        hit.set_reaction(2);
    }
    let active = hit.thunderblight_tier();
    // 816F6562 and 816F7432 amplify subsequent hits, including physical ones.
    // The converted SDT byte is at most 127, and GU rejects ineligible hits.
    let stun = hit.stun();
    if stun > 0 {
        match active {
            1 => hit.set_stun(stun + stun / 2),
            2 => hit.set_stun(stun * 2),
            _ => {}
        }
    }
    if hit.thunder() > 0 {
        // E173C(equipment + 4, 24). An eligible em057_11 thunder hit always
        // has a GU request throughout Frontier's narrower resistance band.
        let resist = hit.thunder_resist();
        hit.set_thunder(match (active, resist) {
            (0, ..10) => 41,
            (0, 10..20) => 1,
            _ => 0, // active FZ timer is neither refreshed nor promoted
        });
    }
}
