//! Event times and HKX curves share one source clock. Bake speed changes into
//! both, so a hunter can play the resulting LMT at the native rate.
use crate::{Error, Result};
use eldenring_resource::tae::{Animation, params::Fields};

#[derive(Debug)]
struct Ramp {
    start: f64,
    end: f64,
    speed: f64,
    slope: f64,
}

impl Ramp {
    // For source time x the playback rate is dx/dt = speed + slope*x.
    fn elapsed(&self, x: f64) -> f64 {
        if self.slope == 0. {
            x / self.speed
        } else {
            (x * self.slope / self.speed).ln_1p() / self.slope
        }
    }

    fn source(&self, t: f64) -> f64 {
        if self.slope == 0. {
            self.speed * t
        } else {
            self.speed * (self.slope * t).exp_m1() / self.slope
        }
    }
}

/// A clip without speed events has an identity clock.
#[derive(Default, Debug)]
pub struct Timing(Vec<Ramp>);

impl Timing {
    pub fn from_animation(animation: &Animation<'_>, event_bank: u64) -> Result<Self> {
        let mut rates = vec![];
        for event in &animation.events {
            if event.data.event_type == 608
                && let Some(Fields::AnimSpeedGradient {
                    speed_at_start,
                    speed_at_end,
                    ..
                }) = event.decode(event_bank)?.fields
            {
                rates.push((
                    event.start_seconds,
                    event.end_seconds,
                    speed_at_start,
                    speed_at_end,
                ));
            }
        }
        Self::new(&rates)
    }

    /// Source start/end seconds and the playback rate at each endpoint.
    pub fn new(rates: &[(f32, f32, f32, f32)]) -> Result<Self> {
        let mut ramps = Vec::with_capacity(rates.len());
        for &(start, end, a, b) in rates {
            if ![start, end, a, b].iter().all(|v| v.is_finite())
                || start < 0.
                || end <= start
                || a <= 0.
                || b <= 0.
            {
                return Err(Error::Setting("invalid animation speed interval"));
            }
            let [start, end, speed, last] = [start, end, a, b].map(f64::from);
            ramps.push(Ramp {
                start,
                end,
                speed,
                slope: (last - speed) / (end - start),
            });
        }
        ramps.sort_by(|a, b| a.start.total_cmp(&b.start));
        if ramps.windows(2).any(|w| w[0].end > w[1].start) {
            return Err(Error::Setting("overlapping animation speed intervals"));
        }
        Ok(Self(ramps))
    }

    pub fn elapsed(&self, source: f64) -> f64 {
        let mut delay = 0.;
        for r in &self.0 {
            if source <= r.start {
                break;
            }
            let length = source.min(r.end) - r.start;
            delay += r.elapsed(length) - length;
        }
        source + delay
    }

    pub fn source(&self, elapsed: f64) -> f64 {
        let mut x = elapsed;
        for r in &self.0 {
            if x <= r.start {
                break;
            }
            let duration = r.elapsed(r.end - r.start);
            if x < r.start + duration {
                return r.start + r.source(x - r.start);
            }
            x += r.end - r.start - duration;
        }
        x
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adjacent_and_varying_rates_round_trip() {
        let map =
            Timing::new(&[(1., 2., 2., 2.), (0., 1., 1.25, 1.25), (2.5, 3., 2., 1.)]).unwrap();
        assert_eq!(map.elapsed(1.), 0.8);
        assert_eq!(map.elapsed(2.), 1.3);
        assert!((map.elapsed(3.) - (1.8 + 0.5 * 2f64.ln())).abs() < 1e-10);
        for i in 0..=200 {
            let t = f64::from(i) / 60.;
            assert!((map.source(map.elapsed(t)) - t).abs() < 1e-10);
        }
    }
}
