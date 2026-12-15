//! Action parameters and controller-owned awakening state.
use crate::{ActionId, MonsterContext, State, TURN, Target, control, port, random_u32, with_state};
use mhfz_sdk::monster::target::Targeting;
use mhgu_sdk::{
    geometry::Angle,
    monster::network::{self, CheckedCodec, Words},
};

pub(super) static CODEC: CheckedCodec = CheckedCodec {
    pack,
    unpack,
    snapshot: Some(receive),
};

#[derive(Default)]
pub(super) struct Replica {
    serial: u32,
    controller: Option<u8>,
    entry: Option<u32>,
    expected: Option<u32>,
    sent: Option<(u32, u16)>,
    elapsed: f32,
    pending: Option<(ActionId, u32)>,
    seed: Option<u32>,
}

impl Replica {
    pub(super) fn revise(&mut self) {
        *self = Self {
            seed: self.seed,
            ..Self::default()
        };
    }

    pub(super) fn following(&self) -> bool {
        self.controller.is_some()
    }

    fn next(&mut self) -> u32 {
        if self.controller.take().is_some() {
            self.entry = None;
            self.expected = None;
        }
        self.serial = self.serial.wrapping_add(1);
        self.serial
    }
}

// Keep the full part-4 counter for the periodic topple. Other counters
// only affect appearance and rewards up to the last EMD 150..157 break.
fn state(s: &State) -> u32 {
    u32::from(s.charge)
        | (u32::from(s.awake) << 8)
        | (u32::from(s.part_hits[4]) << 9)
        | (u32::from(s.rage_damage) << 16)
}

const PARTS: [(usize, u32, u8); 6] = [
    (0, 0, 2),
    (1, 2, 2),
    (2, 4, 4),
    (3, 7, 4),
    (5, 10, 2),
    (6, 12, 2),
];

fn breaks(s: &State) -> u16 {
    PARTS.into_iter().fold(0, |bits, (part, shift, max)| {
        bits | (u16::from(s.part_hits[part].min(max)) << shift)
    })
}

fn randomized(action: ActionId) -> bool {
    action.group == 3 && matches!(action.slot, 133 | 192) // clips 110 and 166
}

fn ground_stagger(action: ActionId) -> bool {
    action.group == 10 && matches!(action.slot, 7 | 14 | 20)
}

extern "C" fn pack(ctx: &MonsterContext<'_>, action: ActionId, out: &mut Words) {
    let parameter = if action == control::TOPPLE {
        u32::from(control::topple_right(ctx))
    } else if action == TURN {
        let yaw = Target::current(ctx).map_or(ctx.yaw(), |b| b.yaw.units());
        u32::from(yaw) | (u32::from(with_state(ctx, |s| s.turn_macro)) << 16)
    } else if ground_stagger(action) {
        with_state(ctx, |s| u32::from(s.part_four_hit_yaw))
    } else if randomized(action) {
        unsafe { random_u32() }
    } else {
        0
    };
    with_state(ctx, |s| {
        let serial = s.replica.next();
        *out = [serial, state(s), s.charge_frames.to_bits(), parameter];
        s.replica.entry = Some(serial);
        s.replica.pending = Some((action, parameter));
    });
}

extern "C" fn unpack(ctx: &MonsterContext<'_>, action: ActionId, words: &Words) -> bool {
    accept(ctx, Some(action), *words)
}

extern "C" fn receive(ctx: &MonsterContext<'_>, words: &Words) {
    accept(ctx, None, *words);
}

