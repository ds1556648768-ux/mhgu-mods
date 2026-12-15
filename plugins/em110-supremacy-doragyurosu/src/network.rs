//! Action parameters and controller-owned awakening state.
use crate::{ActionId, MonsterContext, State, control, random_u32, with_state};
use mhgu_sdk::monster::network::{self, Codec, Words};

pub(super) static CODEC: Codec = Codec {
    pack,
    unpack,
    snapshot: Some(receive),
};

#[derive(Default)]
pub(super) struct Replica {
    serial: u32,
    received: Option<(u8, u32)>,
    sent_charge: Option<u8>,
    elapsed: f32,
    pending: Option<(ActionId, u32)>,
    seed: Option<u32>,
}

impl Replica {
    pub(super) fn following(&self) -> bool {
        self.received.is_some()
    }
}

fn snapshot(s: &mut State) -> Words {
    s.replica.serial = s.replica.serial.wrapping_add(1);
    [
        s.replica.serial,
        u32::from(s.charge) | (u32::from(s.awake) << 8) | (u32::from(s.rage_damage) << 16),
        s.charge_frames.to_bits(),
        0,
    ]
}

fn randomized(action: ActionId) -> bool {
    action.group == 3 && matches!(action.slot, 133 | 192) // clips 110 and 166
}

extern "C" fn pack(ctx: &MonsterContext<'_>, action: ActionId, out: &mut Words) {
    let parameter = if action == control::TOPPLE {
        Some(u32::from(control::topple_right(ctx)))
    } else {
        randomized(action).then(|| unsafe { random_u32() })
    };
    with_state(ctx, |s| {
        *out = snapshot(s);
        out[3] = parameter.unwrap_or(0);
        s.replica.pending = parameter.map(|value| (action, value));
    });
}

extern "C" fn unpack(ctx: &MonsterContext<'_>, action: ActionId, words: &Words) {
    // A newer charge snapshot may precede this action. It cannot replace the
    // parameter attached to GU's own action, even when both packets cross in flight.
    with_state(ctx, |s| {
        s.replica.pending =
            (randomized(action) || action == control::TOPPLE).then_some((action, words[3]));
    });
    receive(ctx, words);
}

extern "C" fn receive(ctx: &MonsterContext<'_>, words: &Words) {
    let Some(controller) = ctx.network_controller() else {
        return;
    };
    let [serial, value, frames, _] = *words;
    let charge = value as u8;
    let awake = value & 256 != 0;
    let frames = f32::from_bits(frames);
    if charge > 120 || (!awake && charge != 0) || !(0.0..30.).contains(&frames) {
        return;
    }
    with_state(ctx, |s| {
        if let Some((from, last)) = s.replica.received
            && from == controller
            && serial.wrapping_sub(last) as i32 <= 0
        {
            return;
        }
        s.replica.received = Some((controller, serial));
        s.replica.serial = serial;
        s.replica.sent_charge = None;
        s.rage_damage = (value >> 16) as u16;
        if awake {
            s.awake = true;
            s.charge = charge;
            s.charge_frames = frames;
        }
    });
}

pub(super) fn begin(s: &mut State, action: ActionId) {
    let parameter = s
        .replica
        .pending
        .take()
        .filter(|(id, _)| *id == action)
        .map(|(_, value)| value);
    s.replica.seed = parameter.filter(|_| randomized(action));
    if action == control::TOPPLE
        && let Some(right) = parameter
    {
        s.control.topple_right = right != 0;
    }
}

// Batch all hits of this scene update. Repeat a full snapshot for late peers.
pub(super) fn publish(ctx: &MonsterContext<'_>, frames: f32) {
    if !ctx.locally_owned() || ctx.network_controller().is_none() || ctx.health().0 == 0 {
        return;
    }
    let update = with_state(ctx, |s| {
        s.replica.received = None;
        if !s.awake {
            return None;
        }
        s.replica.elapsed += frames;
        if s.replica.sent_charge == Some(s.charge) && s.replica.elapsed < 60. {
            return None;
        }
        s.replica.elapsed = 0.;
        s.replica.sent_charge = Some(s.charge);
        Some(snapshot(s))
    });
    if let Some(words) = update {
        network::send(ctx, &words);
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
