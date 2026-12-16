//! Only the accepted charge and serial extend GU's action. CB22C restores
//! all eight part counts, durability and the cut stage before the first tick.
//! Playback and a pending follow-up stay local to the actor.
use crate::{Actor, charge::Charge, with_actor};
use mhgu_sdk::monster::{
    ActionId,
    context::MonsterContext,
    network::{ActionSequence, CheckedCodec, Words},
};

pub(super) static CODEC: CheckedCodec = CheckedCodec {
    pack,
    unpack,
    snapshot: None,
};

#[derive(Clone, Copy, Default)]
pub(super) struct Synced {
    pub charge: Charge,
}

#[derive(Default)]
pub(super) struct Stream {
    sequence: ActionSequence,
    pending: Option<Entry>,
}

struct Entry {
    action: ActionId,
    charge: Charge,
    received: bool,
}

pub(super) struct Change {
    pub discharged: bool,
    pub refresh_zones: bool,
}

pub(super) fn begin(
    ctx: &MonsterContext<'_>,
    actor: &mut Actor,
    id: ActionId,
    entering: bool,
) -> Option<Change> {
    let pending = actor
        .stream
        .pending
        .take()
        .filter(|entry| entry.action == id);
    if !entering && pending.is_none() {
        return None;
    }
    let synced = &mut actor.synced;
    let before = synced.charge.active;
    let restored = pending.as_ref().is_some_and(|entry| entry.received);
    if let Some(entry) = pending {
        synced.charge = entry.charge;
    } else {
        synced.charge.accept(
            id,
            ctx.previous_action(),
            ctx.health_ratio(),
            ctx.break_reaction_part(),
        );
    }
    Some(Change {
        discharged: before && !synced.charge.active,
        refresh_zones: restored || before != synced.charge.active,
    })
}

impl Charge {
    fn pack(self) -> u32 {
        u32::from(self.level) | (u32::from(self.active) << 8) | (u32::from(self.alerted) << 9)
    }

    fn unpack(flags: u32) -> Option<Self> {
        let level = flags as u8;
        let active = flags & 256 != 0;
        (flags < 1024 && level <= 100 && (!active || level != 0)).then_some(Self {
            level,
            active,
            alerted: flags & 512 != 0,
        })
    }
}

// 76154 sends the action before its first tick. Resolve the gauge against
// the controller's HP and stagger part, which can be a tick ahead of the peer.
extern "C" fn pack(ctx: &MonsterContext<'_>, action: ActionId, words: &mut Words) {
    with_actor(ctx, |actor| {
        let mut charge = actor.synced.charge;
        charge.accept(
            action,
            ctx.current_action(),
            ctx.health_ratio(),
            ctx.break_reaction_part(),
        );
        actor.stream.pending = Some(Entry {
            action,
            charge,
            received: false,
        });
        *words = [
            0x3439_0000 | charge.pack(),
            0,
            0,
            u32::from(actor.stream.sequence.issue()),
        ];
    });
}

extern "C" fn unpack(ctx: &MonsterContext<'_>, action: ActionId, words: &Words) -> bool {
    let [flags, _, _, serial] = *words;
    if flags >> 16 != 0x3439 || serial > u32::from(u16::MAX) {
        return false;
    }
    let Some(charge) = Charge::unpack(flags & 0xffff) else {
        return false;
    };
    with_actor(ctx, |actor| {
        if !actor.stream.sequence.accept(ctx, serial as u16) {
            return false;
        }
        actor.stream.pending = Some(Entry {
            action,
            charge,
            received: true,
        });
        true
    })
}
