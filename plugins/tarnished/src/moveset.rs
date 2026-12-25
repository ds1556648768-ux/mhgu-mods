//! Equipment-selected branches. All times refer to the current GU motion at 60 Hz.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    X,
    A,
    Pair,
    Skill,
    Ash,
    Roll(u16),
    Sheathe,
}

pub type Links = &'static [(Key, u8)];

pub fn next(links: Links, key: Key) -> Option<u8> {
    links
        .iter()
        .find_map(|&(input, id)| (input == key).then_some(id))
}

#[derive(Clone, Copy)]
pub enum Cue {
    Sound { first: u8, takes: u8 },
    Blades,
    World { route: usize, offset: [f32; 3] },
}

pub struct Timeline {
    pub blend_in: u16,
    pub chain: u16,
    pub recover: u16,
    pub blend_out: u16,
    /// Optional baked 60 Hz frame window `[start, end)` with heavy impact resistance.
    pub heavy_armor: Option<(u16, u16)>,
    pub cues: &'static [(u16, Cue)],
}

#[derive(Clone, Copy)]
pub struct Hit {
    pub frames: (u16, u16),
    pub group: u8,
    pub damage: Damage,
}

#[derive(Clone, Copy)]
pub enum WorldArea {
    /// Stationary world sphere spawned at hunter joint 0 (e.g. Starcaller Cry follow-up).
    Sphere {
        radius: f32,
        priority: mhgu_sdk::combat::hit::PartPriority,
    },
    /// Forward-propagating line of terrain-snapped gravity bursts (e.g. Ruins Greatsword).
    GroundWave {
        radius: f32,
        priority: mhgu_sdk::combat::hit::PartPriority,
        start_distance: f32,
        step_distance: f32,
        steps: u8,
        step_frames: f32,
        effect_route: usize,
        sound_first: u8,
        sound_takes: u8,
    },
}

#[derive(Clone, Copy)]
pub enum Damage {
    Cut {
        motion: u16,
        stop: u8,
    },
    Fixed {
        percent: u8,
        stun: u8,
        art_gain: u16,
        world: Option<WorldArea>,
    },
}

#[derive(Clone, Copy)]
pub struct Pull {
    pub frames: (u16, u16),
    pub radius: f32,
    pub stop: f32,
}

pub struct PullStep {
    pull: Pull,
    fraction: f32,
    limit: f32,
}

impl Pull {
    pub fn step(self, previous: f32, now: f32) -> Option<PullStep> {
        let (first, last) = (f32::from(self.frames.0), f32::from(self.frames.1));
        let start = previous.max(first);
        let elapsed = now.min(last) - start;
        if elapsed <= 0. {
            return None;
        }
        // All unobstructed targets reach the inner circle together. Limit late
        // arrivals to the speed of a monster caught at the outer edge.
        Some(PullStep {
            pull: self,
            fraction: elapsed / (last - start),
            limit: (self.radius - self.stop) * elapsed / (last - first),
        })
    }
}

impl PullStep {
    pub fn travel(&self, distance: f32) -> f32 {
        if distance <= self.pull.stop || distance > self.pull.radius {
            return 0.;
        }
        ((distance - self.pull.stop) * self.fraction).min(self.limit)
    }
}

pub struct Move {
    /// Stable action ID within this set and slot in its motion bank.
    pub slot: u8,
    pub cost: u8,
    pub timeline: Timeline,
    pub links: Links,
    pub hits: &'static [Hit],
    pub pull: Option<Pull>,
}

pub struct Charge {
    pub hold: u8,
    pub release: u8,
    pub full: u16,
}

/// Synchronize the hand-off and size change with the baked equipment motions.
pub struct Transfer {
    pub draw: u8,
    pub sheathe: u8,
    pub grab: f32,
    pub full_size: f32,
    pub draw_end: f32,
    pub sheathe_end: f32,
    pub attack_start: f32,
    pub attack_rate: f32,
    /// (ordinary attack, version starting from the back)
    pub attacks: &'static [(u8, u8)],
}

