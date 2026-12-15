//! Per-actor break awards, eyelids and model visibility for variant 11.
use crate::{lightning, port, reaction, sound, turn::Opening};
use mhgu_sdk::monster::{ActionId, context::MonsterContext};

#[derive(Default)]
pub(super) struct Eyelids {
    remainder: f32,
    interval: u8,
    closed: u8,
    seed: u16,
}

impl Eyelids {
    pub fn new(seed: u16) -> Self {
        Self {
            seed,
            ..Self::default()
        }
    }

    // 818FE0BE, with a private stream so blinking cannot change GU combat rolls.
    fn draw(&mut self, range: u16) -> u8 {
        self.seed = (176 * u32::from(self.seed.max(1)) % 0xff53) as u16;
        (self.seed % range) as u8
    }

    // 81B41792 decrements the new closure on the same tick. The one-tick
    // perception flag it writes is consumed by 816B4F8A before the next tick.
    pub fn advance(&mut self, frames: f32, forced: bool) -> bool {
        self.remainder += frames;
        let ticks = (self.remainder / 2.) as u16;
        self.remainder %= 2.;
        for _ in 0..ticks {
            self.interval = self.interval.saturating_sub(1);
            if self.interval == 0 {
                self.interval = self.draw(90) + 30;
                self.closed = self.draw(6) + 4;
            }
            if forced {
                self.closed = 2;
            }
            self.closed = self.closed.saturating_sub(1);
        }
        self.closed != 0
    }
}

pub(super) fn update(ctx: &mut MonsterContext<'_>, action: ActionId) {
    // 81B389EE, 81B38FE8 and 81B36BF2 maintain the closed-eye flag
    // through sleep and the first wake-up clip. Group 5 is death on Vita.
    let forced = match (action.group, action.slot) {
        (10, 29 | 30 | 99 | 100) | (11, _) => true,
        // 81B36BF2 clears the flag on the 108 -> 112 transition. The
        // species' control sequence owns this cursor, not GU's action phase.
        (10, 69) => match sound::active_clip(ctx) {
            Some(108) => !ctx.character().motion_ended(),
            Some(112) => false,
            _ => true,
        },
        // The GU intro combines 0:18, 0:19 and 3:15. Only the first two
        // source handlers write +2683 (81B372D0 and 81B375FA).
        _ => {
            port::source_action(action) == Some((0, 18))
                && lightning::with_tracking(ctx, |s| {
                    !matches!(s.opening, Opening::Burst | Opening::Done)
                })
                .unwrap_or(false)
        }
    };
    apply(ctx, lightning::eyelids_closed(ctx, forced));
}

pub(super) fn apply(ctx: &mut MonsterContext<'_>, closed: bool) {
    let counts = reaction::counts(ctx);
    if ctx.locally_owned() {
        let mut mask = 0;
        for &(part, threshold, bit) in port::BREAK_CREDIT {
            if counts[usize::from(part)] >= threshold {
                mask |= bit;
            }
        }
        ctx.mark_broken_parts(mask);
        // Bits 1..=3 map directly to GU part-break reward slots 1 (horn), 2 (back), 3 (forelegs).
        for slot in 1..=3u8 {
            if mask & (1 << slot) != 0 {
                ctx.report_part_break_reward(slot);
            }
        }
    }
    let mut flags = 0;
    for (part, count) in counts.into_iter().enumerate() {
        if count > 0 {
            flags |= 1 << part;
        }
    }
    if ctx.tail_detached() {
        flags |= port::TAIL_SEVERED;
    }
    if closed {
        flags |= port::EYELIDS_CLOSED;
    }
    for &(group, phases, required, forbidden) in port::BODY_GROUPS {
        let visible = phases != 0 && flags & required == required && flags & forbidden == 0;
        ctx.set_draw_group_visible(group, visible);
    }
}

// The next update restores every group using the current break and tail state.
pub(super) fn hide(ctx: &mut MonsterContext<'_>) {
    for group in 0..port::DRAW_GROUP_COUNT {
        ctx.set_draw_group_visible(group, false);
    }
}
