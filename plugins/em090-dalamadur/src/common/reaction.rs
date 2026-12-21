//! The encounter, not an individual actor, owns the reaction selected
//! by MH4U 948B9C. GU still applies its action rules and DTT thresholds.
use super::encounter;
use mhgu_sdk::monster::{
    ActionId,
    behavior::{BehaviorExt, Completion},
    context::MonsterContext,
    hit::{CombatHooks, Reaction},
};

pub(super) static COMBAT: CombatHooks = CombatHooks {
    shared_hit: true,
    allow_secondary: Some(secondary),
    break_flinch: Some(flinch),
    allow_death: Some(death),
    painted: Some(painted),
    before_ailments: Some(transfer),
    reaction: Some(dispatch),
};

pub(super) static BEHAVIOR: BehaviorExt = BehaviorExt {
    complete: Some(complete),
    before_look: Some(super::motion::track_neck),
    map_joint: Some(map_joint),
};

fn front(ctx: &MonsterContext<'_>) -> bool {
    ctx.kind() == crate::pair(ctx).assets.body
}

// 76C700 and 89FAB8 share the same end slot. Only stance zero
// delegates to the ordinary GU completion path.
extern "C" fn complete(ctx: &MonsterContext<'_>) -> Completion {
    match crate::pair(ctx).encounter.with(|e| e.synced.stance) {
        stance @ (1 | 2) => Completion::Resume(ActionId::new(1, stance)),
        _ => Completion::Native,
    }
}

extern "C" fn map_joint(ctx: &MonsterContext<'_>) -> u16 {
    if front(ctx) { 107 } else { 154 }
}

extern "C" fn painted(ctx: &mut MonsterContext<'_>) {
    let pair = crate::pair(ctx);
    let other = pair.encounter.with(|e| {
        if front(ctx) {
            e.tail_actor
        } else {
            e.body_actor
        }
    });
    if other != 0
        && other != ctx.actor_address()
        && let Some(mut partner) = unsafe { MonsterContext::from_raw(other) }
    {
        partner.apply_paint();
    }
}

extern "C" fn death(ctx: &MonsterContext<'_>) -> bool {
    crate::pair(ctx)
        .encounter
        .with(|e| e.lethal_permitted(!front(ctx)))
}

extern "C" fn secondary(ctx: &MonsterContext<'_>, _: u8) -> bool {
    !matches!(ctx.current_action().group, 10 | 11)
}

extern "C" fn flinch(ctx: &MonsterContext<'_>, part: u8) -> bool {
    // 77503C / 8A2E80 read the owning half even when GU asks the other.
    let actor = crate::pair(ctx).encounter.with(|e| {
        if part == 7 {
            e.tail_actor
        } else {
            e.body_actor
        }
    });
    if actor == 0 || part > 7 {
        return false;
    }
    let Some(owner) = (unsafe { MonsterContext::from_raw(actor) }) else {
        return false;
    };
    matches!(
        (part, owner.part_break_state(part)),
        (0, 1 | 4) | (1 | 2, 3) | (3 | 4, 1 | 2) | (7, 1)
    )
}

const KINDS: [u16; 7] = [0, 1, 3, 14, 31, 45, 46];
const EMPTY: Reaction = Reaction {
    kind: 0,
    part: 0,
    secondary: 255,
};

#[derive(Clone, Copy)]
pub(super) struct Reactions {
    /// Damage passes already seen in this pair's current update.
    visited: u8,
    next: Reaction,
    current: Reaction,
    incoming: [Reaction; 2],
    pub sent: [u16; 2],
    received: [u16; 2],
    pub mount_queue: u16,
    pub meter: u16,
    pub restore_meter: bool,
}

impl Reactions {
    pub const EMPTY: Self = Self {
        visited: 0,
        next: EMPTY,
        current: EMPTY,
        incoming: [EMPTY; 2],
        sent: [0; 2],
        received: [0; 2],
        mount_queue: 0,
        meter: 0,
        restore_meter: false,
    };

