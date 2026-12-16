//! Voljang `81091E40` draw-group visibility, eyelid blink timer, and sky-dive vanish hide.
use crate::{port::*, with_state};
use mhgu_sdk::{
    monster::{ActionId, context::MonsterContext},
    scene::random_u32,
};

#[derive(Default)]
pub struct Blink {
    /// Vita `actor+1296` eye blink counter in 30 Hz ticks (>0 open, <0 closed).
    timer: i16,
    frac: f32,
}

impl Blink {
    pub fn tick(&mut self, frames: f32) -> bool {
        self.frac += frames * 0.5;
        while self.frac >= 1.0 {
            self.frac -= 1.0;
            if self.timer > 0 {
                self.timer -= 1;
                if self.timer <= 0 {
                    // Vita `810919C8`: sets -4 or -5 ticks when closing eyes.
                    self.timer = if (unsafe { random_u32() } & 1) == 0 {
                        -4
                    } else {
                        -5
                    };
                }
            } else if self.timer < 0 {
                self.timer += 1;
                if self.timer >= 0 {
                    // Vita `810919C8`: random 30..=89 ticks before next blink.
                    self.timer = 30 + (unsafe { random_u32() } % 60) as i16;
                }
            } else {
                self.timer = 30 + (unsafe { random_u32() } % 60) as i16;
            }
        }
        self.timer < 0
    }
}

pub(super) fn hide_all(ctx: &mut MonsterContext<'_>) {
    for group in 0..DRAW_GROUP_COUNT {
        ctx.set_draw_group_visible(group, false);
    }
}

pub(super) fn apply(ctx: &mut MonsterContext<'_>, mask: u16) {
    for &(group, _, required, forbidden) in BODY_GROUPS {
        let visible = mask & required == required && mask & forbidden == 0;
        ctx.set_draw_group_visible(group, visible);
    }
}

pub(super) fn update(ctx: &mut MonsterContext<'_>, action: ActionId, frames: f32) {
    let (vanished, mask) = with_state(ctx, |s| {
        if s.synced.vanished {
            return (true, 0u16);
        }
        let blinking = s.blink.tick(frames);
        let sleeping = action.group == 10 && matches!(action.slot, 29 | 30);
        let dead = ctx.health().0 == 0 || action.group == 11;
        let sample = ctx.character().motion_sample();
        let rage_glow = s.rage_visual_active(ctx, s.clip, sample);

        let mut mask = 0u16;
        if rage_glow {
            mask |= APPEAR_ENRAGED;
        }
        let head = ctx.part_break_state(0);
        if head >= 1 {
            mask |= APPEAR_HEAD_1;
        }
        if head >= 2 {
            mask |= APPEAR_HEAD_2;
        }
        let arm_l = ctx.part_break_state(1);
        let arm_r = ctx.part_break_state(2);
        if arm_l >= 1 || arm_r >= 1 {
            mask |= APPEAR_ARM_BROKEN;
        }
        let tail = ctx.part_break_state(6);
        if tail >= 1 {
            mask |= APPEAR_TAIL_1;
        }
        if tail >= 2 {
            mask |= APPEAR_TAIL_2;
        }
        if blinking || dead || sleeping {
            mask |= APPEAR_EYES_CLOSED;
        }
        (false, mask)
    });
    if vanished {
        hide_all(ctx);
    } else {
        ctx.mark_broken_parts(mask & (APPEAR_HEAD_2 | APPEAR_ARM_BROKEN | APPEAR_TAIL_2));
        apply(ctx, mask);
    }
}
