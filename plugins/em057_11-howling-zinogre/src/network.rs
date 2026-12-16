//! Species data in CommonLarge action packets and one-shot entrance updates.
use crate::{
    lightning::{self, with_tracking},
    port,
    turn::{ENTRY_DELAY, Opening, Turn, lunge},
};
use mhgu_sdk::{
    geometry::Angle,
    monster::{
        ActionId,
        context::MonsterContext,
        network::{self, ActionSequence, CheckedCodec, Words},
    },
};

// The HP gates persist across areas. The selected turn, landing and
// entrance data belong to the current action or the current map.
#[derive(Clone, Copy, Default)]
pub(super) struct Charge {
    pub flags: u8,
    pub special: bool,
    pub perform: bool,
}

#[derive(Clone, Copy, Default)]
pub(super) enum Landing {
    #[default]
    Local,
    Miss,
    Point([f32; 3]),
}

#[derive(Clone, Copy)]
pub(super) struct Entry {
    pub point: [f32; 3],
    pub yaw: u16,
    pub hunter: u8,
    pub remaining: f32,
}

#[derive(Default)]
pub(super) struct Synced {
    pub charge: Charge,
    pub pass: Option<u8>,
    pub phase_turn: Option<Turn>,
    pub landing: Landing,
    pub opening_target: Option<[f32; 3]>,
}

impl Synced {
    pub fn next_area(&self) -> Self {
        Self {
            charge: self.charge,
            ..Self::default()
        }
    }
}

#[derive(Default)]
pub(super) struct Stream {
    pub pending_entry: Option<Entry>,
    pending: Option<(ActionId, Words)>,
    sequence: ActionSequence,
}

impl Stream {
    pub fn next_area(&mut self) -> Self {
        Self {
            sequence: core::mem::take(&mut self.sequence),
            ..Self::default()
        }
    }
}

fn source_macro(ctx: &MonsterContext<'_>) -> Option<u8> {
    (ctx.emc_table() == 1)
        .then(|| {
            port::SOURCE_MACROS
                .get(usize::from(ctx.emc_state()))
                .copied()
        })
        .flatten()
}

// Macro, phase/landing flags, then the action serial. CC154 restores yaw.
const LANDING: u32 = 1 << 8;
const PHASE: u32 = 1 << 9;
const NO_LANDING: u32 = 1 << 10;

pub(super) static CODEC: CheckedCodec = CheckedCodec {
    pack,
    unpack,
    snapshot: Some(receive_entry),
};

// GU sends the action, but not the EMC leaf that chose it. Latch the
// phase turn on both peers before the target can move across a sector.
extern "C" fn pack(ctx: &MonsterContext<'_>, action: ActionId, out: &mut Words) {
    let pass = source_macro(ctx);
    out[0] = u32::from(pass.unwrap_or(255));
    let clip = port::motion(action).map(|m| m.0);
    // A new peer may first see a non-charge action after a threshold
    // crossing. Send the accepted gates and the separate 314 latch there too.
    if let Some(charge) = lightning::preview_charge(ctx, clip == Some(177)) {
        out[0] |= PHASE
            | u32::from(charge.flags) << 11
            | u32::from(charge.special) << 14
            | u32::from(charge.perform) << 15;
    }
    match clip {
        Some(177) => {
            if let Some(target) = ctx.target_yaw() {
                out[1] = 1;
                out[2] = u32::from(ctx.yaw());
                out[3] = u32::from(target.units());
            }
        }
        Some(182) if port::source_action(action) == Some((0, 18)) => {
            // The initial position packet can be overtaken by the move to
            // the waiting point. Keep the original trigger.
            out[0] |= LANDING;
            out[1..].copy_from_slice(&ctx.simulation_position().map(f32::to_bits));
        }
        Some(182) => {
            // CB330 captures the pre-teleport pose. Resolve once here and
            // consume the same destination on the controller and its peers.
            if let Some(jump) = with_tracking(ctx, |s| s.aimed_jump).flatten() {
                if let Landing::Point(point) = jump.resolve(ctx, pass) {
                    out[0] |= LANDING;
                    out[1..].copy_from_slice(&point.map(f32::to_bits));
                } else {
                    out[0] |= NO_LANDING;
                }
            }
        }
        _ => {}
    }
    with_tracking(ctx, |s| {
        out[0] |= u32::from(s.stream.sequence.issue()) << 16;
        s.stream.pending = Some((action, *out));
    });
}

