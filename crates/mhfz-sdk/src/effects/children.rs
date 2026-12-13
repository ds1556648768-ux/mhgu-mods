//! Periodic short-definition controllers (Vita 81F4B76E). Times are bank
//! frames. A controller samples its own local clock every two frames.
#[derive(Clone, Copy, Debug)]
pub struct ChildEmitter {
    pub route: usize,
    pub delay: u32,
    pub interval: u32,
    pub life: u32,
    pub offset: [f32; 3],
}

impl ChildEmitter {
    pub fn world_position(self, origin: [f32; 3]) -> [f32; 3] {
        core::array::from_fn(|i| origin[i] + self.offset[i])
    }
}

/// One instance per parent, independent of motion changes. The owner supplies
/// a fresh anchor on each pulse and drops the clock when that parent retires.
#[derive(Default)]
pub struct ChildClock {
    elapsed: f32,
    next: u32,
}

impl ChildClock {
    /// Include age zero once. The parent cutoff and each track's end are
    /// exclusive. Keep source definition order when several keys coincide.
    pub fn advance(
        &mut self,
        delta: f32,
        tracks: &[ChildEmitter],
        cutoff: f32,
        mut emit: impl FnMut(ChildEmitter),
    ) -> bool {
        if tracks.is_empty() || !delta.is_finite() || delta < 0. {
            return false;
        }
        self.elapsed += delta;
        let end = tracks
            .iter()
            .map(|t| t.delay.saturating_add(t.life))
            .max()
            .unwrap();
        let limit = cutoff.min(end as f32);
        while self.next as f32 <= self.elapsed && (self.next as f32) < limit {
            for &track in tracks {
                if let Some(age) = self.next.checked_sub(track.delay)
                    && age < track.life
                    && track.interval != 0
                    && age.is_multiple_of(track.interval)
                {
                    emit(track);
                }
            }
            self.next += 2;
        }
        (self.next as f32) < limit
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    #[test]
    fn independent_pulses_preserve_order_and_stop_at_cutoff() {
        let a = ChildEmitter {
            route: 8,
            delay: 0,
            interval: 10,
            life: 60,
            offset: [0.; 3],
        };
        let b = ChildEmitter {
            route: 9,
            delay: 50,
            interval: 20,
            life: 120,
            offset: [0., 20., 0.],
        };
        let mut clock = ChildClock::default();
        let mut pulses = std::vec::Vec::new();
        for delta in [0., 0., 0.5, 1.5, 48., 19., 2., 20.] {
            clock.advance(delta, &[a, b], 90., |t| pulses.push(t.route));
        }
        assert_eq!(pulses, [8, 8, 8, 8, 8, 8, 9, 9]);
        assert_eq!(b.world_position([1., 5., 9.]), [1., 25., 9.]);
        assert!(!clock.advance(100., &[a, b], 90., |_| panic!()));
    }
}
