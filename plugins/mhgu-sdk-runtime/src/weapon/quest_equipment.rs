//! GU equipment owned by an expanded quest hunter.
use super::{gu, profile, read, records, resource, set};
use alloc::{boxed::Box, collections::BTreeMap};
use core::cell::UnsafeCell;
use mhgu_sdk::sync::Shared;

struct Equipment(Box<UnsafeCell<[u32; 344]>>);

impl Equipment {
    fn address(&self) -> u32 {
        self.0.get() as u32
    }

    unsafe fn new(source: u32, weapon: records::DisplayEquipment) -> Self {
        let equipment = Self(Box::new(UnsafeCell::new([0; 344])));
        let dest = equipment.address();
        unsafe {
            gu!(0x26e354, dest);
            gu!(0x26e600, dest, source);
            // The native copy inherits the source's actor back-reference.
            set(dest, 1292, 0u32);
            gu!(0xdaba4, dest + 24);
            set(dest, 28, 7u16); // Great Sword record category, row 0.
            set(dest, 34, weapon.jewels);
            gu!(0xe1018, dest + 4, 0, 0xffff); // This record has no box index.
            set(dest, 1236, 0u8); // Great Sword cPlayer category.
            set(dest, 1241, 0u8); // Guild.
            records::remember(dest, Some(weapon));
            gu!(0x26e580, dest, 1);
            gu!(0x26fc24, dest);
        }
        equipment
    }
}

impl Drop for Equipment {
    fn drop(&mut self) {
        records::remember(self.address(), None);
        unsafe { gu!(0x26e50c, self.address()) };
    }
}

struct Creation {
    actor_slot: u32,
    equipment: Equipment,
}

// 275A68 synchronously registers the new hunter in the manager before
// 26FD90 binds cEquip. Construction and destruction both run on GU's thread.
static CREATING: Shared<Option<Creation>> = Shared::new(None);
static OWNED: Shared<BTreeMap<u32, (u32, Equipment)>> = Shared::new(BTreeMap::new());

pub(super) fn source(equipment: u32) -> u32 {
    OWNED.with(|owned| {
        owned
            .get(&equipment)
            .map_or(equipment, |(source, _)| *source)
    })
}

// 632EE8 opens the status panel with the original cEquip. Quest buffs
// update the hunter's private copy. Resolve it on every redraw so the UI
// never retains a pointer past hunter destruction.
#[forge::hook(offset = 0x62eb04)]
unsafe fn status_stats(panel: u32, equipment: u32) -> u32 {
    let current = OWNED.with(|owned| {
        owned.iter().find_map(|(&quest, &(source, _))| {
            (source == equipment && equipment != 0).then_some(quest)
        })
    });
    original!(panel, current.unwrap_or(equipment))
}

#[forge::hook(offset = 0x26e600)]
unsafe fn copy_equipment(dest: u32, equipment: u32) -> u32 {
    // For example, 2776F4 copies back the human loadout before switching to
    // Prowler. Reproduce GU's copy of the original record to itself.
    let equipment = if source(equipment) == dest {
        dest
    } else {
        equipment
    };
    original!(dest, equipment)
}

#[forge::hook(offset = 0x27697c)]
unsafe fn recreate_hunter(manager: u32, actor: u32, equipment: u32) -> u32 {
    // GU destroys the actor before reading the incoming equipment again.
    original!(manager, actor, source(equipment))
}

#[forge::hook(offset = 0x275a68)]
unsafe fn create_hunter(manager: u32, slot: u32, kind: u32, source: u32) -> u32 {
    if kind != 0 || slot >= 4 || unsafe { read::<u32>(manager, 28 + slot * 4) } != 0 {
        return original!(manager, slot, kind, source);
    }
    let weapon = unsafe {
        records::display(source).or_else(|| profile::quest_display(manager, slot, source))
    };
    let Some(weapon) = weapon.filter(|weapon| !weapon.definition.kind.ranged) else {
        return original!(manager, slot, kind, source);
    };
    for path in [
        cr"arc\player\quest\w00",
        cr"arc\player\quest\w00_m",
        cr"arc\player\quest\w00_m0",
    ] {
        resource::load(0x2124df0, path);
    }
    let equipment = unsafe { Equipment::new(source, weapon) };
    let dest = equipment.address();
    let previous = CREATING.with(|pending| {
        pending.replace(Creation {
            actor_slot: manager + 28 + 4 * slot,
            equipment,
        })
    });
    let actor = original!(manager, slot, kind, dest);
    let unused = CREATING.with(|pending| core::mem::replace(pending, previous));
    drop(unused);
    actor
}

#[forge::hook(offset = 0x26fd90)]
unsafe fn bind_equipment(source: u32, actor: u32) -> u32 {
    let creation = CREATING.with(|pending| {
        if pending
            .as_ref()
            .is_some_and(|c| unsafe { read::<u32>(c.actor_slot, 0) } == actor)
        {
            pending.take()
        } else {
            None
        }
    });
    let Some(Creation { equipment, .. }) = creation else {
        let result = original!(source, actor);
        unsafe { profile::bind_room(source, actor) };
        return result;
    };
    let dest = equipment.address();
    OWNED.with(|owned| owned.insert(dest, (source, equipment)));
    unsafe { set(actor, 5060, dest) };
    original!(dest, actor)
}

#[forge::hook(offset = 0x27a858)]
unsafe fn destroy_hunter(actor: u32) -> u32 {
    profile::forget_hunter(actor);
    crate::weapon::model::forget_actor(actor);
    let equipment = unsafe { read::<u32>(actor, 5060) };
    let result = original!(actor);
    let owned = OWNED.with(|owned| owned.remove(&equipment));
    drop(owned);
    result
}

pub(super) fn install(base: u32) {
    forge::install_hook!(base, status_stats);
    forge::install_hook!(base, copy_equipment);
    forge::install_hook!(base, recreate_hunter);
    forge::install_hook!(base, create_hunter);
    forge::install_hook!(base, bind_equipment);
    forge::install_hook!(base, destroy_hunter);
}