extern "C" fn unpack(ctx: &MonsterContext<'_>, action: ActionId, words: &Words) -> bool {
    let [bits, x, y, z] = *words;
    if bits & LANDING != 0
        && (bits & NO_LANDING != 0
            || ![x, y, z]
                .map(f32::from_bits)
                .into_iter()
                .all(f32::is_finite))
    {
        return false;
    }
    with_tracking(ctx, |s| {
        if !s.stream.sequence.accept(ctx, (bits >> 16) as u16) {
            return false;
        }
        s.stream.pending = Some((action, *words));
        true
    })
    .unwrap_or(false)
}

pub(crate) fn enter(ctx: &mut MonsterContext<'_>, action: ActionId) {
    let select = port::motion(action).is_some_and(|m| m.0 == 177);
    let charge = with_tracking(ctx, |s| {
        s.finished = false;
        let data = s
            .stream
            .pending
            .take()
            .filter(|(id, _)| *id == action)
            .map(|(_, words)| words);
        s.synced.pass = data.map_or_else(|| source_macro(ctx), |words| Some(words[0] as u8));
        s.synced.landing = match data {
            Some([bits, x, y, z]) if bits & LANDING != 0 => {
                Landing::Point([x, y, z].map(f32::from_bits))
            }
            Some([bits, ..]) if bits & NO_LANDING != 0 => Landing::Miss,
            _ => Landing::Local,
        };
        s.synced.phase_turn = None;
        if select {
            s.synced.phase_turn = match data {
                Some([_, 1, start, target]) => {
                    Turn::new(start as u16, Angle::from_units(target as u16))
                }
                Some(_) => None,
                None => ctx
                    .target_yaw()
                    .and_then(|target| Turn::new(ctx.yaw(), target)),
            };
        }
        data.and_then(|[bits, ..]| {
            (bits & PHASE != 0).then_some(Charge {
                flags: (bits >> 11) as u8 & 7,
                special: bits & (1 << 14) != 0,
                perform: select && bits & (1 << 15) != 0,
            })
        })
    })
    .flatten();
    lightning::enter_charge(ctx, select, charge);
}

// Top half is the heading. The low 10 bits hold hunter slot and remaining
// time in quarter frames. Only the controller publishes these snapshots.
const ENTRY_TAG: u32 = 0xd800;
const TARGET_TAG: u32 = 0xdc00;
const _: () = assert!(ENTRY_DELAY * 4. <= 255.);

impl Entry {
    pub(super) fn publish(self, ctx: &MonsterContext<'_>) {
        let [x, y, z] = self.point.map(f32::to_bits);
        let bits = ENTRY_TAG
            | u32::from(self.yaw) << 16
            | u32::from(self.hunter) << 8
            | (self.remaining * 4.) as u32;
        network::send(ctx, &[bits, x, y, z]);
    }
}

pub(super) fn publish_target(ctx: &MonsterContext<'_>, target: [f32; 3]) {
    let [x, y, z] = target.map(f32::to_bits);
    network::send(ctx, &[TARGET_TAG, x, y, z]);
}

extern "C" fn receive_entry(ctx: &MonsterContext<'_>, words: &Words) {
    let [bits, x, y, z] = *words;
    let point = [x, y, z].map(f32::from_bits);
    if !point.into_iter().all(f32::is_finite) {
        return;
    }
    if bits == TARGET_TAG {
        // A takeoff point alone cannot start the encounter. Refresh a
        // delayed aim from its launch origin without replaying any markers.
        with_tracking(ctx, |s| {
            if s.synced.opening_target.is_none() {
                s.synced.opening_target = Some(point);
                if let Opening::Attack(entry) = s.opening {
                    s.lunge = Some(lunge(entry.point, point));
                }
            }
        });
        return;
    }
    let remaining = f32::from(bits as u8) / 4.;
    if bits & 0xfc00 != ENTRY_TAG || remaining > ENTRY_DELAY {
        return;
    }
    let entry = Entry {
        point,
        yaw: (bits >> 16) as u16,
        hunter: (bits >> 8) as u8 & 3,
        remaining,
    };
    // This is a one-shot transition per spawn. A duplicate or older
    // countdown must never restart the trail or rewind the pounce.
    with_tracking(ctx, |s| match &mut s.opening {
        Opening::New | Opening::Waiting { .. } => {
            if s.stream
                .pending_entry
                .is_none_or(|old| remaining < old.remaining)
            {
                s.stream.pending_entry = Some(entry);
            }
        }
        Opening::Delay(current) => current.remaining = current.remaining.min(remaining),
        _ => {}
    });
}