impl Transfer {
    pub fn draw_variant(&self, slot: u8) -> u8 {
        self.attacks
            .iter()
            .find_map(|&(base, variant)| (base == slot).then_some(variant))
            .unwrap_or(slot)
    }

    pub fn base(&self, slot: u8) -> u8 {
        self.attacks
            .iter()
            .find_map(|&(base, variant)| (variant == slot).then_some(base))
            .unwrap_or(slot)
    }
}

pub struct Graph {
    pub idle: u8,
    pub walk: u8,
    pub charge: Option<Charge>,
    /// GU scene frames refreshed while an attack in this set is active.
    pub super_armor_frames: u16,
    /// Action and total guard duration, including the entry blend.
    pub opening_guard: Option<(u8, u16)>,
    pub transfer: Transfer,
    pub draw: Links,
    pub drawn: Links,
    pub moves: &'static [Move],
    /// Matched poses (previous slot, next slot, last matching frame, blend).
    pub transitions: &'static [(u8, u8, u16, u16)],
    /// Bindable Ashes of War supported by this moveset: (ash_id, move_slot).
    pub ashes: &'static [(u16, u8)],
}

impl Graph {
    pub fn find(&self, slot: u8) -> Option<&'static Move> {
        self.moves.iter().find(|m| m.slot == slot)
    }

    pub fn ash_slot(&self, id: u16) -> Option<u8> {
        self.ashes
            .iter()
            .find_map(|&(ash, slot)| (ash == id && self.find(slot).is_some()).then_some(slot))
    }

    pub fn release(&self, slot: u8, frame: f32, held: bool) -> Option<u8> {
        let charge = self.charge.as_ref()?;
        (slot == charge.hold && !held && frame < f32::from(charge.full)).then_some(charge.release)
    }

    pub fn blend(&self, from: u8, frame: f32, next: &Move) -> u16 {
        // GU holds the incoming pose at frame zero for the entire blend.
        // As the outgoing clip recovers, ease back to the full TAE duration.
        let from = self.transfer.base(from);
        let full = next.timeline.blend_in;
        if let Some(charge) = &self.charge
            && (from, next.slot) == (charge.hold, charge.release)
        {
            // The wind-up is already bringing the sword to the release pose.
            return full.saturating_sub(frame as u16).max(4);
        }
        for &(a, b, until, short) in self.transitions {
            if from == a && next.slot == b {
                let late = (frame - f32::from(until)).max(0.) as u16;
                return short.saturating_add(late).min(full);
            }
        }
        full
    }
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Branch {
    Attack(u8),
    Roll(u16),
    Sheathe,
}

impl Move {
    /// Buffer valid presses during the last 16 frames before the cancel window.
    /// A held shoulder alone cannot turn the first cast into its follow-up.
    pub fn branch(
        &self,
        frame: f32,
        key: Option<Key>,
        ash: Option<u8>,
        queued: &mut Option<Branch>,
    ) -> Option<Branch> {
        if frame >= f32::from(self.timeline.recover) {
            return None;
        }
        if frame + 16. >= f32::from(self.timeline.chain)
            && let Some(key) = key
        {
            let branch = match key {
                Key::Roll(yaw) => Some(Branch::Roll(yaw)),
                Key::Sheathe => Some(Branch::Sheathe),
                Key::Ash => ash.map(Branch::Attack),
                _ => next(self.links, key).map(Branch::Attack),
            };
            if branch.is_some() {
                *queued = branch;
            }
        }
        if frame >= f32::from(self.timeline.chain) {
            queued.take()
        } else {
            None
        }
    }
}

impl Hit {
    /// GU advances the active contact. A late tick may shorten it, never replay it.
    pub fn remaining(&self, previous: f32, now: f32) -> Option<f32> {
        let (start, end) = (f32::from(self.frames.0), f32::from(self.frames.1));
        (previous < start && now >= start && now < end).then_some(end - now)
    }
}
