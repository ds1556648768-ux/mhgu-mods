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
