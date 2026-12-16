//! Group 7. Keep HDE channel serials alive across the landing phase of a
//! single attack. A new accepted action closes the previous pair.
use super::{ActionId, AttackChannel, MonsterContext, Outcome, Player, Sample};

impl Player {
    pub(super) fn begin_attack(
        &mut self,
        ctx: &mut MonsterContext<'_>,
        s: u8,
        charged: bool,
    ) -> Outcome {
        let fast = |v| if charged { v } else { 1. };
        // 848310, 853704 and 854088 read the same synchronized action
        // word. The last paw uses > 50, the two earlier gates use >= 50.
        let roll = ctx.action_seed() % 100;
        let (clip, start, blend, speed) = match s {
            176 | 177 if crate::g_rank() && roll > 50 => return Outcome::next(7, s + 39),
            2 | 3 | 6 | 7 | 68 | 69 | 188 | 189 if crate::g_rank() && roll >= 50 => {
                (570 + u16::from(s % 2), 0, 0., 1.)
            }
            0 | 1 | 207 | 208 => {
                let follow = s >= 207;
                let right = matches!(s, 1 | 208);
                (
                    if right { 530 } else { 527 },
                    if follow { 10 } else { 0 },
                    if follow { 10. } else { 4. },
                    if charged { 0.9 } else { 0.75 },
                )
            }
            2 | 3 | 6 | 7 | 16 | 68 | 69 | 188 | 189 => (
                513 + u16::from(s % 2 != 0 || s == 16),
                if s == 16 { 42 } else { 0 },
                0.,
                fast(1.2),
            ),
            4 | 5 => (522 + u16::from(s == 5), 0, 4., 1.),
            14 => (29, 0, 4., 1.),
            15 => (515, 0, 0., fast(1.2)),
            20 | 21 | 31 | 86 | 100 | 205 | 209 => (
                524,
                match s {
                    20 | 21 => 46,
                    31 => 60,
                    _ => 0,
                },
                if s == 31 { 14. } else { 4. },
                fast(1.2),
            ),
            22 | 51 | 52 | 201 => {
                let short = matches!(s, 52 | 201);
                (
                    534,
                    if short { 100 } else { 0 },
                    if short { 10. } else { 4. },
                    fast(1.25),
                )
            }
            53 | 112 => (533, 46, 0., fast(1.25)),
            32..=34 | 61..=63 | 66 | 87 | 211..=213 => {
                let short = matches!(s, 32 | 61);
                (
                    543,
                    if short { 10 } else { 0 },
                    if short { 14. } else { 2. },
                    fast(1.15),
                )
            }
            35 | 36 | 54 | 67 | 200 => (
                537,
                if s == 200 { 50 } else { 0 },
                if s == 200 { 10. } else { 2. },
                fast(1.25),
            ),
            40 | 192..=197 | 204 => (541, 0, 2., fast(1.15)),
            65 => (545, 0, 4., 1.),
            85 | 198 | 203 | 206 | 210 => (
                542,
                match s {
                    85 => 0,
                    206 | 210 => 38,
                    _ => 10,
                },
                if s == 85 { 2. } else { 10. },
                0.9,
            ),
            89 => (551, 0, 4., 1.),
            90 | 91 => (if s == 90 { 8 } else { 9 }, 0, 2., fast(1.3)),
            109 => (538, 0, 4., 1.),
            113 | 115 => (20, 0, 4., 0.6),
            126 | 127 => (if s == 126 { 550 } else { 549 }, 0, 10., 1.),
            160 | 168 | 177 | 216 => (552, 0, 0., 1.),
            164 | 172 | 176 | 215 => (553, 0, 0., 1.),
            186 | 187 => (if s == 186 { 556 } else { 555 }, 0, 0., 1.),
            190 | 191 => (if s == 190 { 513 } else { 514 }, 24, 0., fast(1.2)),
            217 | 220 => (572, 0, 0., 1.),
            218 | 219 => (573, 0, 0., 1.),
            _ => return Outcome::Return,
        };
        self.play(ctx, clip, start, blend, speed);
        match clip {
            527 | 530 => ctx.open_attack_with_flags(if charged { 59 } else { 1 }, 1),
            513 | 514 if s >= 190 => ctx.open_attack_with_flags(48 + clip - 513, 8),
            513 => ctx.open_attack(if charged { 55 } else { 4 }),
            514 => ctx.open_attack(if charged { 56 } else { 7 }),
            515 => ctx.open_attack(55),
            524 => ctx.open_attack_with_flags(9, 3),
            538 => ctx.open_attack(if charged { 66 } else { 31 }),
            541 => {
                ctx.open_attack_with_flags(17, 8);
                ctx.open_attack_channel(AttackChannel::Secondary, 18, 0x18);
            }
            542 => ctx.open_attack(24),
            545 => ctx.open_attack(20),
            549 | 550 => ctx.open_attack_with_flags(52, 1),
            551 => {
                ctx.open_attack_with_flags(if charged { 69 } else { 28 }, 8);
                ctx.open_attack_channel(AttackChannel::Secondary, 30, 0x10);
            }
            572 | 573 => ctx.open_attack_with_flags(72 + clip - 572, 8),
            _ => {}
        }
        Outcome::Continue
    }

