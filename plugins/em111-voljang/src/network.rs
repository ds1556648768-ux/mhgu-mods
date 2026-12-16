//! CommonLarge action parameters and controller snapshots for Voljang.
use crate::{ActionId, MonsterContext, State, actions::group3, control, with_state};
use mhgu_sdk::monster::network::{self, CheckedCodec, Words};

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

// The controller and its peers use the same live values. Only the first
// group survives an in-quest rebuild of a damaged actor.
#[derive(Default)]
pub(super) struct Synced {
    pub rage_damage: u16,
    pub rage_pending: bool,
    pub cd_rush: f32,
    pub cd_meteor: f32,

    // Action parameters and phase, reset on a new actor.
    pub topple_right: bool,
    pub stage: u8,
    pub vanished: bool,
    pub rage_visual_unlocked: bool,
}

impl Synced {
    pub fn for_rebind(&self) -> Self {
        Self {
            rage_damage: self.rage_damage,
            rage_pending: self.rage_pending,
            cd_rush: self.cd_rush,
            cd_meteor: self.cd_meteor,
            ..Self::default()
        }
    }

    fn flags(&self) -> u32 {
        u32::from(self.rage_pending)
            | (u32::from(self.vanished) << 1)
            | (u32::from(self.rage_visual_unlocked) << 2)
            | (u32::from(self.stage & 7) << 3)
    }
}

// Packet order and pending input are private to this spawn.
#[derive(Default)]
pub(super) struct Stream {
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

fn packet(s: &mut State, flags: u32, parameter: u32) -> Words {
    s.stream.serial = s.stream.serial.wrapping_add(1);
    [
        s.stream.serial,
        u32::from(s.synced.rage_damage) | (flags << 16),
        u32::from(s.synced.cd_rush as u16) | (u32::from(s.synced.cd_meteor as u16) << 16),
        parameter,
    ]
}

extern "C" fn pack(ctx: &MonsterContext<'_>, action: ActionId, out: &mut Words) {
    let parameter = u32::from(control::fall_side(ctx, action).unwrap_or_default());
    with_state(ctx, |s| {
        // GU packs before the first tick. The current motion still belongs
        // to the previous action, so only persistent data is meaningful.
        *out = packet(s, s.synced.flags() & !0x3e, parameter);
        s.stream.entry = Some(out[0]);
        s.stream.pending = Some((action, parameter));
        s.stream.sent = None;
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
        let r = &mut s.stream;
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
        s.synced.rage_damage = rage;
        s.synced.rage_pending = flags & 1 != 0;
        s.synced.cd_rush = f32::from(word2 as u16);
        s.synced.cd_meteor = f32::from((word2 >> 16) as u16);
        true
    })
}

fn remote_phase(ctx: &MonsterContext<'_>, action: ActionId) -> Option<Phase> {
    if ctx.locally_owned() {
        return None;
    }
    let controller = ctx.network_controller()?;
    with_state(ctx, |s| {
        let r = &s.stream;
        r.phase.filter(|p| {
            p.action == action
                && r.received.is_some_and(|(from, _)| from == controller)
                && r.entry.is_none_or(|id| id as u16 == p.entry)
        })
    })
}

pub(super) fn remote_stage(ctx: &MonsterContext<'_>, action: ActionId) -> Option<u8> {
    remote_phase(ctx, action).map(Phase::stage)
}

/// A snapshot may catch up a late entry. Never wait for it at a local cut.
pub(super) fn past_approach(ctx: &MonsterContext<'_>) -> bool {
    remote_stage(ctx, ctx.current_action()).is_some_and(|stage| stage >= 1)
}

pub(super) fn follow(ctx: &MonsterContext<'_>, action: ActionId) {
    if ![crate::RAGE_IGNITE, group3(7), group3(25)].contains(&action) {
        return;
    }
    let Some(p) = remote_phase(ctx, action) else {
        return;
    };
    with_state(ctx, |s| {
        if action == crate::RAGE_IGNITE {
            s.synced.rage_visual_unlocked |= p.flags & 4 != 0;
        } else if action == group3(7) && p.stage() == 3 && s.synced.stage < 3 {
            s.airborne = true;
            s.synced.vanished = true;
            s.synced.stage = 3;
            s.motion.wait_frames = 32.;
        } else if action == group3(25) && p.flags & 2 == 0 {
            s.synced.vanished = false;
            s.motion.wait_frames = 0.;
        }
    });
}

pub(super) fn begin(s: &mut State, action: ActionId) {
    s.synced.stage = 0;
    if let Some((id, value)) = s.stream.pending.take()
        && id == action
        && matches!(action, control::TOPPLE | control::STUN)
    {
        s.synced.topple_right = value != 0;
    }
}

pub(super) fn publish(ctx: &MonsterContext<'_>, frames: f32) {
    if !ctx.locally_owned() || ctx.network_controller().is_none() || ctx.health().0 == 0 {
        return;
    }
    let action = ctx.current_action();
    let update = with_state(ctx, |s| {
        s.stream.received = None;
        s.stream.phase = None;
        s.stream.elapsed += frames;
        let flags = s.synced.flags();
        let meta = (s.synced.rage_damage, (flags << 16) | action_bits(action));
        if s.stream.sent == Some(meta) && s.stream.elapsed < 60. {
            return None;
        }
        let parameter = action_bits(action) | (s.stream.entry.unwrap_or(0) << 16);
        Some((packet(s, flags, parameter), meta))
    });
    if let Some((words, meta)) = update
        && network::send(ctx, &words)
    {
        with_state(ctx, |s| {
            s.stream.elapsed = 0.;
            s.stream.sent = Some(meta);
        });
    }
}
