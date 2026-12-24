//! GU's part functions read both the record and actor->cEquip->weapon.
//! Give those synchronous readers one stable view without editing the
//! physical weapon or exposing a stack pointer to another part callback.
use super::{active_display, gu, offhand, read, records, set};
use alloc::{boxed::Box, collections::BTreeMap};
use core::cell::UnsafeCell;
use mhgu_sdk::sync::Shared;
use records::DisplayEquipment;

struct View {
    copy: Box<UnsafeCell<[u32; 344]>>,
    source: u32,
    users: u32,
    retired: bool,
}

impl View {
    fn address(&self) -> u32 {
        self.copy.get() as u32
    }
}

static VIEWS: Shared<BTreeMap<u32, View>> = Shared::new(BTreeMap::new());

pub(super) fn forget(actor: u32) {
    VIEWS.with(|views| {
        if let Some(view) = views.get_mut(&actor) {
            if view.users == 0 {
                records::remember(view.address(), None);
                views.remove(&actor);
            } else {
                // The last in-flight callback drops the alias. The actor
                // may no longer exist by then, so do not restore its pointer.
                view.retired = true;
            }
        }
    });
}

/// Only wrap native, read-only weapon/model calls. GU owns the resources
/// and buffers in the enclosing cEquip. Never destroy or save this alias.
pub(super) unsafe fn with_weapon<T>(
    actor: u32,
    weapon: DisplayEquipment,
    f: impl FnOnce(u32) -> T,
) -> T {
    unsafe {
        if actor == 0 {
            return f(0);
        }
        let source = read(actor + 5060);
        let Some(n) = weapon.definition.native else {
            return f(source);
        };
        if source == 0 || read(actor + 5068) & 8 != 0 {
            return f(source);
        }
        let header = weapon.ranked_carrier();
        // A quest hunter already owns the correct private record.
        if read(actor + 5064) == 0
            && crate::weapon::quest_equipment::source(source) != source
            && crate::gu::read::<u8>(source, 1236) == n.kind
            && read(source + 28) & !0x8000 == header
            && records::snapshot(source + 24).is_some_and(|w| w.key() == weapon.key())
        {
            return f(source);
        }
        let mut row = [0u32; 11];
        weapon.write_payload(row.as_mut_ptr() as u32, header);
        let address = VIEWS.with(|views| {
            let current = read(actor + 5060);
            if current == 0 {
                return None;
            }
            let view = views.entry(actor).or_insert_with(|| View {
                copy: Box::new(UnsafeCell::new([0; 344])),
                source: 0,
                users: 0,
                retired: false,
            });
            let address = view.address();
            if view.retired || (view.users != 0 && current != address) {
                return None;
            }
            if view.users == 0 {
                // Re-read under the same lock as the restoration below.
                view.source = current;
                core::ptr::copy_nonoverlapping(view.source as *const u32, address as *mut u32, 344);
                core::ptr::copy_nonoverlapping(row.as_ptr().add(1), (address + 28) as *mut u32, 9);
                set(address, 1236, n.kind);
                records::remember(address, Some(weapon));
                set(actor, 5060, address);
            }
            view.users += 1;
            Some(address)
        });
        let Some(address) = address else {
            return f(read(actor + 5060));
        };
        let result = f(address);
        VIEWS.with(|views| {
            if let Some(view) = views.get_mut(&actor) {
                view.users -= 1;
                if view.users == 0 {
                    if view.retired {
                        records::remember(address, None);
                        views.remove(&actor);
                    } else if read(actor + 5060) == address {
                        set(actor, 5060, view.source);
                    }
                }
            }
        });
        result
    }
}

#[forge::hook(offset = 0x288248)]
unsafe fn construct_parts(actor: u32) -> u32 {
    if let Some(w) = unsafe { active_display(actor) }
        && w.definition.native.is_some()
    {
        return unsafe { with_weapon(actor, w, |_| original!(actor)) };
    }
    original!(actor)
}

#[forge::hook(offset = 0x287454)]
unsafe fn request_parts(actor: u32, record: u32) -> u32 {
    unsafe {
        if actor == 0
            || record == 0
            || record != read(actor + 5060) + 24
            || read(actor + 5068) & 8 != 0
        {
            return original!(actor, record);
        }
        let Some(w) = active_display(actor) else {
            return original!(actor, record);
        };
        let Some(n) = w.definition.native else {
            return original!(actor, record);
        };
        // A lobby swap can add a socket that did not exist at construction.
        let manager = read(forge::mem::text_addr() + 0x1885b58);
        if read(actor + 9124) == 0 && gu!(0x277830, manager, u32::from(n.kind), 1) != 25 {
            offhand(actor);
        }
        with_weapon(actor, w, |view| original!(actor, view + 24))
    }
}

pub(crate) fn install(base: u32) {
    forge::install_hook!(base, construct_parts);
    forge::install_hook!(base, request_parts);
}
