//! Action parameters and controller-owned awakening state.
use crate::{ActionId, MonsterContext, State, TURN, Target, control, port, with_state};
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

// The controller and its peers use the same live values. Only the first
// group survives an in-quest rebuild of a damaged actor.
#[derive(Default)]
pub(super) struct Synced {
    pub awake: bool,
    pub charge: u8,
    pub charge_frames: f32,
    pub rage_damage: u16,
    pub part_four_hit_yaw: u16,

    // Action parameters and phase, reset on a new actor.
    pub turn_macro: u8,
    pub turn_target: Option<Angle>,
    pub topple_right: bool,
}

impl Synced {
    pub fn for_rebind(&self) -> Self {
        Self {
            awake: self.awake,
            charge: self.charge,
            charge_frames: self.charge_frames,
            rage_damage: self.rage_damage,
            part_four_hit_yaw: self.part_four_hit_yaw,
            ..Self::default()
        }
    }

    fn state_word(&self) -> u32 {
        u32::from(self.charge) | (u32::from(self.awake) << 8) | (u32::from(self.rage_damage) << 16)
    }
}

// Packet order and pending input are private to this spawn.
#[derive(Default)]
pub(super) struct Stream {
    serial: u32,
    controller: Option<u8>,
    entry: Option<u32>,
    expected: Option<u32>,
    sent: Option<u32>,
    elapsed: f32,
    pending: Option<(ActionId, u32)>,
}

impl Stream {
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

fn ground_stagger(action: ActionId) -> bool {
    action.group == 10 && matches!(action.slot, 7 | 14 | 20)
}

extern "C" fn pack(ctx: &MonsterContext<'_>, action: ActionId, out: &mut Words) {
    let parameter = if action == control::TOPPLE {
        u32::from(control::topple_right(ctx))
    } else if action == TURN {
        let yaw = Target::motion_bearing(ctx).map_or(ctx.yaw(), |b| b.yaw.units());
        u32::from(yaw) | (u32::from(with_state(ctx, |s| s.synced.turn_macro)) << 16)
    } else if ground_stagger(action) {
        with_state(ctx, |s| u32::from(s.synced.part_four_hit_yaw))
    } else {
        0
    };
    with_state(ctx, |s| {
        let serial = s.stream.next();
        *out = [
            serial,
            s.synced.state_word(),
            s.synced.charge_frames.to_bits(),
            parameter,
        ];
        s.stream.entry = Some(serial);
        s.stream.pending = Some((action, parameter));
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
    let rage = (value >> 16) as u16;
    let frames = f32::from_bits(frames);
    if rage > port::RAGE_THRESHOLD
        || charge > 120
        || (!awake && charge != 0)
        || !(0.0..30.).contains(&frames)
    {
        return false;
    }
    with_state(ctx, |s| {
        let r = &mut s.stream;
        let new_owner = r.controller != Some(controller);
        if new_owner {
            r.pending = None;
            r.entry = None;
            r.expected = None;
        }
        if !new_owner && serial.wrapping_sub(r.serial) as i32 <= 0 {
            // A snapshot can pass its own action. Only that entry may still
            // reach GU, once, without undoing the newer charge and rage data.
            if action.is_none() || r.expected != Some(serial) || r.entry == Some(serial) {
                return false;
            }
        } else {
            r.controller = Some(controller);
            r.serial = serial;
            r.sent = None;
            s.synced.rage_damage = rage;
            if awake {
                s.synced.awake = true;
                s.synced.charge = charge;
                s.synced.charge_frames = frames;
            }
        }
        if let Some(id) = action {
            r.entry = Some(serial);
            r.expected = None;
            r.pending = Some((id, parameter));
        } else {
            let age = (serial as u16).wrapping_sub(parameter as u16);
            r.expected = (age != 0).then(|| serial.wrapping_sub(u32::from(age)));
        }
        true
    })
}

pub(super) fn begin(s: &mut State, action: ActionId) {
    let parameter = s
        .stream
        .pending
        .take()
        .filter(|(id, _)| *id == action)
        .map(|(_, value)| value);
    if action == TURN {
        s.synced.turn_target = parameter.map(|p| Angle::from_units(p as u16));
        if let Some(value) = parameter {
            s.synced.turn_macro = (value >> 16) as u8;
            s.requests = match port::requests(s.synced.turn_macro, 0) {
                [(1, 2), rest @ ..] => rest,
                _ => &[],
            };
        }
    } else if let Some(value) = parameter {
        if action == control::TOPPLE {
            s.synced.topple_right = value != 0;
        } else if ground_stagger(action) {
            s.synced.part_four_hit_yaw = value as u16;
        }
    }
}

// Batch hits from the same scene update. Repeat the full snapshot for late peers.
pub(super) fn publish(ctx: &MonsterContext<'_>, frames: f32) {
    if !ctx.locally_owned() || ctx.network_controller().is_none() || ctx.health().0 == 0 {
        return;
    }
    let update = with_state(ctx, |s| {
        let flags = s.synced.state_word();
        let r = &mut s.stream;
        r.elapsed += frames;
        if r.sent == Some(flags) && r.elapsed < 60. {
            return None;
        }
        if flags == 0 && r.sent.is_none() && !r.following() {
            return None;
        }
        let serial = r.next();
        r.elapsed = 0.;
        r.sent = Some(flags);
        let entry = r.entry.unwrap_or(serial) as u16;
        Some([
            serial,
            flags,
            s.synced.charge_frames.to_bits(),
            u32::from(entry),
        ])
    });
    if let Some(words) = update
        && !network::send(ctx, &words)
    {
        with_state(ctx, |s| s.stream.sent = None);
    }
}
