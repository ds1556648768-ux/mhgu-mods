//! Species data in CommonLarge action packets and one-shot entrance updates.
use super::{ENTRY_DELAY, Entry, Landing, Opening, Turn, source_macro, with_tracking};
use crate::{
    lightning::{self, Charge},
    port,
};
use mhgu_sdk::{
    geometry::Angle,
    monster::{
        ActionId,
        context::MonsterContext,
        network::{self, Codec, Words},
    },
};

// The low byte is the source macro. Remaining bits are action-specific.
const LANDING: u32 = 1 << 8;
const PHASE: u32 = 1 << 9;
const NO_LANDING: u32 = 1 << 10;

pub(crate) static CODEC: Codec = Codec {
    pack,
    unpack,
    snapshot: Some(receive_entry),
};

// GU sends the action, but not the EMC leaf that chose it. Latch the
// phase turn on both peers before the target can move across a sector.
extern "C" fn pack(ctx: &MonsterContext<'_>, action: ActionId, out: &mut Words) {
    out[0] = u32::from(source_macro(ctx).unwrap_or(255));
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
            // the waiting point. Keep the original trigger and heading.
            out[0] |= LANDING | u32::from(ctx.yaw()) << 16;
            out[1..].copy_from_slice(&ctx.simulation_position().map(f32::to_bits));
        }
        Some(182) => {
            // CB330 captures the pre-teleport pose. Resolve once here and
            // consume the same destination on the controller and its peers.
            if let Some(jump) = with_tracking(ctx, |s| s.aimed_jump).flatten() {
                if let Landing::Point(point, yaw) = jump.resolve(ctx, source_macro(ctx)) {
                    out[0] |= LANDING | u32::from(yaw) << 16;
                    out[1..].copy_from_slice(&point.map(f32::to_bits));
                } else {
                    out[0] |= NO_LANDING;
                }
            }
        }
        _ => {}
    }
    unpack(ctx, action, out);
}

extern "C" fn unpack(ctx: &MonsterContext<'_>, action: ActionId, words: &Words) {
    with_tracking(ctx, |s| s.pending = Some((action, *words)));
}

pub(crate) fn enter(ctx: &mut MonsterContext<'_>, action: ActionId) {
    let select = port::motion(action).is_some_and(|m| m.0 == 177);
    let charge = with_tracking(ctx, |s| {
        let data = s
            .pending
            .take()
            .filter(|(id, _)| *id == action)
            .map(|(_, words)| words);
        s.pass = data.map_or_else(|| source_macro(ctx), |words| Some(words[0] as u8));
        s.landing = match data {
            Some([bits, x, y, z]) if bits & LANDING != 0 => {
                let point = [x, y, z].map(f32::from_bits);
                if point.iter().all(|v| v.is_finite()) {
                    Landing::Point(point, (bits >> 16) as u16)
                } else {
                    Landing::Miss
                }
            }
            Some([bits, ..]) if bits & NO_LANDING != 0 => Landing::Miss,
            _ => Landing::Local,
        };
        s.phase_turn = None;
        if select {
            s.phase_turn = match data {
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

extern "C" fn receive_entry(ctx: &MonsterContext<'_>, words: &Words) {
    let [bits, x, y, z] = *words;
    let point = [x, y, z].map(f32::from_bits);
    let remaining = f32::from(bits as u8) / 4.;
    if bits & 0xfc00 != ENTRY_TAG || remaining > ENTRY_DELAY || !point.iter().all(|v| v.is_finite())
    {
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
            if s.pending_entry.is_none_or(|old| remaining < old.remaining) {
                s.pending_entry = Some(entry);
            }
        }
        Opening::Delay(current) => current.remaining = current.remaining.min(remaining),
        _ => {}
    });
}
