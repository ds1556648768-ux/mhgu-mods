//! uEm048 common reaction programs (9197C0, FEC678..FECBE8).
use super::{ActionId, MonsterContext, Outcome, Player, Sample};

#[derive(Default)]
pub(super) struct Control {
    pub charged: bool,
    pitfall: f32,
}

impl Control {
    pub(super) fn new(ctx: &MonsterContext<'_>, charged: bool) -> Self {
        Self {
            charged,
            pitfall: ctx.trap_frames(),
        }
    }
}

impl Player {
    pub(super) fn begin_reaction(&mut self, ctx: &mut MonsterContext<'_>, id: ActionId) -> Outcome {
        let s = id.slot;
        if id.group == 10 {
            ctx.interrupt_emc_for_reaction();
            if matches!(s, 30 | 100) && ctx.previous_action() == ActionId::new(10, s - 1) {
                ctx.restart_ailment_timer();
            }
        }
        let part = ctx.break_reaction_part();
        let (clip, start, blend) = match (id.group, s) {
            (11, 7 | 18) => (781, 0, 6.),
            (11, 16) => (778, 0, 4.),
            (11, _) => (789, 0, 6.),
            (10, 7 | 20) => {
                let count = ctx.part_break_state(part);
                let knocked = match part {
                    5 | 6 => count % 2 == 0 && count != 0,
                    3 | 4 => s == 20,
                    _ => false,
                };
                if knocked {
                    (if part % 2 == 1 { 771 } else { 772 }, 0, 4.)
                } else {
                    (770, 0, 4.)
                }
            }
            (10, 8 | 37 | 83 | 150 | 157 | 181 | 225) => (795, 0, 0.),
            (10, 29) => (778, 0, 4.),
            (10, 30) => (779, 0, 0.),
            (10, 31) => (775, 0, 6.),
            (10, 32 | 210) => (771, 0, 4.),
            (10, 42 | 43 | 112 | 169 | 197) => (788, 0, 4.),
            (10, 68 | 69) => (773, 0, 8.),
            (10, 89 | 175 | 189 | 190) => (769, 0, 4.),
            (10, 96 | 97) => (
                780,
                if s == 97 { 76 } else { 0 },
                if s == 97 { 0. } else { 6. },
            ),
            (10, 98) => (782, 0, 0.),
            (10, 99..=102) => (781, 0, 4.),
            (10, 114..=117) if part == 7 => (787, 0, 4.),
            (10, 155) => (793, 0, 8.),
            (10, 161) => (790, 0, 4.),
            (10, 167 | 217) => (772, 0, 4.),
            (10, 171) => (792, 0, 4.),
            (10, 187) => (786, 0, 6.),
            (10, 188) => (774, 0, 0.),
            _ => (770, 0, 4.),
        };
        self.play(ctx, clip, start, blend, 1.);
        Outcome::Continue
    }

    pub(super) fn reaction(
        &mut self,
        ctx: &mut MonsterContext<'_>,
        id: ActionId,
        t: Sample,
    ) -> Outcome {
        use Outcome::*;
        let s = id.slot;
        let clip = self.clip;
        if id.group == 11 {
            if t.ended {
                if clip == 778 {
                    self.play(ctx, 779, 0, 0., 1.);
                } else {
                    if clip == 789 {
                        ctx.finish_slain_motion();
                    }
                    return Hold;
                }
            }
            return Continue;
        }
        if matches!(s, 99..=102) {
            ctx.set_trap_frames(self.control.pitfall);
        }
        match (s, clip) {
            (29 | 99, _) => {
                return if t.ended {
                    Outcome::next(10, s + 1)
                } else {
                    Continue
                };
            }
            (30, _) => {
                return if ctx.ailment_frames() <= 0. {
                    Outcome::next(10, 69)
                } else {
                    Continue
                };
            }
            (31, 775) => {
                if ctx.ailment_frames() <= 0. {
                    ctx.finish_timed_ailment();
                    self.play(ctx, 788, 0, 8., 1.);
                }
                return Continue;
            }
            (96 | 97, _) => {
                return if ctx.trap_frames() <= 0. {
                    Outcome::next(10, 98)
                } else {
                    Continue
                };
            }
            (98, 782 | 783) if t.ended => {
                self.play(ctx, clip + 1, 0, 0., 1.);
                return Continue;
            }
            (100..=102, _) => {
                return if ctx.ailment_frames() <= 0. {
                    Outcome::next(10, 97)
                } else {
                    Continue
                };
            }
            (_, 771 | 772) => {
                if t.ended {
                    if s == 32 {
                        ctx.restart_ailment_timer();
                    }
                    self.play(ctx, clip + 14, 0, 0., 1.);
                }
                return Continue;
            }
            (_, 785 | 786) => {
                let recover = match s {
                    32 => ctx.ailment_frames() <= 0.,
                    167 => self.elapsed >= 600.,
                    _ => self.elapsed >= 320.,
                };
                if recover {
                    if s == 32 {
                        ctx.finish_timed_ailment();
                    }
                    self.play(ctx, clip - 12, 0, 0., 1.);
                }
                return Continue;
            }
            (68 | 69 | 167, 773 | 774) if t.ended => {
                self.play(ctx, 788, 0, 8., 1.);
                return Continue;
            }
            (_, 795) if t.ended => {
                self.play(ctx, 796, 0, 0., 1.);
                return Continue;
            }
            (_, 796) if t.ended => {
                self.play(ctx, 774, 0, 0., 1.);
                return Continue;
            }
            (_, 788) if t.crossed(66.) => ctx.open_attack_with_flags(19, 5),
            _ => {}
        }
        if t.ended { Return } else { Continue }
    }
}
