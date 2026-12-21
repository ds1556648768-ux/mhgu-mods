//! One-shot reservations for GU's quest factory (275A68, kind 0).
use super::{Plan, Role, SLOTS, Simulation, Slot, find, manager, member};
use crate::{
    gu::{gu, read, set},
    weapon::{decorations, inventory, quest_equipment, records, style},
};
use core::sync::atomic::{AtomicU32, Ordering};
use mhgu_sdk::{
    hunter::party::{Member, PLAYER_COUNT},
    sync::Shared,
    weapon::{WeaponKind, native},
};

#[derive(Clone, Copy)]
pub(super) struct Reservation {
    ticket: u32,
    manager: u32,
    source: u32,
    config: Simulation,
    staged: bool,
}

static NEXT: AtomicU32 = AtomicU32::new(1);
// 27697C destroys the actor, copies its base cEquip, then calls 275A68.
// The previous role is valid only for that synchronous, matching recreation.
#[derive(Clone, Copy)]
struct Recreation {
    manager: u32,
    source: u32,
    actor: u32,
    plan: Plan,
}

static RECREATING: Shared<Option<Recreation>> = Shared::new(None);

fn record(mgr: u32, index: u32) -> u32 {
    mgr + 1500 + 1376 * index
}

fn connected(index: u32) -> bool {
    unsafe {
        let network: u32 = read(forge::mem::text_addr(), 0x18843f0);
        network != 0 && gu!(0x22d8b4, network, index) != 0
    }
}

fn vacant(index: u32) -> Option<(u32, u32)> {
    let mgr = manager();
    if index >= PLAYER_COUNT as u32 || mgr == 0 {
        return None;
    }
    unsafe {
        let base = forge::mem::text_addr();
        let session: u32 = read(base, 0x188ca48);
        if session == 0 {
            return None;
        }
        let player = gu!(0x3f8398, session);
        if player >= PLAYER_COUNT as u32
            || player == index
            || read::<u32>(mgr, 28 + 4 * index) != 0
            || connected(index)
        {
            return None;
        }
        Some((mgr, record(mgr, index)))
    }
}

pub(super) extern "C" fn equipment(index: u32) -> u32 {
    ready(index, 0).unwrap_or(0)
}

fn ready(index: u32, previous: u32) -> Option<u32> {
    let (mgr, source) = vacant(index)?;
    // 27697C may copy the previous actor link back before the factory.
    // Accept that link only for the matching synchronous recreation.
    let owner = unsafe { read::<u32>(source, 1292) };
    (unsafe { gu!(0x276140, mgr, index) } == source && (owner == 0 || owner == previous))
        .then_some(source)
}

// Status and skill queries also pass a cEquip without its hunter.
pub(in crate::weapon) fn record_style(equipment: u32) -> Option<&'static style::Entry> {
    let mgr = manager();
    if mgr == 0 || equipment == 0 {
        return None;
    }
    let source = quest_equipment::source(equipment);
    let index = (source.checked_sub(mgr + 1500)? / 1376) as usize;
    let slot = SLOTS.with(|slots| slots.get(index).copied())?;
    if slot.manager != mgr
        || record(mgr, index as u32) != source
        || unsafe { read::<u32>(mgr, 28 + 4 * index as u32) } != slot.actor
    {
        return None;
    }
    slot.plan?.entry
}

// A simulation can own both the manager's native cEquip and a private
// expanded record. Neither may be advertised as the player's equipment.
pub(in crate::weapon) fn simulated_equipment(equipment: u32) -> bool {
    if equipment == 0 {
        return false;
    }
    let mgr = manager();
    if mgr == 0 {
        return false;
    }
    let source = quest_equipment::source(equipment);
    SLOTS.with(|slots| {
        slots.iter().enumerate().any(|(i, slot)| {
            slot.manager == mgr && slot.plan.is_some() && record(mgr, i as u32) == source
                || slot
                    .pending
                    .is_some_and(|p| p.manager == mgr && p.source == source)
        })
    })
}

