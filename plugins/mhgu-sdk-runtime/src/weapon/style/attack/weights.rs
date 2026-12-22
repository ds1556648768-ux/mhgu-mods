//! Scope a registered contact's cut/blunt coefficients to GU's hitzone and affinity calls.
use super::{blade_hand, recorded_blade, world_power};
use crate::weapon::{gu, party, read, set, style};
use core::sync::atomic::Ordering;
use mhgu_sdk::combat::melee::{self, DamageKind, HitzoneWeights, StrikeSource, StrikeWeights};

#[derive(Clone, Copy)]
pub(super) struct Contact {
    kind: DamageKind,
    weights: HitzoneWeights,
}

pub(super) fn install() {
    static API: melee::StrikeWeightsService = melee::StrikeWeightsService(bind);
    unsafe { melee::publish_strike_weights(&API) };
}

extern "C" fn bind(id: u32, rule: StrikeWeights) -> bool {
    let Some(entry) = style::registered_entry(id).filter(|entry| entry.style.independent) else {
        return false;
    };
    entry
        .strike_weights
        .store(rule as *mut (), Ordering::Release);
    true
}

pub(super) unsafe fn blade(
    style_id: u32,
    hit: u32,
    action: u8,
    default_by_kind: bool,
) -> Option<Contact> {
    let entry = style::registered_entry(style_id)?;
    unsafe { select(entry, hit, StrikeSource::Action(action), default_by_kind) }
}

unsafe fn select(
    entry: &style::Entry,
    hit: u32,
    source: StrikeSource,
    default_by_kind: bool,
) -> Option<Contact> {
    let kind = match unsafe { read::<u8>(hit, 64) } & 3 {
        1 => DamageKind::Impact,
        2 => DamageKind::Slash,
        _ => return None,
    };
    let rule = entry.strike_weights.load(Ordering::Acquire);
    let weights = if !rule.is_null() {
        let rule: StrikeWeights = unsafe { core::mem::transmute(rule) };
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

unsafe fn lookup(actor: u32, hit: u32) -> Option<Contact> {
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
    let member = party::find(actor)?;
    let entry = unsafe { super::contact_entry(member) }.filter(|e| e.style.independent)?;
    if let Some(hand) = blade_hand(actor, hit) {
        return unsafe { recorded_blade(actor, hit, hand) }
            .filter(|b| b.style == entry.style.id)
            .and_then(|b| b.weights);
    }
    world_power(entry, actor, hit)?;
    unsafe { select(entry, hit, StrikeSource::World, true) }
}

// HDP +12 supplies the part-break flags at hit +64. GU 178030, 1748A8 and
// 17885C also read the hunter's cut/blunt weights, shared by both hands.
// Scope them to this resolution, including hits that outlive their action.
pub(in crate::weapon::style) unsafe fn resolve<T>(
    actor: u32,
    hit: u32,
    resolve: impl FnOnce() -> T,
) -> T {
    const WEIGHTS: u32 = 11120;
    let Some(Contact { kind, weights }) = (unsafe { lookup(actor, hit) }) else {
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
