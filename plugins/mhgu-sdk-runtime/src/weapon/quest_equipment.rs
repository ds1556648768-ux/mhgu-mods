//! GU equipment owned by an expanded quest hunter.
use super::{gu, party, profile, read, records, resource, set};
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
            if weapon.definition.native.is_some() {
                set(dest, 28, weapon.carrier() | (u32::from(weapon.upgrade & 31) << 5));
            } else {
                set(dest, 28, 7u16);
            }
            set(dest, 34, weapon.jewels);
            gu!(0xe1018, dest + 4, 0, 0xffff); // This record has no box index.
            if let Some(native) = weapon.definition.native {
                set(dest, 1236, native.kind);
            } else {
                set(dest, 1236, 0u8);
                set(dest, 1241, 0u8);
            }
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

// Resource handles keep their path for the lifetime of the game.
fn quest_archive(kind: usize, slot: usize) -> &'static core::ffi::CStr {
    use core::ffi::CStr;
    static PATHS: Shared<[[Option<&'static CStr>; 8]; 15]> = Shared::new([[None; 8]; 15]);
    PATHS.with(|paths| *paths[kind][slot].get_or_insert_with(|| {
        let suffix = ["", "_m", "_m0", "_m1", "_m2", "_m3", "_m4", "_m5"][slot];
        let path = alloc::ffi::CString::new(alloc::format!(r"arc\player\quest\w{kind:02}{suffix}")).unwrap();
        Box::leak(path.into_boxed_c_str())
    }))
}

struct Creation {
    manager: u32,
    slot: u32,
    plan: Option<party::Plan>,
    equipment: Option<Equipment>,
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
    let source = source(equipment);
    party::recreate(manager, actor, source, || original!(manager, actor, source))
}

#[forge::hook(offset = 0x275a68)]
unsafe fn create_hunter(manager: u32, slot: u32, kind: u32, source: u32) -> u32 {
    if kind != 0 || slot >= 4 || unsafe { read::<u32>(manager, 28 + slot * 4) } != 0 {
        if slot < 4 && kind <= 1 {
            party::discard(slot as usize);
        }
        return original!(manager, slot, kind, source);
    }
    let plan = party::consume(manager, slot, source);
    let weapon = match plan {
        Some(plan) => plan.weapon,
        None => unsafe {
            records::display(source).or_else(|| profile::quest_display(manager, slot, source))
        },
    };
    let equipment = weapon
        .filter(|w| w.definition.native.is_some() || !w.definition.kind.ranged)
        .map(|weapon| {
            let class = weapon.definition.native.map_or(0, |n| usize::from(n.kind));
            let style = if weapon.definition.native.is_some() {
                usize::from(unsafe { read::<u8>(source, 1241) }).min(5)
            } else {
                0
            };
            for bank in [0, 1, style + 2] {
                resource::load(0x2124df0, quest_archive(class, bank));
            }
            unsafe { Equipment::new(source, weapon) }
        });
    let dest = equipment.as_ref().map_or(source, Equipment::address);
    let previous = CREATING.with(|pending| {
        pending.replace(Creation {
            manager,
            slot,
            plan,
            equipment,
        })
    });
    let actor = original!(manager, slot, kind, dest);
    let unused = CREATING.with(|pending| core::mem::replace(pending, previous));
    if actor == 0
        && let Some(plan) = unused.as_ref().and_then(|c| c.plan)
    {
        party::failed(manager, slot, plan);
    }
    drop(unused);
    actor
}

#[forge::hook(offset = 0x26fd90)]
unsafe fn bind_equipment(source: u32, actor: u32) -> u32 {
    let creation = CREATING.with(|pending| {
        if pending.as_ref().is_some_and(|c| {
            actor != 0 && unsafe { read::<u32>(c.manager, 28 + 4 * c.slot) } == actor
        }) {
            pending.take()
        } else {
            None
        }
    });
    let Some(Creation {
        manager,
        slot,
        plan,
        equipment,
    }) = creation
    else {
        let result = original!(source, actor);
        unsafe { profile::bind_room(source, actor) };
        return result;
    };
    party::attach(manager, slot as usize, actor, plan);
    let Some(equipment) = equipment else {
        return original!(source, actor);
    };
    let dest = equipment.address();
    OWNED.with(|owned| owned.insert(dest, (source, equipment)));
    unsafe { set(actor, 5060, dest) };
    original!(dest, actor)
}

#[forge::hook(offset = 0x27a858)]
unsafe fn destroy_hunter(actor: u32) -> u32 {
    unsafe { crate::weapon::style::controller::retire(actor) };
    party::retire(actor);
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
