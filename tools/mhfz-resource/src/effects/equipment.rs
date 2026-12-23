//! MHF-Z melee equipment emitters and object material controllers in mhfdat.
//! The Vita loader resolves these independently (819382F8 and 819428A8).
use super::{
    half,
    native::{Compiler, EulerOrder, Layer, UvSampling},
};
use anyhow::{Context, Result, ensure};

pub struct Tables<'a>(&'a [u8]);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Appearance {
    pub class: u8,
    pub model: u16,
    pub group: u16,
}

fn word(data: &[u8], offset: usize) -> Result<usize> {
    Ok(u32::from_le_bytes(
        data.get(offset..offset + 4)
            .context("short mhfdat pointer")?
            .try_into()?,
    ) as usize)
}

fn ids(data: &[u8]) -> impl Iterator<Item = u16> + '_ {
    data.chunks_exact(2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .filter(|&n| n != 0)
}

impl<'a> Tables<'a> {
    pub fn new(dat: &'a [u8]) -> Result<Self> {
        ensure!(dat.starts_with(b"mhf\x1a"), "expected decoded mhfdat.bin");
        Ok(Self(dat))
    }

    fn row<const N: usize>(&self, table: usize, id: u16) -> Result<&'a [u8; N]> {
        let start = word(self.0, table)? + usize::from(id) * N;
        self.0
            .get(start..start + N)
            .with_context(|| format!("missing mhfdat {table:#x} row {id}"))?
            .try_into()
            .context("equipment table row")
    }

    /// 816D609C and 816D5AF2 look up G weapon models and effects by class and level.
    pub fn melee(&self, id: u16, level: u16) -> Result<Appearance> {
        let w = self.row::<52>(0x7c, id)?;
        let class = w[3];
        if half(w, 26)? & 0x40 == 0 {
            return Ok(Appearance {
                class,
                model: half(w, 0)?,
                group: half(w, 36)?,
            });
        }
        ensure!((1..=50).contains(&level), "invalid G weapon level {level}");
        let offset = match class {
            0 => 0x5cc,
            4 => 0x5c4,
            6 => 0x5c8,
            _ => anyhow::bail!("unmapped G weapon class {class}"),
        };
        let directory = word(self.0, offset)? + 4 * usize::from(half(w, 38)?);
        let row = word(self.0, directory)? + 16 * usize::from(level - 1);
        Ok(Appearance {
            class,
            model: half(self.0, row)?,
            group: half(self.0, row + 10)?,
        })
    }

    pub fn emitters(&self, group: u16) -> Result<Vec<(u16, Emitter<'a>)>> {
        if group == 0 {
            return Ok(Vec::new());
        }
        let row = self.row::<18>(0x280, group)?;
        ensure!(half(row, 0)? == 1, "unsupported equipment group {group}");
        ids(&row[2..])
            .map(|id| Ok((id, Emitter(self.row(0x284, id)?))))
            .collect()
    }

    pub fn materials(&self, appearance: Appearance) -> Result<Vec<(u16, &'a [u8; 180])>> {
        let directory = self
            .0
            .get(word(self.0, 0x294)?..word(self.0, 0x298)?)
            .context("bad equipment material directory")?;
        for row in directory.chunks_exact(24).skip(1) {
            if half(row, 0)? == 0 {
                return Ok(Vec::new());
            }
            if half(row, 0)? == 1
                && half(row, 2)? == u16::from(appearance.class)
                && half(row, 4)? == 0
                && half(row, 6)? == appearance.model
            {
                return ids(&row[8..])
                    .map(|id| Ok((id, self.row(0x298, id)?)))
                    .collect();
            }
        }
        anyhow::bail!("unterminated equipment material directory")
    }
}

/// Independent FZ counters advance once per 30 Hz tick. A positive count
/// stops on the last value (the first value for a ping-pong track).
#[derive(Clone, Copy)]
struct Cycle {
    ticks: u32,
    count: i16,
    ping_pong: bool,
}

impl Cycle {
    fn period(self) -> u32 {
        self.ticks * if self.ping_pong { 2 } else { 1 }
    }

    fn end(self) -> u32 {
        self.period() * self.count.max(0) as u32
    }

    fn repeating(self) -> bool {
        self.count < 0 && self.ticks != 0
    }