    /// Three-bit kind, three-bit part and rolling event number. Repeat
    /// snapshots carry the last event so a lost first packet is recoverable.
    pub fn receive(&mut self, source: usize, word: u16, partner_local: bool) {
        if word == self.received[source] {
            return;
        }
        self.received[source] = word;
        if partner_local
            && let Some(&kind) = KINDS.get(usize::from(word & 7))
            && kind != 0
        {
            let part = ((word >> 3) & 7) as u8;
            self.incoming[1 - source] = Reaction {
                kind,
                part,
                secondary: part,
            };
        }
    }

    pub fn reset_tail_stream(&mut self) {
        self.received[1] = 0;
        self.incoming[0] = EMPTY;
    }

    fn advance(&mut self, side: usize, raw: Reaction) -> (Reaction, bool) {
        // 68AA80 posts +812/+814. Both dispatchers consume +816/+818
        // on the next pass. Do not give the later actor a one-tick lead.
        let bit = 1 << side;
        if self.visited & bit != 0 || self.visited == 3 {
            self.current = core::mem::replace(&mut self.next, EMPTY);
            self.visited = 0;
        }
        self.visited |= bit;
        let incoming = core::mem::replace(&mut self.incoming[side], EMPTY);
        if incoming.kind != 0 {
            return (incoming, false);
        }
        if self.current.kind != 0 {
            return (self.current, false);
        }
        let Some(index) = KINDS.iter().position(|&k| k == raw.kind && k != 0) else {
            return (EMPTY, false);
        };
        let part = if raw.kind == 14 {
            raw.secondary
        } else {
            raw.part
        };
        self.next = Reaction {
            kind: raw.kind,
            part,
            secondary: part,
        };
        let epoch = (self.sent[side].wrapping_add(64)) & 0x1c0;
        self.sent[side] = epoch | u16::from(part & 7) << 3 | index as u16;
        (EMPTY, true)
    }
}

// 92712C: the rear submits its dose once. GU's 9A34C consumes the
// combined dose at the front, using that actor's quest-scaled threshold.
extern "C" fn transfer(ctx: &mut MonsterContext<'_>) {
    let pair = crate::pair(ctx);
    if front(ctx) {
        pair.encounter.with(|e| {
            let r = &mut e.reactions;
            if core::mem::take(&mut r.restore_meter) {
                ctx.restore_mount_buildup(r.meter);
            }
            ctx.queue_mount_buildup(core::mem::take(&mut r.mount_queue));
        });
    } else {
        let amount = ctx.take_mount_buildup();
        if amount == 0 {
            return;
        }
        let local = encounter::body_is_locally_owned(pair);
        let controller = ctx.network_controller();
        pair.encounter.with(|e| {
            e.note_tail_ownership(true, controller);
            if local {
                e.reactions.mount_queue = e.reactions.mount_queue.saturating_add(amount);
            } else {
                e.synced.local_tail_mount = e.synced.local_tail_mount.wrapping_add(amount);
                e.stream.tail_dirty = true;
            }
        });
    }
}

extern "C" fn dispatch(ctx: &mut MonsterContext<'_>, raw: Reaction) -> Reaction {
    let pair = crate::pair(ctx);
    let body = front(ctx);
    pair.encounter.with(|e| {
        // Clear the independent GU rage request after BCC04. Only the
        // shared threshold may change the actor's native enrage state.
        ctx.set_pending_rage(if body { e.rage_buildup } else { 0 });
        if body {
            e.reactions.meter = ctx.mount_buildup();
        }
        if e.synced.death_triggered || matches!(ctx.current_action().group, 11 | 12) {
            return if raw.kind == 1 { raw } else { EMPTY };
        }
        if raw.kind == 1 && !e.lethal_permitted(!body) {
            return EMPTY;
        }
        let (reaction, posted) = e.reactions.advance(usize::from(!body), raw);
        if posted {
            if body {
                e.stream.body_dirty = true;
            } else {
                e.stream.tail_dirty = true;
            }
        }
        reaction
    })
}