fn plan(source: u32, config: Simulation, staged: bool) -> Option<Plan> {
    let kind = unsafe { read::<u8>(source, 1236) };
    if !native::is_supported_native_kind(WeaponKind::from_gu(kind)?)
        || unsafe { read::<u8>(source, 1241) } > 5
    {
        return None;
    }
    let weapon = if config.equipment == 0 {
        if config.upgrade != 0 || config.jewels != [0; 3] {
            return None;
        }
        // A template never inherits the human's save-side instance implicitly.
        if staged {
            None
        } else {
            unsafe { records::display(source) }
        }
    } else {
        let mut w = records::DisplayEquipment::registered(config.equipment, config.upgrade)?;
        if !decorations::fits(w, config.jewels) {
            return None;
        }
        w.jewels = config.jewels;
        Some(w)
    };
    let entry = if let Some(w) = weapon.filter(|w| w.definition.native.is_none()) {
        let entry = w.definition.entry?;
        if w.definition.kind.ranged
            || (config.style != 0 && entry.style.id != u32::from(config.style))
        {
            return None;
        }
        Some(entry)
    } else if config.style != 0 {
        let native = weapon
            .and_then(|w| w.definition.native)
            .map_or(kind, |n| n.kind);
        let entry = style::registered_entry(config.style.into())?;
        if entry.kind.is_some() || entry.style.weapon != u32::from(native) {
            return None;
        }
        Some(entry)
    } else {
        None
    };
    if entry.is_some_and(|e| !e.multi_actor.load(Ordering::Acquire)) {
        return None;
    }
    Some(Plan {
        weapon,
        entry,
        config,
        staged,
    })
}

fn reserve(index: u32, source: u32, config: Simulation, staged: bool) -> u32 {
    if source == 0
        || equipment(index) != source
        || plan(source, config, staged).is_none()
        || !super::input::install_once()
    {
        return 0;
    }
    let mgr = manager();
    SLOTS.with(|slots| {
        let slot = &mut slots[index as usize];
        if slot.pending.is_some_and(|p| p.manager == mgr) {
            return 0;
        }
        let ticket = loop {
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            if n != 0 {
                break n;
            }
        };
        slot.pending = Some(Reservation {
            ticket,
            manager: mgr,
            source,
            config,
            staged,
        });
        ticket
    })
}

pub(super) unsafe extern "C" fn prepare(index: u32, source: u32, config: &Simulation) -> u32 {
    reserve(index, source, *config, false)
}

// Mirror the quest cEquip copy in 27745C. Do not touch room data, player
// references, or GU's connected-member and participation flags.
pub(super) unsafe extern "C" fn prepare_from(
    index: u32,
    template: &Member,
    config: &Simulation,
) -> u32 {
    let Some((mgr, dest)) = vacant(index) else {
        return 0;
    };
    let mut live = Member::default();
    if !member(template.actor, &mut live)
        || live != *template
        || unsafe { gu!(0x26fddc, dest) != 0 || read::<u32>(dest, 1292) != 0 }
        || SLOTS.with(|s| s[index as usize].pending.is_some())
    {
        return 0;
    }
    unsafe {
        let source = quest_equipment::source(inventory::actor_equipment(template.actor));
        if source == 0 || source == dest || plan(source, *config, true).is_none() {
            return 0;
        }
        gu!(0x26e600, dest, source);
        records::remember(dest, None);
        gu!(0x26fd98, dest);
        gu!(0x26e580, dest, 3);
        gu!(0x26fde8, dest, 1);
        set(dest, 1286, 0u16);
        let profiles: u32 = read(forge::mem::text_addr(), 0x1896c20);
        if profiles != 0 {
            let profile = gu!(0x4d31d0, profiles, index);
            gu!(0x26fdb8, dest, profile, 1);
        }
    }
    let ticket = reserve(index, dest, *config, true);
    if ticket == 0 {
        unstage(mgr, index, 0);
    }
    ticket
}

