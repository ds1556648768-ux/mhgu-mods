//! Per-actor motion cursor for the commands dispatched by MH4U 855A60.
//! The GU interpreter owns decisions and resumes at the next instruction.
use crate::{body, charge::Charge, effects, shells::Swarm};
use mhgu_sdk::{
    geometry::Angle,
    monster::{
        ActionId,
        context::{AttackChannel, MonsterContext},
    },
};

mod combat;
mod movement;
mod reaction;

#[derive(Clone, Copy, Default)]
pub enum Outcome {
    #[default]
    Continue,
    Hold,
    Return,
    Chain(ActionId),
}

impl Outcome {
    fn next(group: u8, slot: u8) -> Self {
        Self::Chain(ActionId::new(group, slot))
    }
}

#[derive(Default)]
pub struct Player {
    pub action: Option<ActionId>,
    clip: u16,
    previous: f32,
    elapsed: f32,
    wait_after_end: f32,
    pub target_found: Option<bool>,
    speed: f32,
    outcome: Outcome,
    movement: movement::Movement,
    control: reaction::Control,
    fx: effects::Motion,
    back_bugs: effects::BackBugs,
    swarm: Swarm,
    back: body::Back,
}

#[derive(Clone, Copy)]
struct Sample {
    before: f32,
    now: f32,
    ended: bool,
}

impl Sample {
    fn crossed(self, at: f32) -> bool {
        self.before < at && at <= self.now
    }
    // Integrate only the part of the motion interval inside the source gate.
    fn over(self, start: f32, end: f32) -> f32 {
        (self.now.min(end) - self.before.max(start)).max(0.)
    }
}

impl Player {
    fn play(
        &mut self,
        ctx: &mut MonsterContext<'_>,
        clip: u16,
        start: u32,
        blend: f32,
        speed: f32,
    ) {
        self.clip = clip;
        self.previous = start as f32;
        self.elapsed = 0.;
        self.speed = speed;
        self.fx.clear();
        self.movement.enter(ctx, clip);
        ctx.play_clip_blended(clip, start, blend);
        ctx.set_motion_speed(speed);
        self.fx.tick(
            ctx,
            clip,
            start as f32 - 1.,
            start as f32,
            self.control.charged,
        );
    }

    fn rate(&mut self, ctx: &mut MonsterContext<'_>, speed: f32) {
        if speed != self.speed {
            self.speed = speed;
            ctx.set_motion_speed(speed);
        }
    }

