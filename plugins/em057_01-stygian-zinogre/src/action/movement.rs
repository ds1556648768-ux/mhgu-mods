//! Target snapshots, frame-window steering and the extra translations applied
//! by uEm048 on top of the animated skeleton. GU still resolves walls and floors.
use super::{ActionId, MonsterContext, Sample};
use mhgu_sdk::geometry::{Angle, Bearing, world_offset};

#[derive(Default)]
pub(super) struct Movement {
    yaw: Angle,
    target: Angle,
    distance: f32,
    volley: Angle,
    vertical: Option<f32>,
}

fn bearing(ctx: &MonsterContext<'_>) -> Option<Bearing> {
    let [x, _, z] = ctx.simulation_position();
    let [tx, _, tz] = ctx.primary_target_position()?;
    Some(Bearing::between_xz((x, z), (tx, tz)))
}

fn slide(ctx: &mut MonsterContext<'_>, yaw: Angle, x: f32, z: f32) {
    if x != 0. || z != 0. {
        let from = ctx.simulation_position();
        ctx.set_simulation_position(world_offset(from, yaw, [x, 0., z]));
    }
}

fn steer(ctx: &mut MonsterContext<'_>, frames: f32, degrees: f32, offset: i32) {
    if frames > 0.
        && let Some(goal) = ctx.target_yaw()
    {
        let max = (degrees * frames * 65536. / 720. + 0.5) as u16;
        let yaw = Angle::from_units(ctx.yaw()).step_toward(goal.offset(offset), max);
        ctx.set_yaw(yaw);
    }
}

fn rotate(ctx: &mut MonsterContext<'_>, t: Sample, start: f32, end: f32, units: i32) {
    let phase = |f: f32| ((f - start) / (end - start)).clamp(0., 1.);
    let amount = |f| (units as f32 * phase(f)) as i32;
    let add = amount(t.now) - amount(t.before);
    if add != 0 {
        ctx.set_yaw(Angle::from_units(ctx.yaw()).offset(add));
    }
}

impl Movement {
    pub(super) fn volley_yaw(&self) -> Angle {
        self.volley
    }
    fn aim(&mut self, ctx: &MonsterContext<'_>) {
        self.yaw = Angle::from_units(ctx.yaw());
        if let Some(b) = bearing(ctx) {
            self.target = b.yaw;
            self.distance = b.distance;
        } else {
            self.target = self.yaw;
            self.distance = 0.;
        }
    }
    pub(super) fn land(&mut self, ctx: &mut MonsterContext<'_>) {
        if self.vertical.take().is_some() {
            ctx.set_flying(false);
        }
    }

    pub(super) fn enter(&mut self, ctx: &mut MonsterContext<'_>, clip: u16) {
        self.aim(ctx);
        if clip == 543 {
            self.volley = self.yaw;
        }
        if clip == 536 && ctx.locally_owned() {
            ctx.set_yaw(self.yaw.offset(32768));
        }
        if matches!(clip, 520 | 535) {
            ctx.set_flying(true);
            self.vertical = Some(ctx.simulation_position()[1]);
        } else {
            self.land(ctx);
        }
    }

