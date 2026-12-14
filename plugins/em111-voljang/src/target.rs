use crate::with_state;
use mhfz_sdk::monster::target::{Perception, Targeting, Tracking};
use mhgu_sdk::monster::context::MonsterContext;

pub struct Target;

impl Targeting for Target {
    const PERCEPTION: Perception = Perception {
        close_range: 300.,
        missing_timer: 3600.,
    };

    fn with_tracking<R>(ctx: &MonsterContext<'_>, f: impl FnOnce(&mut Tracking) -> R) -> R {
        with_state(ctx, |s| f(&mut s.targeting))
    }
}

impl Target {
    /// Opcode `9B` (`816AB2DE`): true when the currently bound primary hunter is airborne.
    pub fn primary_is_airborne(ctx: &MonsterContext<'_>) -> bool {
        let slot = Self::with_tracking(ctx, |t| t.primary_slot())
            .or_else(|| ctx.primary_hunter().map(usize::from));
        let Some(slot) = slot else {
            return false;
        };
        ctx.airborne_hunters()
            .get(slot)
            .is_some_and(Option::is_some)
    }
}
