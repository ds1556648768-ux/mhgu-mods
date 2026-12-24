//! Scope a registered contact's cut/blunt coefficients to GU's hitzone and affinity calls.
use super::{Candidate, blade_hand, world_power};
use crate::weapon::{gu, party, read, set, style};
use mhgu_sdk::combat::{
    hit::Setting,
    melee::{DamageKind, HitzoneWeights, StrikeSource},
};

#[derive(Clone, Copy)]
pub(super) struct Contact {
    kind: DamageKind,
    weights: HitzoneWeights,
}

pub(super) unsafe fn select(
    entry: &style::Entry,
    hit: u32,
    source: StrikeSource,
    default_by_kind: bool,
    explicit: Setting<HitzoneWeights>,
) -> Option<Contact> {
    let kind = match unsafe { read::<u8>(hit, 64) } & 3 {
        1 => DamageKind::Impact,
        2 => DamageKind::Slash,
        _ => return None,
    };
    let weights = if let Setting::Set(pair) = explicit {
        pair
    } else if let Some(rule) = entry.hit.with(|b| b.hooks.weights) {
        rule(source, kind)
    } else if default_by_kind {
        match kind {
            DamageKind::Impact => HitzoneWeights { cut: 0, blunt: 100 },
            DamageKind::Slash => HitzoneWeights { cut: 100, blunt: 0 },
        }
    } else {
        // An unconfigured Attack keeps the native weapon's coefficients.
        return None;
    };
    Some(Contact { kind, weights })
}

unsafe fn lookup(actor: u32, hit: u32, target: u32) -> Option<Contact> {
    if actor == 0
        || hit == 0
        || unsafe {
            read::<u8>(hit, 16) != 0
                || read::<u32>(hit, 12) != actor
                || read::<u8>(hit, 48) & 0x21 != 0x20
        }
    {
        return None;
    }
    if let Some(c) = unsafe { Candidate::find(actor, hit, target) } {
        return c
            .recipient
            .entry
            .style
            .independent
            .then_some(c.record.weights)
            .flatten();
    }
    if blade_hand(actor, hit).is_some() {
        return None;
    }
    let member = party::find(actor)?;
    let entry = unsafe { super::contact_entry(member) }.filter(|e| e.style.independent)?;
    world_power(entry, actor, hit)?;
    unsafe { select(entry, hit, StrikeSource::World, true, Setting::Inherit) }
}

// HDP +12 supplies the part-break flags at hit +64. GU 178030, 1748A8 and
// 17885C also read the hunter's cut/blunt weights, shared by both hands.
// Scope them to this resolution, including hits that outlive their action.
pub(in crate::weapon::style) unsafe fn resolve<T>(
    actor: u32,
    hit: u32,
    target: u32,
    resolve: impl FnOnce() -> T,
) -> T {
    const WEIGHTS: u32 = 11120;
    let Some(Contact { kind, weights }) = (unsafe { lookup(actor, hit, target) }) else {
        return resolve();
    };
    unsafe {
        let previous = read::<[u8; 2]>(actor, WEIGHTS);
        // GU's setter includes the active 0x4000 status multiplier.
        gu!(
            0x29b12c,
            actor,
            u32::from(weights.cut),
            u32::from(weights.blunt)
        );
        let result = resolve();
        set(actor, WEIGHTS, previous);
        // On an immune part both weighted products are zero. GU breaks the
        // tie toward cut and clears the impact bit. Retain the submitted kind
        // for Weakness Exploit, the hit effect and the next monster.
        if matches!(kind, DamageKind::Impact) {
            let flags = read::<u8>(hit, 64);
            if flags & 3 == 0 {
                set(hit, 64, flags | DamageKind::Impact as u8);
            }
        }
        result
    }
}
