use super::{FxrError, Result};

/// Samples the base property before game-state modifiers. The first component
/// contains scalar values. Unused components are zero.
#[derive(Debug, Clone, Copy)]
pub struct Curve<'a> {
    pub mode: u16,
    pub components: usize,
    pub looping: bool,
    words: &'a [u32],
    times: &'a [u32],
}
impl<'a> Curve<'a> {
    pub(super) fn new(flags: u16, fields: &'a [u32]) -> Result<Self> {
        let components = usize::from(flags & 3) + 1;
        let mode = (flags >> 4) & 15;
        let (times, words) = match mode {
            0 | 1 => (&[][..], &[][..]),
            2 => (&[][..], fields.get(..components).ok_or(FxrError::Curve)?),
            3..=6 => {
                let count = *fields.first().ok_or(FxrError::Curve)? as usize;
                let start = 1 + 2 * components;
                let end = start + count;
                let times = fields.get(start..end).ok_or(FxrError::Curve)?;
                let size = count * components * if mode >= 5 { 3 } else { 1 };
                let values = fields.get(end..end + size).ok_or(FxrError::Curve)?;
                if count == 0
                    || !times.iter().all(|&v| f32::from_bits(v).is_finite())
                    || !times.iter().map(|&v| f32::from_bits(v)).is_sorted()
                {
                    return Err(FxrError::Curve);
                }
                (times, values)
            }
            _ => return Err(FxrError::Interpolation(mode)),
        };
        Ok(Self {
            mode,
            components,
            looping: flags & 0x1000 != 0,
            words,
            times,
        })
    }

    pub fn times(&self) -> impl Iterator<Item = f32> + '_ {
        self.times.iter().copied().map(f32::from_bits)
    }

    pub fn sample(&self, time: f32) -> [f32; 4] {
        let mut out = [0.; 4];
        let n = self.components;
        if self.mode < 2 {
            out[..n].fill(self.mode as f32);
            return out;
        }
        let count = self.times.len();
        let at = |i| f32::from_bits(self.times[i]);
        let value = |i| f32::from_bits(self.words[i]);
        let end = if count == 0 { 0. } else { at(count - 1) };
        let time = if self.looping && end > 0. {
            time.rem_euclid(end)
        } else {
            time
        };
        let next = self.times.partition_point(|&v| f32::from_bits(v) <= time);
        let prev = next.saturating_sub(1);
        for (axis, out) in out[..n].iter_mut().enumerate() {
            let start = prev * n + axis;
            let a = value(start);
            if next == 0 || next == count || self.mode == 3 || time == at(prev) {
                *out = a;
                continue;
            }
            let b = value(start + n);
            let t = (time - at(prev)) / (at(next) - at(prev));
            *out = if self.mode == 5 {
                let u = 1. - t;
                let ta = value(count * n + start);
                let tb = value(2 * count * n + start + n);
                a * u * u * (1. + 2. * t) + b * t * t * (3. - 2. * t) + ta * t * u * u
                    - tb * t * t * u
            } else if self.mode == 6 {
                // Each interval stores both angles on its first key. The
                // file has no handle lengths. Use a normalized diagonal.
                let left = value(count * n + start);
                let right = value(2 * count * n + start);
                a + (b - a) * angle_ease(left, right, t)
            } else {
                a + (b - a) * t
            };
        }
        out
    }
}

fn angle_ease(left: f32, right: f32, time: f32) -> f32 {
    let (y0, x0) = left.sin_cos();
    let (y1, x1) = right.sin_cos();
    let cubic = |a: f32, b: f32, t: f32| {
        let u = 1. - t;
        t * t * (3. - 2. * t) + std::f32::consts::SQRT_2 * t * u * (a * u - b * t)
    };
    // Solve the time component before sampling the value component.
    let (mut lo, mut hi) = (0., 1.);
    for _ in 0..16 {
        let t = (lo + hi) * 0.5;
        if cubic(x0, x1, t) < time {
            lo = t
        } else {
            hi = t
        }
    }
    cubic(y0, y1, (lo + hi) * 0.5)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scalar_handles_use_distinct_endpoint_layouts() {
        let mut fields = [0., 0., 1., 0., 0.5, 0., 1., 1., 0., 0., 0.].map(f32::to_bits);
        fields[0] = 2;
        let c = Curve::new(0x50, &fields).unwrap();
        assert_eq!(c.sample(0.25)[0], 0.625);
        fields[7] = std::f32::consts::FRAC_PI_4.to_bits();
        fields[9] = fields[7];
        let c = Curve::new(0x60, &fields).unwrap();
        assert_eq!(c.sample(0.)[0], 0.);
        assert!((c.sample(0.125)[0] - 0.25).abs() < 1e-4);
        assert_eq!(c.sample(0.5)[0], 1.);
        let c = Curve::new(0x30, &fields).unwrap();
        assert_eq!(c.sample(0.49)[0], 0.);
        assert_eq!(c.sample(0.5)[0], 1.);
    }
}
