use crate::with_state;
use mhfz_sdk::monster::target::{Perception, Targeting, Tracking};
use mhgu_sdk::{hunter::party::Roster,monster::context::MonsterContext};

pub struct Target;

pub fn refresh_roster(ctx:&MonsterContext<'_>){
    let Some(roster)=(unsafe{Roster::current()})else{return;};
    // A current actor/generation change invalidates old recognition and
    // pending credit. Same generation leaving the area does not reset it.
    let now=core::array::from_fn(|i|roster.get(i).map(|m|(m.actor,m.generation)));
    with_state(ctx,|s|{
        let Some(old)=s.stream.roster.replace(now)else{return;};
        if (0..4).any(|i|old[i].is_some()&&old[i]!=now[i]){
            s.tracking=Tracking::default();
            s.recovery_slot=None;
            s.brain.interrupt();
        }
    });
}

impl Targeting for Target {
    const PERCEPTION: Perception = Perception {
        close_range: 1000.,
        missing_timer: 600.,
    };

    fn position(ctx: &MonsterContext<'_>) -> Option<[f32; 3]> {
        if !ctx.locally_owned() { return ctx.primary_target_position(); }
        let (primary, fallback) = with_state(ctx, |s| (s.tracking.primary_slot(), s.recovery_slot));
        let hunters=ctx.hunters_in_area();
        primary.and_then(|slot|hunters[slot]).or_else(|| hunters[fallback?])
            .filter(|point|point.iter().all(|v|v.is_finite()))
    }

    fn with_tracking<R>(ctx: &MonsterContext<'_>, f: impl FnOnce(&mut Tracking) -> R) -> R {
        with_state(ctx, |s| f(&mut s.tracking))
    }
}