fn unstage(mgr: u32, index: u32, owner: u32) {
    if mgr == 0 || mgr != manager() {
        return;
    }
    unsafe {
        let live: u32 = read(mgr, 28 + 4 * index);
        if live != 0 && live != owner {
            return;
        }
        // A newly connected peer may have taken over before GU materializes
        // its actor in the roster. Never clear that peer's ready flag or link.
        let source = record(mgr, index);
        let linked: u32 = read(source, 1292);
        if (linked != 0 && linked != owner) || connected(index) {
            return;
        }
        records::remember(source, None);
        gu!(0x26fd98, source);
        gu!(0x26fde8, source, 0);
    }
}

pub(in crate::weapon) fn failed(mgr: u32, index: u32, plan: Plan) {
    if plan.staged {
        unstage(mgr, index, 0);
    }
}

pub(super) fn release(index: usize, slot: Slot) {
    if slot.plan.is_some_and(|p| p.staged) {
        unstage(slot.manager, index as u32, slot.actor);
    } else if let Some(request) = slot.pending.filter(|p| p.staged) {
        unstage(request.manager, index as u32, 0);
    }
}

pub(super) extern "C" fn cancel(ticket: u32) -> bool {
    let removed = SLOTS.with(|slots| {
        slots
            .iter_mut()
            .enumerate()
            .find_map(|(i, s)| Some((i, s.pending.take_if(|p| p.ticket == ticket)?)))
    });
    let Some((i, request)) = removed else {
        return false;
    };
    if request.staged {
        unstage(request.manager, i as u32, 0);
    }
    true
}

pub(in crate::weapon) fn discard(index: usize) {
    if let Some(request) = SLOTS.with(|s| s.get(index)?.pending) {
        cancel(request.ticket);
    }
}

pub(super) unsafe extern "C" fn spawn(ticket: u32, out: &mut Member) -> bool {
    let pending = SLOTS.with(|slots| {
        slots
            .iter()
            .enumerate()
            .find_map(|(i, s)| Some((i as u32, s.pending.filter(|p| p.ticket == ticket)?)))
    });
    let Some((index, request)) = pending else {
        return false;
    };
    if request.manager != manager()
        || equipment(index) != request.source
        || plan(request.source, request.config, request.staged).is_none()
    {
        cancel(ticket);
        return false;
    }
    // 274CF0's kind-zero branch, checking allocation before the virtual call.
    let actor = unsafe { gu!(0x275a68, request.manager, index, 0, request.source) };
    if actor == 0 || !super::simulated(actor) {
        cancel(ticket);
        return false;
    }
    unsafe {
        let initialise: unsafe extern "C" fn(u32, u32) =
            core::mem::transmute(read::<u32>(read(actor, 0), 596));
        initialise(actor, 0);
    }
    member(actor, out) && out.role == Role::Simulated
}

pub(in crate::weapon) fn recreate(
    mgr: u32,
    actor: u32,
    source: u32,
    call: impl FnOnce() -> u32,
) -> u32 {
    let Some(key) = find(actor).filter(|key| {
        key.role == Role::Simulated
            && mgr == manager()
            && source == record(mgr, u32::from(key.slot))
    }) else {
        return call();
    };
    let Some(plan) = SLOTS.with(|s| s[key.index()].plan) else {
        return call();
    };
    let reservation = Recreation {
        manager: mgr,
        source,
        actor,
        plan,
    };
    let previous = RECREATING.with(|pending| pending.replace(reservation));
    let result = call();
    RECREATING.with(|pending| *pending = previous);
    result
}

// Consume before entering GU, even on failure. Reject a reservation that
// was superseded by a real peer, a different manager, or a different record.
pub(in crate::weapon) fn consume(mgr: u32, index: u32, source: u32) -> Option<Plan> {
    if let Some(request) = SLOTS.with(|s| s.get_mut(index as usize)?.pending.take()) {
        if request.manager != mgr
            || mgr != manager()
            || request.source != source
            || equipment(index) != source
        {
            return None;
        }
        return plan(source, request.config, request.staged);
    }
    let old = RECREATING.with(|r| r.take_if(|p| p.manager == mgr && p.source == source))?;
    if mgr != manager() || ready(index, old.actor) != Some(source) {
        return None;
    }
    plan(source, old.plan.config, old.plan.staged)
}