fn accept(ctx: &MonsterContext<'_>, action: Option<ActionId>, words: Words) -> bool {
    let Some(controller) = ctx.network_controller() else {
        return false;
    };
    let [serial, value, frames, parameter] = words;
    let charge = value as u8;
    let awake = value & 256 != 0;
    let hits = ((value >> 9) & 127) as u8;
    let rage = (value >> 16) as u16;
    let frames = f32::from_bits(frames);
    if hits > 99
        || rage > port::RAGE_THRESHOLD
        || charge > 120
        || (!awake && charge != 0)
        || !(0.0..30.).contains(&frames)
    {
        return false;
    }
    with_state(ctx, |s| {
        let r = &mut s.replica;
        let new_owner = r.controller != Some(controller);
        if new_owner {
            r.pending = None;
            r.entry = None;
            r.expected = None;
        }
        if !new_owner && serial.wrapping_sub(r.serial) as i32 <= 0 {
            // A snapshot can pass its own action. Only that entry may still
            // reach GU, once, without undoing the newer charge and break data.
            if action.is_none() || r.expected != Some(serial) || r.entry == Some(serial) {
                return false;
            }
        } else {
            r.controller = Some(controller);
            r.serial = serial;
            r.sent = None;
            s.rage_damage = rage;
            s.part_hits[4] = s.part_hits[4].max(hits);
            if awake {
                s.awake = true;
                s.charge = charge;
                s.charge_frames = frames;
            }
        }
        if let Some(id) = action {
            r.entry = Some(serial);
            r.expected = None;
            r.pending = Some((id, parameter));
        } else {
            let age = (serial as u16).wrapping_sub(parameter as u16);
            r.expected = (age != 0).then(|| serial.wrapping_sub(u32::from(age)));
            for (part, shift, max) in PARTS {
                let count = (parameter >> (16 + shift)) as u8 & (2 * max - 1);
                s.part_hits[part] = s.part_hits[part].max(count.min(max));
            }
        }
        true
    })
}

pub(super) fn begin(s: &mut State, action: ActionId) {
    let parameter = s
        .replica
        .pending
        .take()
        .filter(|(id, _)| *id == action)
        .map(|(_, value)| value);
    s.replica.seed = parameter.filter(|_| randomized(action));
    if action == TURN {
        s.turn_target = parameter.map(|p| Angle::from_units(p as u16));
        if let Some(value) = parameter {
            s.turn_macro = (value >> 16) as u8;
            s.requests = match port::requests(s.turn_macro, 0) {
                [(1, 2), rest @ ..] => rest,
                _ => &[],
            };
        }
    } else if let Some(value) = parameter {
        if action == control::TOPPLE {
            s.control.topple_right = value != 0;
        } else if ground_stagger(action) {
            s.part_four_hit_yaw = value as u16;
        }
    }
}

// Batch hits from the same scene update. Repeat the full snapshot for late peers.
pub(super) fn publish(ctx: &MonsterContext<'_>, frames: f32) {
    if !ctx.locally_owned() || ctx.network_controller().is_none() || ctx.health().0 == 0 {
        return;
    }
    let update = with_state(ctx, |s| {
        let flags = (state(s), breaks(s));
        let r = &mut s.replica;
        r.elapsed += frames;
        if r.sent == Some(flags) && r.elapsed < 60. {
            return None;
        }
        if flags == (0, 0) && r.sent.is_none() && !r.following() {
            return None;
        }
        let serial = r.next();
        r.elapsed = 0.;
        r.sent = Some(flags);
        let entry = r.entry.unwrap_or(serial) as u16;
        Some([
            serial,
            flags.0,
            s.charge_frames.to_bits(),
            u32::from(entry) | (u32::from(flags.1) << 16),
        ])
    });
    if let Some(words) = update
        && !network::send(ctx, &words)
    {
        with_state(ctx, |s| s.replica.sent = None);
    }
}

// Address rolls by ball/component or by fan marker. Missing joints, skipped
// frames and cosmetic RNG consumption must not advance another projectile.
pub(super) fn roll(ctx: &MonsterContext<'_>, index: u32) -> u32 {
    let Some(seed) = with_state(ctx, |s| s.replica.seed) else {
        return unsafe { random_u32() };
    };
    let mut x = seed.wrapping_add(0x9e3779b9u32.wrapping_mul(index + 1));
    x = (x ^ (x >> 16)).wrapping_mul(0x85ebca6b);
    x = (x ^ (x >> 13)).wrapping_mul(0xc2b2ae35);
    x ^ (x >> 16)
}
