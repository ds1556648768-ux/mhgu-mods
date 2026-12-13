//! Keep layout in GU's 1280 × 720 HUD space. Only the draw callback reads ImGui.
#[cfg(all(target_arch = "arm", target_endian = "little"))]
mod overlay;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub use overlay::{draw, settings, subscribe};

const CAPACITY: usize = 20;
const LIFETIME: f32 = 0.88;
const BURST_LIFETIME: f32 = 0.58;
const CLUSTER_LIMIT: usize = 6;
const RISE: f32 = 50.0;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Style {
    Normal,
    Critical,
    Negative,
    Ally,
}

#[derive(Clone, Copy)]
struct Options {
    enabled: bool,
    party: bool,
    size: i32,
}

impl Options {
    const DEFAULT: Self = Self {
        enabled: true,
        party: false,
        size: 100,
    };

    fn style(self, local: bool, affinity: f32) -> Option<Style> {
        if !self.enabled {
            None
        } else if !local {
            self.party.then_some(Style::Ally)
        } else if affinity > 1.0 {
            Some(Style::Critical)
        } else if affinity < 1.0 {
            Some(Style::Negative)
        } else {
            Some(Style::Normal)
        }
    }
}

#[derive(Clone, Copy)]
struct Popup {
    amount: u32,
    style: Style,
    unit: f32,
    x: f32,
    y: f32,
    age: f32,
    origin: [f32; 2],
    lifetime: f32,
}

impl Popup {
    fn glint(self) -> bool {
        self.style == Style::Critical && self.lifetime == LIFETIME
    }

    // Reserve the full pop animation. All active numbers travel at the same
    // velocity, so two disjoint boxes remain disjoint without per-frame nudging.
    fn half_size(self) -> [f32; 2] {
        let digits = self.amount.ilog10() + 1;
        let extra = if self.glint() { 9. } else { 0. };
        [
            (7.6 * digits as f32 + 4. + extra) * self.unit,
            13. * self.unit,
        ]
    }

    fn overlaps(self, other: Self) -> bool {
        let [w, h] = self.half_size();
        let [ow, oh] = other.half_size();
        (self.x - other.x).abs() < w + ow && (self.y - other.y).abs() < h + oh
    }

    fn animation(self) -> (f32, f32) {
        let t = (self.age / 0.16).min(1.);
        let settle = (1. - t) / 0.75;
        let growth = if self.lifetime < LIFETIME {
            1.
        } else if t < 0.25 {
            0.92 + 0.64 * t
        } else {
            1. + 0.08 * settle * settle
        };
        let fade = ((self.lifetime - self.age) / 0.22).clamp(0., 1.);
        (growth * self.unit, fade * fade * (3. - 2. * fade))
    }
}

#[derive(Clone, Copy)]
struct Numbers {
    options: Options,
    items: [Option<Popup>; CAPACITY],
}

impl Numbers {
    const EMPTY: Self = Self {
        options: Options::DEFAULT,
        items: [None; CAPACITY],
    };

    fn push(&mut self, amount: u32, local: bool, affinity: f32, [dx, dy]: [f32; 2]) {
        let Some(style) = self.options.style(local, affinity) else {
            return;
        };
        if amount == 0 || !(dx.abs() <= 640. && dy.abs() <= 360.) {
            return;
        }
        // Count impact positions, not animated positions. Nearby rapid hits
        // should not change the presentation on another target across the HUD.
        let nearby = |p: &Popup| (p.origin[0] - dx).abs() < 96. && (p.origin[1] - dy).abs() < 72.;
        let neighbors = self.items.iter().flatten().filter(|p| nearby(p)).count();
        let burst = neighbors >= 2;
        if neighbors >= CLUSTER_LIMIT {
            let Some(index) = self.items.iter().position(|item| {
                item.is_some_and(|p| nearby(&p) && (local || p.style == Style::Ally))
            }) else {
                return;
            };
            self.items[index] = None;
        }
        let unit = self.options.size as f32 / 100.
            * match style {
                Style::Critical if !burst => 1.12,
                Style::Ally => 0.85,
                _ if burst => 0.94,
                _ => 1.,
            };
        let mut next = Popup {
            amount,
            style,
            unit,
            x: 0.,
            y: 0.,
            age: 0.,
            origin: [dx, dy],
            lifetime: if burst { BURST_LIFETIME } else { LIFETIME },
        };
        let [w, h] = next.half_size();
        let x = (640. + dx).clamp(12. + w, 1268. - w);
        let y = (360. + dy - 30.).clamp(16. + h + RISE * LIFETIME, 704. - h);
        // Prefer a close cluster above the impact. Keep a bounded radius even
        // for a burst of simultaneous piercing or multi-hit attacks.
        const SLOTS: [(i8, i8); 15] = [
            (0, 0),
            (-1, 0),
            (1, 0),
            (0, -1),
            (-1, -1),
            (1, -1),
            (-2, 0),
            (2, 0),
            (0, -2),
            (-2, -1),
            (2, -1),
            (-1, 1),
            (1, 1),
            (0, 1),
            (0, 2),
        ];
        let mut best = usize::MAX;
        let mut chosen = next;
        for (col, row) in SLOTS {
            next.x = x + col as f32 * (2. * w + 4.).max(50.);
            next.y = y + row as f32 * (2. * h + 5.) - if row < 0 { 18. } else { 0. };
            if next.x < 12. + w
                || next.x > 1268. - w
                || next.y < 16. + h + RISE * LIFETIME
                || next.y > 704. - h
            {
                continue;
            }
            let conflicts = self
                .items
                .iter()
                .flatten()
                .filter(|item| next.overlaps(**item))
                .count();
            if conflicts < best {
                best = conflicts;
                chosen = next;
                if best == 0 {
                    break;
                }
            }
        }

        // Recycle a conflicting slot before evicting an unrelated number.
        // Prefer local hits under load.
        if best != 0 {
            if !local {
                return;
            }
            for item in &mut self.items {
                if item.is_some_and(|old| chosen.overlaps(old)) {
                    *item = None;
                }
            }
        }
        // Keep chronological order even for several hits on the same frame.
        let slot = self.items.iter().position(Option::is_none).or_else(|| {
            self.items
                .iter()
                .position(|p| local || p.is_some_and(|p| p.style == Style::Ally))
        });
        if let Some(index) = slot {
            self.items[index..].rotate_left(1);
            self.items[CAPACITY - 1] = Some(chosen);
        }
    }

    fn tick(&mut self, dt: f32) {
        for item in &mut self.items {
            if let Some(p) = item {
                p.age += dt;
                p.y -= RISE * dt;
                if !p.age.is_finite() || p.age >= p.lifetime || dt < 0. {
                    *item = None;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