    pub(super) fn attack(
        &mut self,
        ctx: &mut MonsterContext<'_>,
        id: ActionId,
        t: Sample,
        charged: bool,
    ) -> Outcome {
        use Outcome::*;
        let s = id.slot;
        let clip = self.clip;
        let next = |slot| Outcome::next(7, slot);
        let fast = |v| if charged { v } else { 1. };
        match clip {
            // 847D58, hind-leg sweep and its accelerated counter.
            527 | 530 => {
                if t.crossed(36.) {
                    self.rate(ctx, if charged { 1. } else { 0.9 });
                    ctx.open_attack_with_flags(if charged { 59 } else { 1 }, 1);
                }
                if s >= 207 {
                    if t.crossed(50.) {
                        self.rate(ctx, 3.);
                    }
                    if t.crossed(70.) {
                        self.rate(ctx, if charged { 1. } else { 0.9 });
                    }
                }
                if t.ended {
                    self.play(ctx, clip + 1, 0, 0., 1.);
                    return Continue;
                }
            }
            549 | 550 if t.ended => {
                self.play(ctx, if clip == 550 { 531 } else { 528 }, 0, 0., 1.);
                return Continue;
            }
            528 | 531 if t.ended => {
                self.play(ctx, clip + 1, 0, 0., 1.);
                if matches!(s, 126 | 127) {
                    ctx.open_attack(2);
                }
                return Continue;
            }
            529 | 532 if s >= 207 && t.crossed(40.) => self.rate(ctx, 0.7),
            // 848310, 853704, 854088. Paired wind-ups and follow-ups
            // retain the initiating side until another action is accepted.
            513 | 514 => {
                if t.crossed(102.) {
                    let follow = match s {
                        6 => 160,
                        7 => 164,
                        16 | 189 => 186,
                        68 => 168,
                        69 => 172,
                        188 => 187,
                        168 => 176,
                        172 => 177,
                        _ => 0,
                    };
                    if follow != 0 {
                        return next(follow);
                    }
                }
                if matches!(s, 160 | 164 | 176 | 177) {
                    if t.crossed(64.) {
                        self.rate(ctx, 0.85);
                    }
                    if t.crossed(130.) {
                        self.rate(ctx, 0.9);
                    }
                }
            }
            552 | 553 if t.ended => {
                let side = u16::from(clip == 552);
                if matches!(s, 215 | 216)
                    || (matches!(s, 160 | 164 | 168 | 172)
                        && crate::g_rank()
                        && ctx.action_seed() % 100 >= 50)
                {
                    self.play(ctx, 570 + side, 24, 0., 1.);
                } else {
                    self.play(ctx, 513 + side, 24, 0., fast(1.2));
                    let row = if !charged {
                        22
                    } else if matches!(s, 176 | 177) {
                        61
                    } else {
                        57
                    };
                    ctx.open_attack(row + side);
                }
                return Continue;
            }
            555 | 556 => {
                return if self.elapsed >= 52. {
                    next(s + 4)
                } else {
                    Continue
                };
            }
            570 | 571 if t.ended => {
                return next(match s {
                    215 | 216 => 220,
                    160 | 164 | 168 | 172 => 218,
                    _ => 217,
                });
            }
            573 if s == 219 && t.crossed(62.) => return next(172),
            29 if t.ended => return next(15),
            515 if t.ended => return next(16),
            522 | 523 if t.ended => return next(if s == 4 { 21 } else { 20 }),
            // 84A59C. 520 loops until ground contact, then the fatigued
            // variant uses its own lengthy landing.
            524 if t.ended => {
                self.play(ctx, 520, 0, 0., fast(1.25));
                return Continue;
            }
            520 => {
                if t.now >= 18.
                    && (t.ended
                        || self.elapsed >= 48.
                        || ctx.simulation_position()[1] <= ctx.ground_height() + 1.)
                {
                    self.play(
                        ctx,
                        if ctx.is_fatigued() { 525 } else { 521 },
                        0,
                        0.,
                        fast(1.25),
                    );
                }
                return Continue;
            }
            521 | 525 => match s {
                100 if t.crossed(70.) => return next(5),
                205 if t.crossed(68.) => return next(206),
                209 if t.crossed(68.) => return next(210),
                _ => {}
            },
            533 | 534 if t.ended => {
                self.play(ctx, 535, 0, 0., fast(1.15));
                return Continue;
            }
            535 => {
                if t.ended || t.now >= 72. {
                    self.play(ctx, 536, 0, 0., fast(1.15));
                    ctx.open_attack(50);
                }
                return Continue;
            }
            536 if matches!(s, 51..=53) && t.crossed(194.) => return next(126),
            // 84B548 charges through the target and turns on the brake.
            537 => {
                if t.crossed(68.) {
                    ctx.open_attack_with_flags(if charged { 60 } else { 11 }, 3);
                }
                if t.ended {
                    let jump = matches!(s, 54 | 67);
                    self.play(
                        ctx,
                        if jump { 540 } else { 539 },
                        0,
                        if jump { 2. } else { 0. },
                        if ctx.is_fatigued() { 0.75 } else { fast(1.15) },
                    );
                    return Continue;
                }
            }
            539 if s == 36 && t.crossed(80.) => return Outcome::next(1, 32),
            540 if t.ended => return next(if s == 67 { 112 } else { 53 }),
            541 if t.crossed(80.) => match s {
                192 => return next(198),
                193 => return Outcome::next(2, 71),
                194..=197 => return Outcome::next(2, 63 + 2 * (s - 194)),
                204 => return next(203),
                _ => {}
            },
            542 => {
                if t.crossed(40.) {
                    self.rate(ctx, 0.95);
                }
                if s == 203 && t.crossed(144.) {
                    return next(5);
                }
                if s == 206 && t.crossed(106.) {
                    return next(207);
                }
            }
            // 84C280 samples the volley basis once, before the two spins.
            543 | 544 => {
                let second = clip == 544;
                if t.crossed(if second { 58. } else { 88. }) {
                    self.swarm
                        .volley(ctx, id, second, charged, self.movement.volley_yaw());
                }
                let paired = matches!(s, 32 | 61 | 63 | 87 | 212 | 213);
                if !second && paired && t.crossed(110.) {
                    self.play(ctx, 544, 0, 0., fast(1.15));
                    return Continue;
                }
                if s >= 211 && (second || !paired) {
                    if t.crossed(88.) {
                        self.rate(ctx, 1.42);
                    }
                } else if t.crossed(110.) {
                    self.rate(ctx, 0.85);
                }
                if s == 33 && t.crossed(200.) {
                    return Outcome::next(1, 33);
                }
                if s == 34 && t.crossed(120.) {
                    return next(198);
                }
            }
            545 if t.ended => {
                self.play(ctx, 547, 0, 0., 1.);
                return Continue;
            }
            547 if self.elapsed > 12. => return Outcome::next(1, 12),
            20 => {
                if t.crossed(60.) {
                    self.rate(ctx, 0.75);
                }
                if t.crossed(278.) {
                    self.play(ctx, 24, 0, 6., 0.9);
                    ctx.open_attack_with_flags(53, 0x400);
                    return Continue;
                }
            }
            24 if t.crossed(122.) => self.rate(ctx, 0.75),
            _ => {}
        }
        if t.ended { Return } else { Continue }
    }
}