    fn start(&mut self, ctx: &mut MonsterContext<'_>, id: ActionId, charge: Charge) -> Outcome {
        use Outcome::*;
        self.movement.land(ctx);
        self.action = Some(id);
        self.wait_after_end = 0.;
        self.target_found = None;
        self.outcome = Continue;
        self.clip = 0;
        self.fx.clear();
        ctx.close_attacks();
        self.control = reaction::Control::new(ctx, charge.active);
        if crate::port::emc_at_entry(id, |q| crate::query(ctx, q)) {
            return Return;
        }
        let s = id.slot;
        let fast = |rate| if charge.active { rate } else { 1. };
        let (clip, start, blend, speed) = match (id.group, s) {
            (0, 255) => return Return,
            (0, 0 | 1) => (1, 0, 4., 1.),
            (0, 2) | (1, 22 | 27) => (10, 0, 4., 1.),
            (0, 3) => (47, 0, 4., 1.),
            (1, 0) => (2, 0, 4., 1.),
            (1, 1) => (12, 0, 4., 1.),
            (1, 2) => (788, 0, 4., 1.),
            (1, 3 | 20) => (20, if s == 20 { 70 } else { 0 }, 4., 1.),
            (1, 4 | 21) => (24, if s == 21 { 6 } else { 0 }, 4., 1.),
            (1, 5) => (25, 0, 2., 1.),
            (1, 6 | 15..=17) => (19, 0, 4., 1.),
            (1, 28..=30) => (19, 36, 0., 1.),
            (1, 31) => (19, 40, 10., 1.),
            (1, 32 | 33) => (19, 30, if s == 33 { 20. } else { 10. }, 1.),
            (1, 9 | 34 | 37..=39 | 42 | 43) => (788, 0, 4., 0.7),
            (1, 12) => (547, 0, 0., 1.),
            (1, 14 | 35 | 40) => (15, 0, 4., 1.),
            (1, 18) => (13, 0, 4., 1.),
            (1, 19 | 23) => (39, 0, 2., 1.),
            (1, 26) => (791, 0, 4., 1.),
            (1, 36 | 41) => (773, 0, 8., 1.),
            (2, 0 | 7 | 8 | 21 | 40) => (3, 0, 4., 1.),
            (2, 1 | 2 | 32 | 33 | 36 | 78) | (13, 1) => {
                let Some(target) = ctx.target_yaw() else {
                    return Return;
                };
                let delta = Angle::from_units(ctx.yaw()).delta_to(target);
                if delta.unsigned_abs() < 546 {
                    return Return;
                }
                let long = id.group == 13;
                let clip = if long { 26 } else { 8 } + u16::from(delta < 0);
                (
                    clip,
                    0,
                    if long { 4. } else { 2. },
                    if matches!(s, 32 | 33 | 36) {
                        if charge.active { 1.35 } else { 1.3 }
                    } else {
                        fast(1.25)
                    },
                )
            }
            (2, 3) => (22, 0, 0., 1.),
            (2, 5 | 38) => (27, 0, 4., fast(1.15)),
            (2, 6 | 39) => (26, 0, 4., fast(1.15)),
            (2, 10 | 71..=77 | 79 | 80) => (
                28,
                if s == 71 { 20 } else { 0 },
                if s == 71 { 10. } else { 2. },
                if charge.active { 1. } else { 0.9 },
            ),
            (2, 15 | 29 | 35 | 45 | 46 | 82) => (537, 0, if s == 46 { 4. } else { 2. }, 1.),
            (2, 19 | 30 | 81) => (5, 0, 4., 1.),
            (2, 22) => (23, 0, 4., fast(1.15)),
            (2, 26) => (9, 0, 2., fast(1.3)),
            (2, 41) => (35, 0, 4., 1.),
            (2, 42) => (34, 0, 4., 1.),
            (2, 47..=52 | 61..=70) => (
                516 + u16::from(s % 2 == 0),
                if s >= 63 { 14 } else { 0 },
                if s >= 63 { 10. } else { 4. },
                fast(1.2),
            ),
            (3, 1 | 4) => (37, 0, 4., 1.),
            (3, 6 | 9) => (38, 0, 0., 1.),
            (3, 7) => (40, 0, 4., 1.),
            (3, 8) => (41, 0, 0., 1.),
            (3, 10..=12) => (46, 0, 4., 1.),
            (7, _) => return self.begin_attack(ctx, s, charge.active),
            (10 | 11, _) => return self.begin_reaction(ctx, id),
            (13, 2) => (537, 0, 4., 1.),
            (13, 3) => (545, 0, 4., 1.),
            (13, 5) => (14, 0, 4., 1.),
            (13, 6) => (39, 0, 4., 1.),
            (8, 0) | (9, 0..=2) => return Hold,
            _ => return Return,
        };
        self.play(ctx, clip, start, blend, speed);
        match (id.group, s) {
            (1, 4 | 21) => ctx.open_attack_with_flags(54, 0x1400),
            (3, 7 | 8) => ctx.open_attack_with_flags(63, 3),
            _ => {}
        }
        Continue
    }

    pub fn advance(
        &mut self,
        ctx: &mut MonsterContext<'_>,
        id: ActionId,
        entry: bool,
        charge: Charge,
    ) -> Outcome {
        let dt = ctx.character().scene_frames();
        let dt = if dt.is_finite() {
            dt.clamp(0., 120.)
        } else {
            0.
        };
        self.swarm.advance(ctx, dt, id.group == 11);
        body::update(ctx);
        let outcome = if entry {
            self.start(ctx, id, charge)
        } else if !matches!(self.outcome, Outcome::Continue) {
            // A takeover after the end pulse must retain the exact follow-up.
            self.outcome
        } else if self.wait_after_end > 0. {
            self.wait_after_end -= dt;
            if self.wait_after_end <= 0. {
                Outcome::Return
            } else {
                Outcome::Continue
            }
        } else {
            self.elapsed += dt;
            let frame = ctx.character().motion_frame();
            let wrapped = frame.frame + 0.01 < self.previous;
            let end = frame.ended || wrapped || (frame.end > 0. && frame.frame >= frame.end);
            let now = if wrapped {
                self.previous.max(frame.end)
            } else {
                frame.frame
            };
            let sample = Sample {
                before: self.previous,
                now,
                ended: end,
            };
            self.previous = frame.frame;
            self.fx
                .tick(ctx, self.clip, sample.before, sample.now, charge.active);
            self.movement.update(ctx, id, self.clip, sample);
            crate::audio::motion(ctx, id, self.clip, charge.active, |frame| {
                sample.crossed(frame)
            });
            if id.group != 11 {
                self.swarm
                    .discharge(ctx, id, self.clip, |at| sample.crossed(at));
                self.swarm
                    .extra(ctx, self.clip, charge.active, |at| sample.crossed(at));
            }
            let sampled_clip = self.clip;
            let result = match id.group {
                7 => self.attack(ctx, id, sample, charge.active),
                10 | 11 => self.reaction(ctx, id, sample),
                _ => self.common(ctx, id, sample, charge),
            };
            // A new clip must not consume the preceding clip's interval.
            use crate::port::{self, EmcTimer};
            if self.clip != sampled_clip || !matches!(result, Outcome::Continue | Outcome::Return) {
                result
            } else if end
                && matches!(result, Outcome::Return)
                && !ctx.locally_owned()
                && let Some(repeat) = port::emc_guest_wait(id, sampled_clip)
            {
                // A guest loops until a new packet or local ownership. On
                // takeover the current cycle still runs to its own end.
                ctx.close_attacks();
                self.play(ctx, repeat, 0, 0., 1.);
                Outcome::Continue
            } else {
                match port::emc_timer(id, sampled_clip) {
                    EmcTimer::Past(frames) => {
                        if self.elapsed > frames {
                            Outcome::Return
                        } else {
                            Outcome::Continue
                        }
                    }
                    EmcTimer::FromStart(frames) => {
                        if self.elapsed >= frames {
                            Outcome::Return
                        } else {
                            Outcome::Continue
                        }
                    }
                    EmcTimer::AfterEnd(frames) if end && matches!(result, Outcome::Return) => {
                        // The end pulse arms the timer. Only subsequent ticks consume it.
                        self.wait_after_end = frames;
                        Outcome::Continue
                    }
                    _ if matches!(result, Outcome::Continue)
                        && port::emc_crossed(
                            id,
                            sampled_clip,
                            |at| sample.crossed(f32::from(at)),
                            |selector| crate::query(ctx, selector),
                        ) =>
                    {
                        Outcome::Return
                    }
                    _ => result,
                }
            }
        };
        if matches!(self.outcome, Outcome::Continue)
            && matches!(outcome, Outcome::Return | Outcome::Chain(_))
        {
            ctx.close_attacks();
        }
        if matches!(outcome, Outcome::Return)
            && self.target_found.is_none()
            && ctx.locally_owned()
            && let Some(kind) = crate::port::emc_target_kind(id)
        {
            self.target_found = Some(crate::interaction::choose(ctx, kind));
        }
        self.outcome = outcome;
        let coat = match self.clip {
            24 if id.group == 1 => self.previous >= 36.,
            25 => self.previous < 16.,
            _ => charge.active,
        };
        let closed = matches!(self.clip, 778 | 779 | 789) || id.group == 11;
        body::draw(ctx, coat, closed);
        self.back_bugs.update(ctx, charge);
        self.back.update(ctx, id, self.clip);
        outcome
    }

