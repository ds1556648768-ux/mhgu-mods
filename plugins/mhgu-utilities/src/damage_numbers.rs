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
const ADVANCE: f32 = 14.6;
const MARK_SCALE: f32 = 1.28;
const MARK_OFFSET: [f32; 2] = [9.5, -5.];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Style {
    Normal,
    Critical,
    Elemental,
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

    fn style(self, local: bool, affinity: f32, elemental: bool) -> Option<Style> {
        if !self.enabled {
            None
        } else if !local {
            self.party.then_some(Style::Ally)
        } else if elemental {
            Some(Style::Elemental)
        } else if affinity > 1.0 {
            Some(Style::Critical)
        } else if affinity < 1.0 {
            Some(Style::Negative)
        } else {
            Some(Style::Normal)
        }
    }
}

#[derive(Default)]
struct Bonuses {
    elemental: bool,
    status: bool,
}

#[derive(Clone, Copy)]
struct Popup {
    amount: u32,
    style: Style,
    status_crit: bool,
    ink: [u8; 3],
    unit: f32,
    x: f32,
    y: f32,
    age: f32,
    origin: [f32; 2],
    lifetime: f32,
}

impl Popup {
    fn has_mark(self) -> bool {
        !matches!(self.style, Style::Normal | Style::Ally)
    }

    // The emblem shares one anchor beside the last digit, even with both bonuses.
    fn last_digit_x(self) -> f32 {
        self.amount.ilog10() as f32 * ADVANCE * 0.5
    }

    // Reserve room for the slant and peak animation. Only the top-right
    // extends beyond the text, so the number stays centered on the hit.
    fn extents(self) -> [f32; 4] {
        let last = self.last_digit_x();
        let left = last + 10.5;
        let (right, top) = if self.has_mark() {
            // Include the outer tips of the hook and talon plus the keyline.
            (
                last + MARK_OFFSET[0] + 13. * MARK_SCALE + 2.,
                -MARK_OFFSET[1] + 11.5 * MARK_SCALE + 2.,
            )
        } else {
            (left, 12.)
        };
        let peak = if self.lifetime < LIFETIME { 1. } else { 1.08 };
        [left, right, top, 12.].map(|v| v * self.unit * peak)
    }

    fn overlaps(self, other: Self) -> bool {
        let [l, r, t, b] = self.extents();
        let [ol, or, ot, ob] = other.extents();
        self.x - l < other.x + or
            && other.x - ol < self.x + r
            && self.y - t < other.y + ob
            && other.y - ot < self.y + b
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

    fn push(
        &mut self,
        amount: u32,
        local: bool,
        affinity: f32,
        bonuses: Bonuses,
        hitzone: u8,
        [dx, dy]: [f32; 2],
    ) {
        let Some(style) = self.options.style(local, affinity, bonuses.elemental) else {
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
                Style::Ally => 0.85,
                _ if burst => 0.94,
                _ => 1.,
            };
        let mut next = Popup {
            amount,
            style,
            status_crit: local && bonuses.status,
            ink: match hitzone {
                1..=24 => [166, 175, 187],
                45.. => [255, 196, 60],
                // GU SDK also reports zero when the physical hitzone is unavailable.
                _ => [255, 248, 225],
            },
            unit,
            x: 0.,
            y: 0.,
            age: 0.,
            origin: [dx, dy],
            lifetime: if burst { BURST_LIFETIME } else { LIFETIME },
        };
        let [left, right, above, below] = next.extents();
        let min_y = 16. + above + RISE * next.lifetime;
        let max_y = 704. - below;
        let x = (640. + dx).clamp(12. + left, 1268. - right);
        let y = (360. + dy - 30.).clamp(min_y, max_y);
        // Prefer a close cluster above the impact. Keep a bounded radius even
        // for a burst of simultaneous piercing or multi-hit attacks.
        const SLOTS: [(i8, i8); 21] = [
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
            (-2, 1),
            (2, 1),
            (0, 2),
            (-1, -2),
            (1, -2),
            (-1, 2),
            (1, 2),
        ];
        let mut best = usize::MAX;
        let mut chosen = next;
        for (col, row) in SLOTS {
            next.x = x + col as f32 * (left + right + 5.).max(43.);
            next.y = y + row as f32 * (above + below + 5.) - if row < 0 { 14. } else { 0. };
            if next.x < 12. + left || next.x > 1268. - right || next.y < min_y || next.y > max_y {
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
