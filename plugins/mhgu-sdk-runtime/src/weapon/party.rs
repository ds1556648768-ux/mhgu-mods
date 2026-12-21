//! One owner for each GU quest slot. The manager remains authoritative for
//! membership and the player's identity. Only an explicit reservation can
//! create a simulated member. No weapon or player preference lives here.
use super::{gu, inventory, local_hunter, profile, read, records, style};
use core::sync::atomic::Ordering;
use mhgu_sdk::{
    hunter::{
        self,
        party::{self, Loadout, Member, PLAYER_COUNT, Role, Roster, Simulation},
    },
    sync::Shared,
};

mod binding;
mod input;
use binding::{Reservation, cancel, equipment, prepare, prepare_from, spawn};
pub(super) use binding::{consume, discard, failed, record_style, recreate, simulated_equipment};

#[derive(Clone, Copy)]
pub(super) struct Plan {
    pub weapon: Option<records::DisplayEquipment>,
    pub entry: Option<&'static style::Entry>,
    pub config: Simulation,
    staged: bool,
}

#[derive(Clone, Copy, Default)]
struct Slot {
    manager: u32,
    actor: u32,
    generation: u32,
    pending: Option<Reservation>,
    plan: Option<Plan>,
    quest_class: u32,
    polling: bool,
    aim: Option<[f32; 3]>,
}

impl Slot {
    const EMPTY: Self = Self {
        manager: 0,
        actor: 0,
        generation: 0,
        pending: None,
        plan: None,
        quest_class: 0,
        polling: false,
        aim: None,
    };

    fn replace(&mut self, manager: u32, actor: u32, plan: Option<Plan>) {
        *self = Self {
            manager,
            actor,
            plan,
            generation: self.generation.wrapping_add(1),
            ..Self::EMPTY
        };
    }

    // A query must not retire an actor. GU may expose a temporary roster
    // during packet playback. Only factory, manager and teardown hooks own
    // the generation, while readers always check the current address.
    fn key(&self, manager: u32, index: usize, actor: u32, player: u32) -> Member {
        let role = if actor != 0 && actor == player {
            Role::Player
        } else if actor != 0
            && self.manager == manager
            && self.actor == actor
            && self.plan.is_some()
        {
            Role::Simulated
        } else {
            Role::Remote
        };
        Member {
            slot: index as u8,
            actor,
            generation: self.generation,
            role,
        }
    }
}

static SLOTS: Shared<[Slot; PLAYER_COUNT]> = Shared::new([Slot::EMPTY; PLAYER_COUNT]);

fn manager() -> u32 {
    unsafe { read(forge::mem::text_addr(), 0x1885b58) }
}

fn actors(manager: u32) -> [u32; PLAYER_COUNT] {
    if manager == 0 {
        return [0; PLAYER_COUNT];
    }
    unsafe { read(manager, 28) }
}

extern "C" fn snapshot(roster: &mut Roster) {
    let mgr = manager();
    let actors = actors(mgr);
    let player = unsafe { local_hunter() };
    roster.player = player;
    roster.slots =
        SLOTS.with(|slots| core::array::from_fn(|i| slots[i].key(mgr, i, actors[i], player)));
}

// Do not dereference actor here. Combat hooks can receive other object types.
pub(super) fn find(actor: u32) -> Option<Member> {
    if actor == 0 {
        return None;
    }
    let mgr = manager();
    let index = actors(mgr).iter().position(|&p| p == actor)?;
    let player = unsafe { local_hunter() };
    Some(SLOTS.with(|s| s[index].key(mgr, index, actor, player)))
}

pub(super) fn controlled(actor: u32) -> Option<Member> {
    find(actor).filter(|m| m.role.controlled())
}

pub(super) fn simulated(actor: u32) -> bool {
    find(actor).is_some_and(|m| m.role == Role::Simulated)
}

pub(super) fn simulated_slot(index: usize) -> bool {
    actors(manager()).get(index).is_some_and(|&a| simulated(a))
}

pub(super) fn simulated_entry(actor: u32) -> Option<Option<&'static style::Entry>> {
    let key = find(actor).filter(|m| m.role == Role::Simulated)?;
    SLOTS.with(|slots| slots[key.index()].plan.map(|p| p.entry))
}

