//! uEm048 857060, 858BFC, 858CEC and 8579FC, specialized for species 49.
use mhgu_sdk::monster::ActionId;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Charge {
    pub level: u8,
    pub active: bool,
    alerted: bool,
}

impl Charge {
    pub fn query(self, selector: u8) -> i32 {
        match selector {
            0 => i32::from(self.active),
            1 => i32::from((self.level / 25).min(3)),
            2..=4 | 6 => 1,
            5 => i32::from(self.level >= 100),
            10 => i32::from(!self.active && self.level >= 100),
            11 => i32::from(self.alerted),
            _ => 0,
        }
    }

    pub fn pack(self) -> u32 {
        u32::from(self.level) | (u32::from(self.active) << 8) | (u32::from(self.alerted) << 9)
    }

    pub fn unpack(flags: u32) -> Option<Self> {
        let level = flags as u8;
        let active = flags & 256 != 0;
        (flags < 1024 && level <= 100 && (!active || level != 0)).then_some(Self {
            level,
            active,
            alerted: flags & 512 != 0,
        })
    }

    pub fn accept(&mut self, next: ActionId, previous: ActionId, hp: f32, part: u8) {
        if next.group == 11 {
            *self = Self::default();
            return;
        }
        let gain = match (next.group, next.slot) {
            (1, 3) => 50,
            (1, 4 | 21) => {
                self.active = true;
                self.level = 100;
                0
            }
            (1, 5) => {
                self.active = false;
                self.level = 0;
                0
            }
            (1, 6 | 15..=17 | 28..=33) => {
                // E0D0E8, both upper-rank encounters use the em049 column.
                if hp >= 0.9 {
                    15
                } else if hp >= 0.75 {
                    20
                } else {
                    25
                }
            }
            (1, 9) => 25,
            (1, 36 | 39 | 41 | 43) => {
                self.alerted = true;
                0
            }
            (2, 38..=42) => 20,
            _ => 0,
        };
        if self.level < 100 && gain > 0 {
            let cap = if next.group == 2 && next.slot != 40 {
                99
            } else {
                100
            };
            self.level = (self.level + gain).min(cap);
        }
        if !self.active {
            return;
        }
        // On high and G rank, spending charge on an attack alone leaves at
        // least one point. A stagger or knockdown can then discharge the coat.
        if previous.group == 7 {
            let cost = match previous.slot {
                22 | 94 | 113..=115 | 186 | 187 | 201 | 215 | 216 => 2,
                0 | 1 | 85 | 87 | 107 | 108 | 122..=124 | 198 | 203 | 206..=208 | 210 => 1,
                _ => 0,
            };
            self.level = self.level.saturating_sub(cost).max(1);
        }
        let penalty = match (next.group, next.slot, part) {
            (10, 7, 2) | (10, 167 | 175, _) => 50,
            (10, 7, 0 | 3..=6)
            | (10, 20, 0 | 3 | 4)
            | (10, 114, 7)
            | (10, 32 | 96 | 99 | 101 | 102, _) => 30,
            (10, 7, _) => 15,
            _ => 0,
        };
        self.level = self.level.saturating_sub(penalty);
        self.active = self.level != 0;
    }
}
