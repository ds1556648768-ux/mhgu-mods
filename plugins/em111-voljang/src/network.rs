//! CommonLarge action parameters and controller snapshots for Voljang.
use crate::{ActionId, MonsterContext, State, actions::group3, control, with_state};
use mhgu_sdk::{
    monster::network::{self, CheckedCodec, Words},
    scene::random_u32,
};

pub(super) static CODEC: CheckedCodec = CheckedCodec {
    pack,
    unpack,
    snapshot: Some(receive),
};

#[derive(Clone, Copy)]
struct Phase {
    action: ActionId,
    // Low 16 bits of the initiating action serial, not the snapshot serial.
    entry: u16,
    flags: u16,
}

impl Phase {
    fn stage(self) -> u8 {
        ((self.flags >> 3) & 7) as u8
    }
}

#[derive(Default)]
pub(super) struct Replica {
    serial: u32,
    received: Option<(u8, u32)>,
    entry: Option<u32>,
    elapsed: f32,
    sent: Option<(u16, u32)>,
    pending: Option<(ActionId, u32)>,
    phase: Option<Phase>,
}

fn action_bits(action: ActionId) -> u32 {
    u32::from(action.group) | (u32::from(action.slot) << 8)
}

// The upper ten bits carry the part counters needed by appearance and
// knockdowns. GU's break stages do not include every stagger threshold.
const PARTS: [(usize, u32, u8); 6] = [
    (0, 6, 2),
    (1, 8, 1),
    (2, 9, 1),
    (4, 10, 2),
    (5, 12, 2),
    (6, 14, 2),
];

fn state_flags(s: &State) -> u32 {
    let mut flags = u32::from(s.rage_pending)
        | (u32::from(s.vanished) << 1)
        | (u32::from(s.rage_visual_unlocked) << 2)
        | (u32::from(s.motion.stage & 7) << 3);
    for (part, shift, max) in PARTS {
        flags |= u32::from(s.part_hits[part].min(max)) << shift;
    }
    flags
}

fn packet(s: &mut State, flags: u32, parameter: u32) -> Words {
    s.replica.serial = s.replica.serial.wrapping_add(1);
    [
        s.replica.serial,
        u32::from(s.rage_damage) | (flags << 16),
        u32::from(s.cd_rush as u16) | (u32::from(s.cd_meteor as u16) << 16),
        parameter,
    ]
}

extern "C" fn pack(ctx: &MonsterContext<'_>, action: ActionId, out: &mut Words) {
    let parameter = control::fall_side(ctx, action)
        .map(u32::from)
        .unwrap_or_else(|| unsafe { random_u32() });
    with_state(ctx, |s| {
        // GU packs before the first tick. The current motion still belongs
        // to the previous action, so only persistent data is meaningful.
        *out = packet(s, state_flags(s) & !0x3e, parameter);
        s.replica.entry = Some(out[0]);
        s.replica.pending = Some((action, parameter));
        s.replica.sent = None;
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
    let [serial, word1, word2, parameter] = words;
    let rage = word1 as u16;
    if rage > crate::port::RAGE_THRESHOLD {
        return false;
    }
    let flags = (word1 >> 16) as u16;
    with_state(ctx, |s| {
        let r = &mut s.replica;
        if r.received.is_none_or(|(from, _)| from != controller) {
            r.received = None;
            r.phase = None;
            r.pending = None;
            r.entry = None;
        }
        if let Some((_, last)) = r.received
            && serial.wrapping_sub(last) as i32 <= 0
        {
            // A newer snapshot can overtake its own action. Let GU enter
            // that action exactly once, without rolling back the snapshot.
            let (Some(id), Some(phase)) = (action, r.phase) else {
                return false;
            };
            if phase.action != id
                || phase.entry != serial as u16
                || last.wrapping_sub(serial) > u32::from(u16::MAX)
                || r.entry == Some(serial)
            {
                return false;
            }
            r.entry = Some(serial);
            r.pending = Some((id, parameter));
            return true;
        }
        r.received = Some((controller, serial));
        r.serial = serial;
        r.sent = None;
        if let Some(id) = action {
            r.phase = None;
            r.entry = Some(serial);
            r.pending = Some((id, parameter));
        } else {
            r.phase = Some(Phase {
                action: ActionId::new(parameter as u8, (parameter >> 8) as u8),
                entry: (parameter >> 16) as u16,
                flags,
            });
        }
        s.rage_damage = rage;
        s.rage_pending = flags & 1 != 0;
        s.cd_rush = f32::from(word2 as u16);
        s.cd_meteor = f32::from((word2 >> 16) as u16);
        for (part, shift, max) in PARTS {
            let count = (flags >> shift) as u8 & if max == 1 { 1 } else { 3 };
            s.part_hits[part] = s.part_hits[part].max(count.min(max));
        }
        true
    })
}

fn phase(ctx: &MonsterContext<'_>, action: ActionId) -> Option<Phase> {
    let controller = ctx.network_controller()?;
    with_state(ctx, |s| {
        let r = &s.replica;
        r.phase.filter(|p| {
            p.action == action
                && r.received.is_some_and(|(from, _)| from == controller)
                && r.entry.is_none_or(|id| id as u16 == p.entry)
        })
    })
}

pub(crate) fn remote_stage(ctx: &MonsterContext<'_>, action: ActionId) -> Option<u8> {
    phase(ctx, action).map(Phase::stage)
}

pub(super) fn follow(ctx: &MonsterContext<'_>, action: ActionId) {
    if ctx.locally_owned() || ![crate::RAGE_IGNITE, group3(7), group3(25)].contains(&action) {
        return;
    }
    let Some(p) = phase(ctx, action) else { return };
    with_state(ctx, |s| {
        if action == crate::RAGE_IGNITE {
            s.rage_visual_unlocked |= p.flags & 4 != 0;
        } else if action == group3(7) && p.stage() == 3 && s.motion.stage < 3 {
            s.airborne = true;
            s.vanished = true;
            s.motion.stage = 3;
            s.motion.wait_frames = 32.;
        } else if action == group3(25) && p.flags & 2 == 0 {
            s.vanished = false;
            s.motion.wait_frames = 0.;
        }
    });
}

pub(super) fn begin(s: &mut State, action: ActionId) {
    if let Some((id, value)) = s.replica.pending.take()
        && id == action
    {
        if matches!(action, control::TOPPLE | control::STUN) {
            s.control.right = value != 0;
        } else {
            s.sound_seed = (value as u16).max(1);
        }
    }
}

pub(super) fn publish(ctx: &MonsterContext<'_>, frames: f32) {
    if !ctx.locally_owned() || ctx.network_controller().is_none() || ctx.health().0 == 0 {
        return;
    }
    let action = ctx.current_action();
    let update = with_state(ctx, |s| {
        s.replica.received = None;
        s.replica.phase = None;
        s.replica.elapsed += frames;
        let flags = state_flags(s);
        let meta = (s.rage_damage, (flags << 16) | action_bits(action));
        if s.replica.sent == Some(meta) && s.replica.elapsed < 60. {
            return None;
        }
        let parameter = action_bits(action) | (s.replica.entry.unwrap_or(0) << 16);
        Some((packet(s, flags, parameter), meta))
    });
    if let Some((words, meta)) = update
        && network::send(ctx, &words)
    {
        with_state(ctx, |s| {
            s.replica.elapsed = 0.;
            s.replica.sent = Some(meta);
        });
    }
}