    pub(super) fn update(&mut self, ctx: &mut MonsterContext<'_>, id: ActionId, c: u16, t: Sample) {
        if !ctx.locally_owned() || id.group == 10 || id.group == 11 {
            return;
        }
        let s = id.slot;
        let aimed = i32::from(self.yaw.delta_to(self.target));
        let directed = |positive| {
            if positive {
                aimed.rem_euclid(65536)
            } else {
                -(-aimed).rem_euclid(65536)
            }
        };
        let live = Angle::from_units(ctx.yaw());
        match c {
            3 | 5 if id.group == 2 => {
                let step = if c == 5 { 5.0 } else { 2.4 };
                let gap = bearing(ctx).map_or(0., |b| (b.distance - 480.).max(0.));
                slide(ctx, live, 0., (step * t.over(0., 280.)).min(gap));
            }
            8 | 9 => {
                let turn = if id.group == 2 && s == 26 {
                    -16384
                } else {
                    aimed.clamp(-16384, 16384)
                };
                rotate(ctx, t, 20., 28., turn);
            }
            22 => steer(ctx, t.over(16., 24.), 2., 0),
            23 => steer(ctx, t.over(0., 38.), 2., 0),
            26 | 27 | 34 | 35 => {
                let turn = if id.group == 13 {
                    aimed.clamp(-16384, 16384)
                } else if c % 2 == 0 {
                    16384
                } else {
                    -16384
                };
                rotate(ctx, t, 50., 90., turn);
            }
            28 => {
                if s >= 72 {
                    let n = t.over(0., 9.);
                    rotate(ctx, t, 0., 9., -5734);
                    slide(ctx, self.yaw, n * 26.5, 0.);
                }
                steer(ctx, t.over(50., 60.), 4., 0);
            }
            29 => {
                steer(ctx, t.over(0., 32.), 1.5, 0);
                slide(
                    ctx,
                    live,
                    0.,
                    3.4 * t.over(0., 32.) + 28. * t.over(32., 60.),
                );
            }
            513 | 514 if matches!(s, 2 | 3 | 6 | 7 | 16 | 68 | 69 | 188 | 189) => {
                steer(ctx, t.over(0., 20.), 1.5, 0);
                let d = (self.distance - 800.).clamp(0., 500.);
                slide(ctx, self.target, 0., d * t.over(24., 36.) / 12.);
            }
            513 | 514 => {
                steer(
                    ctx,
                    t.over(26., if s >= 190 { 46. } else { 36. }),
                    if s >= 190 { 6. } else { 4. },
                    0,
                );
                slide(
                    ctx,
                    self.target,
                    0.,
                    (self.distance - 300.).clamp(0., 500.) * t.over(36., 44.) / 8.,
                );
            }
            515 => steer(ctx, t.over(0., 46.), 1.5, 0),
            516 | 517 => {
                let start = if s >= 63 { 16. } else { 10. };
                rotate(ctx, t, start, 40., directed(c == 516));
                let rate = if s >= 63 { -12.5 } else { -10. };
                slide(ctx, self.target, 0., rate * t.over(start, 40.));
            }
            520 | 535 => {
                let fly = if c == 520 { 48. } else { 72. };
                let advance = if c == 520 { 18. } else { 32. };
                let n = t.over(0., advance);
                if c == 520 {
                    slide(
                        ctx,
                        self.yaw,
                        -9.0322 * n,
                        120.5111 * n + 25. * t.over(18., fly),
                    );
                } else {
                    slide(ctx, self.yaw, 0., self.distance.min(2200.) * n / advance);
                }
                // GU follows the owner position during these two looping clips.
                let mut p = ctx.simulation_position();
                let u = (t.now / fly).clamp(0., 1.);
                let start = self.vertical.unwrap_or(p[1]);
                p[1] = start
                    + (ctx.ground_height() - start) * u
                    + 4. * u * (1. - u) * if c == 535 { 640. } else { 340. };
                ctx.set_simulation_position(p);
            }
            522 | 523 => {
                rotate(ctx, t, 18., 40., directed(c == 522));
                steer(ctx, t.over(18., 42.), 1., 0);
            }
            524 => steer(ctx, t.over(0., 24.), 2., 0),
            527 | 530 if s >= 207 => rotate(ctx, t, 4., 36., if c == 527 { 10923 } else { -10923 }),
            527 | 530 => {
                steer(ctx, t.over(4., 24.), 3., 0);
                steer(ctx, t.over(26., 38.), 2.5, 0);
            }
            533 | 534 => {
                if s == 22 {
                    steer(ctx, t.over(20., 30.), 5., 0);
                } else {
                    steer(ctx, t.over(20., 30.), 1.5, 0);
                    steer(ctx, t.over(100., 110.), 1.5, 0);
                }
            }
            537 => {
                steer(ctx, t.over(0., 20.), 2.5, 0);
                let n = t.over(54., 150.);
                let step = if id.group == 7 { 28. } else { 18. };
                let d = bearing(ctx).map_or(0., |b| b.distance);
                // Once the rush starts, keep going along the locked heading.
                if d > 0. {
                    slide(ctx, live, 0., step * n);
                }
            }
            538 => steer(ctx, t.over(14., 24.), 3., 0),
            539 => {
                rotate(ctx, t, 8., 24., -21481);
                rotate(ctx, t, 42., 62., -11287);
            }
            540 => rotate(ctx, t, 8., 54., -32768),
            541 => {
                steer(ctx, t.over(12., 22.), 5., 0);
                if t.crossed(30.) {
                    self.aim(ctx);
                }
                slide(
                    ctx,
                    self.target,
                    0.,
                    self.distance.min(600.) / 600. * 160. * t.over(40., 58.) / 18.,
                );
            }
            542 => {
                let short = matches!(s, 198 | 203);
                let a = if short { 10. } else { 0. };
                slide(
                    ctx,
                    self.target,
                    0.,
                    (self.distance - 1200.).clamp(-1500., 0.) * t.over(a, 30.) / (30. - a),
                );
                if t.crossed(46.) {
                    self.aim(ctx);
                }
                slide(
                    ctx,
                    self.target,
                    0.,
                    (self.distance - 1200.).clamp(-2000., 500.) * t.over(46., 62.) / 16.,
                );
                steer(ctx, t.over(0., 40.), if short { 5. } else { 4. }, 32000);
                steer(
                    ctx,
                    t.over(40., 64.),
                    if s == 206 || s == 210 { 6. } else { 1.5 },
                    32000,
                );
            }
            543 => {
                rotate(ctx, t, 60., 98., 9830);
                slide(ctx, self.yaw, 0., -3.0526 * t.over(60., 98.));
            }
            544 => {
                rotate(ctx, t, 26., 64., -19661);
                let n = t.over(26., 64.);
                slide(ctx, self.yaw, 1.3684 * n, 6.1053 * n);
            }
            545 => {
                steer(ctx, t.over(72., 84.), 3., 0);
                if t.crossed(94.) {
                    self.aim(ctx);
                }
                slide(
                    ctx,
                    self.target,
                    0.,
                    ((self.distance - 800.) / 600.).clamp(0., 1.) * 600. * t.over(98., 110.) / 12.,
                );
            }
            551 => {
                steer(ctx, t.over(26., 42.), 7.5, 0);
                slide(
                    ctx,
                    self.target,
                    0.,
                    (self.distance - 200.).clamp(200., 500.) * t.over(104., 116.) / 12.,
                );
            }
            552 | 553 => {
                let turn = if matches!(s, 176 | 177) {
                    if c == 553 { -16384 } else { 16384 }
                } else {
                    directed(c == 553)
                };
                rotate(ctx, t, 10., 22., turn);
            }
            570 | 571 => steer(ctx, t.over(26., 46.), 1., 0),
            572 | 573 => {
                steer(ctx, t.over(2., 12.), 3., 0);
                slide(
                    ctx,
                    self.target,
                    0.,
                    (self.distance - 300.).clamp(0., 500.) * t.over(6., 18.) / 12.,
                );
            }
            791 => {
                for (a, b, units) in [
                    (18., 32., 8920),
                    (40., 72., -14382),
                    (82., 106., -26578),
                    (122., 144., 7282),
                    (144., 194., 34406),
                    (194., 221., 5825),
                    (221., 252., -15656),
                ] {
                    rotate(ctx, t, a, b, units);
                }
            }
            _ => {}
        }
    }
}