    fn fraction(self, t: u32) -> f32 {
        if self.ticks == 0 || self.count == 0 {
            return 0.;
        }
        if self.count > 0 && t >= self.end() {
            return if self.ping_pong { 0. } else { 1. };
        }
        let r = t % self.period();
        let sample = if self.ping_pong {
            r.min(self.period() - r)
        } else {
            r
        };
        sample as f32 / self.ticks as f32
    }

    fn knot(self, t: u32) -> bool {
        self.ticks != 0
            && (self.repeating() || t <= self.end())
            && (t.is_multiple_of(self.ticks)
                || (!self.ping_pong && (t + 1).is_multiple_of(self.ticks)))
    }
}

fn lcm(a: u32, b: u32) -> Result<u32> {
    let (mut m, mut n) = (a, b);
    while n != 0 {
        (m, n) = (n, m % n);
    }
    (a / m)
        .checked_mul(b)
        .context("equipment colour cycle overflow")
}

pub struct Emitter<'a>(&'a [u8; 128]);

impl Emitter<'_> {
    fn short(&self, p: usize) -> i16 {
        i16::from_le_bytes([self.0[p], self.0[p + 1]])
    }

    fn float(&self, p: usize) -> f32 {
        f32::from_le_bytes(self.0[p..p + 4].try_into().unwrap())
    }

    pub fn condition(&self) -> u8 {
        self.0[12]
    }
    pub fn joint(&self) -> u8 {
        self.0[13]
    }
    pub fn model(&self) -> u16 {
        self.short(16) as u16
    }

    fn cycle(&self, at: usize, ping_pong: bool) -> Cycle {
        Cycle {
            ticks: u32::from(self.short(at + 2) as u16),
            count: self.short(at),
            ping_pong,
        }
    }

    /// 8193C0A4, 8193F332. GU packs RGBA into one track. When RGB keeps
    /// pulsing after a finite alpha fade, hand off once to a delayed loop
    /// at the same phase. Both selectors belong to one equipment binding.
    pub fn compile(&self, fx: &mut Compiler, size: f32) -> Result<()> {
        let b = self.0;
        ensure!(
            b[14] == 0 && self.short(26) == 0 && b[71..74] == [0; 3],
            "unsupported equipment attachment, mesh swap or billboard"
        );
        ensure!(matches!(b[70], 0 | 2 | 14), "unsupported equipment blend");
        let rgb = self.cycle(82, self.short(80) != 0);
        let alpha = self.cycle(90, b[94] != 0);
        let scale = self.cycle(62, self.short(60) != 0);
        let finite = rgb.end().max(alpha.end());
        let mut period = 1;
        for clock in [rgb, alpha].into_iter().filter(|c| c.repeating()) {
            period = lcm(period, clock.period())?;
        }
        ensure!(
            finite <= 65535 && period <= 65535,
            "equipment colour track too long"
        );
        let intro = if period > 1 { finite } else { 0 };
        let delay = self.short(18) as u16;
        fx.with_native_delay(|fx| {
            let mut segment = |start: u32, life: u16, repeat: bool| -> Result<()> {
                let mut layer = Layer::legacy(self.model(), life);
                layer.delay = delay
                    .checked_add(u16::try_from(start)?)
                    .context("equipment delay overflow")?;
                layer.position = core::array::from_fn(|i| self.float(i * 4) * size);
                layer.inherit_joint_rotation = true;
                layer.rotation_order = EulerOrder::LocalXyz;
                let depth = self.float(108) * size;
                if depth != 0. {
                    layer.camera_depth = vec![(0, [0., 0., depth])];
                }
                self.transforms(&mut layer, start, scale, size)?;
                layer.repeat_color = repeat;
                let end = if repeat { period } else { finite };
                layer.color = (0..=end)
                    .filter(|&t| t == 0 || t == end || rgb.knot(start + t) || alpha.knot(start + t))
                    .map(|t| {
                        let mut rgba = [0; 4];
                        for i in 0..3 {
                            let a = f32::from(b[74 + i]);
                            rgba[i] =
                                (a + (f32::from(b[77 + i]) - a) * rgb.fraction(start + t)) as u8;
                        }
                        let a = f32::from(self.short(86));
                        rgba[3] =
                            (a + (f32::from(self.short(88)) - a) * alpha.fraction(start + t)) as u8;
                        (t, rgba)
                    })
                    .collect();
                fx.add_layer(layer)
            };
            if intro != 0 {
                segment(0, intro as u16, false)?;
            }
            segment(intro, u16::MAX, period > 1)
        })
    }

    fn transforms(&self, layer: &mut Layer, start: u32, scale: Cycle, size: f32) -> Result<()> {
        let turn = self.cycle(48, false);
        ensure!(
            [32, 40]
                .into_iter()
                .all(|p| self.short(p) == 0 || self.short(p + 2) == 0),
            "unmapped animated X/Y equipment rotation"
        );
        let angle = |at| f32::from(self.short(at)).to_radians();
        let angle_at = |t: u32| {
            let fraction = if turn.repeating() {
                // AFB2BC would interpolate the last span back to the first
                // angle. Keep full revolutions unwrapped in the EFL instead.
                t as f32 / turn.ticks as f32
            } else {
                turn.fraction(t)
            };
            [
                angle(28),
                angle(36),
                angle(44) + (angle(46) - angle(44)) * fraction,
            ]
        };
        layer.rotation = vec![(0, angle_at(start))];
        if turn.repeating() {
            ensure!(
                (self.short(46) - self.short(44)) % 360 == 0,
                "noncyclic equipment rotation"
            );
            let last = u32::from(layer.life);
            layer.rotation.push((last, angle_at(start + last)));
        } else if turn.end() > start {
            ensure!(turn.end() <= 65535, "equipment rotation too long");
            for t in start + 1..=turn.end() {
                if turn.knot(t) {
                    layer.rotation.push((t - start, angle_at(t)));
                }
            }
        }

        let from = self.float(52);
        let to = self.float(56);
        ensure!(
            from.is_finite() && to.is_finite(),
            "non-finite equipment scale"
        );
        let end = if scale.repeating() {
            scale.period()
        } else {
            scale.end().saturating_sub(start)
        };
        ensure!(end <= 65535, "equipment scale too long");
        layer.pulse = scale.repeating();
        layer.scale = (0..=end)
            .filter(|&t| t == 0 || t == end || scale.knot(t + start))
            .map(|t| {
                (
                    t,
                    [(from + (to - from) * scale.fraction(t + start)) * size; 3],
                )
            })
            .collect();

        // 8193C8E6: each axis has a signed divisor, both reset on the
        // shared UV timer. Some timers cut off before a full texture turn.
        let uv = [self.short(98), self.short(100)];
        let period = u32::from(self.short(102) as u16);
        if self.short(104) != 0 && uv != [0; 2] {
            ensure!(
                self.short(104) == -1 && period > 1,
                "unsupported finite equipment UV scroll"
            );
            let speed = uv.map(|v| if v == 0 { 0. } else { 1. / f32::from(v) });
            let reset = period - start % period;
            layer.uv_sampling = UvSampling::Repeat;
            layer.uv_keys = [0, reset - 1, reset, period]
                .into_iter()
                .map(|t| {
                    let frame = ((start + t) % period) as f32;
                    (t, [frame * speed[0], frame * speed[1], 0.])
                })
                .collect();
            layer.uv_keys.dedup_by_key(|p| p.0);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finite_and_persistent_counters() {
        let mut cycle = Cycle {
            ticks: 3,
            count: 2,
            ping_pong: false,
        };
        let sample = |c: Cycle| {
            (0..=7)
                .map(|t| (c.fraction(t) * 3.) as u8)
                .collect::<Vec<_>>()
        };
        assert_eq!(sample(cycle), [0, 1, 2, 0, 1, 2, 3, 3]);
        cycle.ping_pong = true;
        cycle.count = 1;
        assert_eq!(sample(cycle), [0, 1, 2, 3, 2, 1, 0, 0]);
        cycle.count = -1;
        assert_eq!(sample(cycle), [0, 1, 2, 3, 2, 1, 0, 1]);
        assert_eq!(lcm(100, 60).unwrap(), 300);
    }

    #[test]
    fn reject_invalid_directories() {
        let mut data = vec![0xff; 0x600];
        data[..4].copy_from_slice(b"mhf\x1a");
        let tables = Tables::new(&data).unwrap();
        assert!(tables.melee(5, 1).is_err());
        assert!(tables.emitters(1).is_err());
        assert!(
            tables
                .materials(Appearance {
                    class: 0,
                    model: 1,
                    group: 0
                })
                .is_err()
        );
    }
}