    fn common(
        &mut self,
        ctx: &mut MonsterContext<'_>,
        id: ActionId,
        t: Sample,
        charge: Charge,
    ) -> Outcome {
        use Outcome::*;
        let s = id.slot;
        match (id.group, s) {
            (1, 4 | 21) if t.crossed(26.) && charge.active => {
                ctx.open_attack_channel(AttackChannel::Secondary, 51, 0x400)
            }
            // These alternate entries have no caller in the em049 script.
            (1, 20) if t.crossed(182.) && charge.level >= 100 => return Outcome::next(1, 4),
            (1, 17 | 30 | 31) if charge.level >= 100 && (t.crossed(190.) || t.ended) => {
                return Outcome::next(1, 4);
            }
            (1, 17 | 30 | 31) if t.crossed(212.) => {
                return Outcome::next(
                    1,
                    match s {
                        17 => 30,
                        30 => 29,
                        _ => 28,
                    },
                );
            }
            (1, 9 | 34 | 37..=39 | 42 | 43) if t.crossed(66.) => ctx.open_attack_with_flags(19, 5),
            (1, 14) if t.ended && self.clip == 15 => {
                self.play(ctx, 779, 0, 4., 1.);
                return Continue;
            }
            (1, 26) => {
                for (at, flags) in [(54., 0xa), (186., 0x1a)] {
                    if t.crossed(at) {
                        ctx.open_attack_with_flags(65, flags);
                        ctx.open_attack_channel(AttackChannel::Secondary, 67, 0x1a);
                    }
                }
            }
            (1, 40) if t.ended => return Outcome::next(1, 41),
            (1, 41) if t.crossed(178.) || t.ended => return Outcome::next(1, 42),
            (2, 8 | 21 | 40) if self.clip == 3 && t.ended => {
                if s == 8 {
                    self.play(ctx, 21, 38, 4., 1.);
                } else {
                    self.play(ctx, 4, 0, 4., 1.);
                }
                return Continue;
            }
            (2, 10 | 71..=77 | 79 | 80) if t.crossed(60.) => self.rate(ctx, 0.8),
            (2, 46) if t.crossed(68.) => {
                ctx.open_attack_with_flags(if charge.active { 60 } else { 11 }, 3)
            }
            (3, 7) if self.clip == 40 && t.ended => {
                self.play(ctx, 41, 0, 0., 1.);
                return Continue;
            }
            (3, 10..=12) if self.clip == 46 && t.ended => {
                self.play(ctx, 47, 0, 0., 1.);
                return Continue;
            }
            (13, 1 | 2 | 5) if t.ended => return Outcome::next(13, s + 1),
            (13, 3) if t.ended => return Outcome::next(2, 10),
            _ => {}
        }
        if t.ended { Return } else { Continue }
    }
}
