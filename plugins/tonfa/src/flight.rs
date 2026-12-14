use crate::program::param;
use mhfz_sdk::combat::{EvadeClock, EvadeDistance};
use mhgu_sdk::{motion::MotionFrame, weapon::style::movement};

// FZ 81ED37F8 and 81ED2E5A integrate once per 30 Hz update. The hunter
// LMT supplies the takeoff height before the downward velocity takes over.
const GRAVITY: f32 = -12. / 11.;
#[derive(Default)]
pub struct Flight {
    vertical: f32,
    forward: f32,
    gravity: f32,
    tick_fraction: f32,
    relaunches: u8,
    air_changes: u8,
    rebound: bool,
}
impl Flight {
    pub fn enter(&mut self, state: u8) -> bool {
        self.tick_fraction = 0.;
        if matches!(state, 11 | 12 | 23 | 40..=43 | 114..=117 | 145..=152) {
            [self.relaunches, self.air_changes] = param(1518).to_le_bytes();
        }
        match state {
            11 | 12 | 23 => {
                self.vertical = 0.;
                self.gravity = GRAVITY;
                self.forward = match state {
                    11 => 7.5,
                    12 => -5.,
                    _ => 10.,
                };
            }
            9 => {
                self.vertical = 0.;
                self.forward = 0.;
                self.gravity = -8. / 11.;
            }
            55 => {
                self.vertical = 40.;
                self.forward = 7.;
                self.gravity = -10.;
            }
            56 => {
                self.vertical = 20.;
                self.forward = 15.;
                self.gravity = -2.5;
            }
            25 => {
                self.gravity = self.gravity.min(GRAVITY);
                self.forward = 0.;
            }
            26 => {
                self.vertical = -6. * GRAVITY;
                self.gravity = GRAVITY;
                self.forward = 0.;
            }
            34 => {
                self.forward = 0.;
                self.rebound = true;
            }
            143 | 144 => {
                self.forward = 0.;
                if self.air_changes > 0 {
                    self.air_changes -= 1;
                    self.vertical = 0.;
                    self.gravity = f32::from_bits(0xbf1e412a);
                }
            }
            52..=54 => {
                self.forward = 0.;
                if self.relaunches > 0 {
                    self.relaunches -= 1;
                    self.vertical = 0.;
                    self.gravity = -8. / 11.;
                }
            }
            40..=43 | 114..=117 | 145..=148 => {
                self.vertical *= 0.5;
                self.forward = 0.;
                self.gravity = -4. / 11.;
            }
            149..=152 => {
                self.vertical = 0.;
                self.forward = 0.;
                self.gravity = -4. / 11.;
            }
            _ => return false,
        }
        true
    }
    fn bounce(&mut self, base: usize, martial_king: usize) {
        self.gravity = GRAVITY;
        self.vertical = -GRAVITY * f32::from(param(base) + param(martial_king));
    }

    pub unsafe fn update(
        &mut self,
        actor: u32,
        state: u8,
        clip: u16,
        sample: MotionFrame,
        hit: bool,
    ) -> Option<u8> {
        // A hit with the aerial kick rebounds immediately (81ED2470).
        if hit && state == 56 {
            return Some(34);
        }
        if state == 34 && self.rebound {
            if clip == 1448 && (sample.blend > 0. || sample.frame < 20.) {
                return None;
            }
            self.rebound = false;
            self.bounce(1528, 1534); // 81ED229C, short kick rebound.
        }
        if hit {
            match state {
                52..=54 => self.bounce(1526, 1532), // 81ED30B0.
                149..=152 => self.bounce(1530, 1536), // 81ED2AD8.
                _ => {}
            }
        }
        // 81ED0FCC starts the steep descent at the loop entry, not at the
        // end of the first cycle. All four dodge clips restart at frame 42.
        if matches!(state, 145..=148) && sample.restart > 0. && sample.frame >= sample.restart {
            self.gravity = -48. / 11.;
        }
        // 81ED30B0 restores normal gravity during the first slash clip.
        let slash_fall = match clip {
            1435 => 36.,
            1436 => 40.,
            1437 => 46.,
            _ => f32::INFINITY,
        };
        let resume_fall = sample.blend <= 0.
            && (matches!(state, 52..=54) && sample.frame >= slash_fall
                || matches!(state, 149..=152) && sample.frame >= 28.); // 81ED2AD8
        if (clip == 1445 || resume_fall) && self.gravity > GRAVITY {
            self.gravity = GRAVITY;
        }
        // The pierce accelerates only after the blend and the authored gate.
        if state == 9 && sample.blend <= 0. && sample.frame >= 26. {
            self.gravity = -32. / 11.;
        }
        let launch = matches!(state, 11 | 12 | 23)
            && clip != 1445
            && (sample.blend > 0. || sample.frame < 52.);
        if launch && state != 23 {
            return None;
        }
        let mut ticks = 0.5 * unsafe { movement::motion_frames(actor) };
        if !ticks.is_finite() || ticks <= 0. {
            return None;
        }
        if launch {
            unsafe { movement::displace_forward(actor, 10. * ticks) };
            return None;
        }
        if matches!(state, 145..=152) {
            // 81ED0FCC / 81ED2AD8 pass mhfdat +1552..+1623 to 81811C5E.
            let (distance, start, end) = if state < 149 {
                (200., 10., 40.)
            } else {
                (100., 0., 30.)
            };
            let travel = match state {
                145 | 149 => EvadeDistance::forward(distance, start, end),
                146 | 150 => EvadeDistance::side(distance, start, end),
                147 | 151 => EvadeDistance::side(-distance, start, end),
                _ => EvadeDistance::forward(-distance, start, end),
            };
            unsafe { travel.apply(actor, sample, EvadeClock::WeaponMotion) };
        }
        if state == 23 {
            self.forward = 17.5;
        }
        // FZ updates velocity once per tick. Distribute that displacement
        // over GU's fractional updates without applying gravity twice.
        while ticks > 0. {
            if self.tick_fraction == 0. {
                match state {
                    55 if self.vertical <= -261.82 => self.gravity = 0.,
                    56 if self.vertical <= -130.91 => self.gravity = 0.,
                    55 if self.vertical <= 0. => self.gravity = -48. / 11.,
                    56 if self.vertical <= 0. => self.gravity = -24. / 11.,
                    _ => {}
                }
                self.vertical += self.gravity;
            }
            let part = ticks.min(1. - self.tick_fraction);
            ticks -= part;
            self.tick_fraction += part;
            let complete = self.tick_fraction >= 1.;
            if complete {
                self.tick_fraction = 0.;
            }
            let step = unsafe {
                movement::advance_airborne(
                    actor,
                    [0.; 3],
                    [0.; 3],
                    [self.forward * part, self.vertical * part],
                    complete.then_some(0.),
                )
            };
            if step.landed {
                return Some(match state {
                    55 => 32,
                    56 => 38,
                    // 81ED34FA passes 22.0 in s0 to 817332DA.
                    9 if sample.blend <= 0. && sample.frame >= 22. => 13,
                    _ => 37,
                });
            }
        }
        None
    }
}
