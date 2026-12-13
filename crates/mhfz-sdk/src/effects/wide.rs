//! Wide definitions use three independent per-axis rate variations. Only
//! the cumulative coefficients are packed. The native particle owns the seed.
use super::{GAME_TEXT, matches, read};

#[derive(Clone, Copy)]
pub(super) struct Sample {
    first: u32,
    second: u32,
    seed: u32,
    half: bool,
}

impl Sample {
    pub(super) unsafe fn new(params: u32, node: u32) -> Option<Self> {
        unsafe {
            if !matches(params)
                || read::<[u8; 3]>(params, 116) != *b"FZR"
                || read::<u8>(params, 119) & 2 == 0
            {
                return None;
            }
            let table = params + u32::from(read::<u16>(params, 114));
            let count = u32::from(read::<u16>(table, 4));
            let age = read::<u32>(node, 20).saturating_sub(read::<u32>(table, 0));
            if age == 0 || count == 0 {
                return None;
            }
            let ticks = read::<u16>(table, 6) != 0;
            let index = if ticks { age - 1 } else { (age - 1) / 2 };
            let first = table + 8 + 36 * index.min(count - 1);
            // Both variates are held by GU for the particle's lifetime.
            // Window siblings inherit the same random cursors at A9958C.
            let color = u32::from(read::<u16>(node, 258));
            let rotation = read::<u32>(node, 160);
            Some(Self {
                first,
                second: if index == 0 { 0 } else { first - 36 },
                seed: rotation.wrapping_mul(0x9e37_79b9).rotate_left(7) ^ color,
                half: !ticks && age & 1 != 0 && index < count,
            })
        }
    }

    pub(super) unsafe fn deviation(self, channel: u32) -> [f32; 3] {
        unsafe {
            let spread = read::<[f32; 3]>(self.first, channel * 12);
            let prior = if self.half && self.second != 0 {
                read::<[f32; 3]>(self.second, channel * 12)
            } else {
                [0.; 3]
            };
            core::array::from_fn(|axis| {
                let amplitude = if self.half {
                    (spread[axis] + prior[axis]) * 0.5
                } else {
                    spread[axis]
                };
                if amplitude == 0. {
                    return 0.;
                }
                let index = self.seed.wrapping_add(channel * 3 + axis as u32) & 4095;
                // Vita 81F826B2 uses (rand & 1023) - 512, times 0.002.
                let bits = read::<u32>(GAME_TEXT + 0x177ef60, index * 4) & 1023;
                (bits as i32 - 512) as f32 * 0.002 * amplitude
            })
        }
    }
}