extern "C" fn member(actor: u32, out: &mut Member) -> bool {
    let Some(m) = find(actor) else { return false };
    // A vtable can change when GU turns a lobby actor into a quest actor.
    // Cache successful DTI walks only for this slot incarnation and class.
    let class = unsafe { read::<u32>(actor, 0) };
    if class == 0 {
        return false;
    }
    let mgr = manager();
    let known = SLOTS.with(|slots| {
        let s = &slots[m.index()];
        s.manager == mgr && s.actor == actor && s.quest_class == class
    });
    if !known {
        if !unsafe { hunter::is_quest(actor) } {
            return false;
        }
        SLOTS.with(|slots| {
            let slot = &mut slots[m.index()];
            if slot.manager == mgr && slot.actor == actor && slot.generation == m.generation {
                slot.quest_class = class;
            }
        });
    }
    *out = m;
    true
}

extern "C" fn aim(key: &Member, out: &mut [f32; 3]) -> bool {
    if key.role != Role::Simulated || find(key.actor) != Some(*key) {
        return false;
    }
    let Some(target) = SLOTS.with(|slots| slots[key.index()].aim) else {
        return false;
    };
    *out = target;
    true
}

extern "C" fn active_style(key: &Member) -> u32 {
    if find(key.actor) != Some(*key) {
        return 0;
    }
    let entry = unsafe { style::member_entry(*key) };
    entry.map_or(0, |e| e.style.id)
}

extern "C" fn loadout(key: &Member, out: &mut Loadout) -> bool {
    if find(key.actor) != Some(*key) || !unsafe { hunter::is_quest(key.actor) } {
        return false;
    }
    unsafe {
        let equipment = inventory::actor_equipment(key.actor);
        if equipment == 0 {
            return false;
        }
        let display = records::display(equipment).or_else(|| {
            (key.role == Role::Remote)
                .then(|| profile::peer_display_in_slot(key.index(), equipment))
                .flatten()
        });
        let entry = if key.role == Role::Remote {
            profile::peer_style(key.index(), equipment).flatten()
        } else {
            style::actor_entry(key.actor)
        };
        out.style = entry.map_or_else(
            || u16::from(read::<u8>(equipment, 1241)),
            |e| e.style.id as u16,
        );
        if let Some(w) = display {
            out.weapon = w.definition.equipment.weapon.get();
            out.equipment = w.definition.equipment.id.get();
            out.upgrade = w.upgrade;
        } else {
            out.weapon = u16::from(read::<u8>(equipment, 1236));
            out.equipment = read(equipment, 30);
            out.upgrade = gu!(0xdb028, equipment + 24).saturating_sub(1) as u16;
        }
    }
    true
}

pub(super) fn attach(manager: u32, index: usize, actor: u32, plan: Option<Plan>) {
    SLOTS.with(|slots| slots[index].replace(manager, actor, plan));
}

pub(super) fn retire(actor: u32) {
    if actor == 0 {
        return;
    }
    let retired = SLOTS.with(|slots| {
        let index = slots.iter().position(|s| s.actor == actor)?;
        let slot = slots[index];
        slots[index].replace(0, 0, None);
        Some((index, slot))
    });
    if let Some((index, slot)) = retired {
        binding::release(index, slot);
    }
}

pub(super) fn clear(index: Option<usize>) {
    if let Some(i) = index {
        let previous = SLOTS.with(|slots| {
            let slot = slots.get_mut(i)?;
            let old = *slot;
            slot.replace(0, 0, None);
            Some(old)
        });
        if let Some(old) = previous {
            binding::release(i, old);
        }
    } else {
        // The manager constructor initializes fresh cEquip records itself.
        SLOTS.with(|slots| {
            for slot in slots {
                slot.replace(0, 0, None);
            }
        });
    }
}

unsafe extern "C" fn enable_style(id: u32) -> bool {
    let Some(entry) = style::registered_entry(id) else {
        return false;
    };
    entry.multi_actor.store(true, Ordering::Release);
    true
}

pub(super) fn install() {
    static API: party::Service = party::Service {
        snapshot,
        member,
        loadout,
        equipment,
        prepare,
        cancel,
        enable_style,
        aim,
        style: active_style,
        prepare_from,
        spawn,
    };
    unsafe { party::publish(&API) };
}
