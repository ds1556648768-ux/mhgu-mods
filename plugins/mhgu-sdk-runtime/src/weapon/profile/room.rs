//! GU reuses room equipment slots. A pending position belongs to one live hunter.
use super::{MANAGER, PLAYERS, ROOM, gu, inventory, local_hunter, read, status_entry};
use crate::gu::set;

pub(in crate::weapon) fn forget_hunter(actor: u32) {
    ROOM.with(|hunters| {
        if let Some(hunter) = hunters.iter_mut().find(|h| h.actor == actor) {
            hunter.bind(0);
        }
    });
}

pub(in crate::weapon) unsafe fn bind_room(equipment: u32, actor: u32) {
    unsafe {
        if actor == 0 || read::<u32>(actor + 5064) != 1 {
            return;
        }
        let manager: u32 = read(forge::mem::text_addr() + MANAGER);
        let slot = u32::from(read::<u8>(actor + 4177));
        if manager != 0
            && slot < PLAYERS as u32
            && equipment == manager + 7004 + 1376 * slot
            && read::<u32>(manager + 28 + 4 * slot) == actor
        {
            ROOM.with(|room| room[slot as usize].bind(actor));
        }
    }
}

unsafe fn live_peer(actor: u32, slot: u32) -> bool {
    unsafe {
        let manager: u32 = read(forge::mem::text_addr() + MANAGER);
        let equipment = manager + 7004 + slot * 1376;
        manager != 0
            && gu!(0x27729c, manager, slot) == actor
            && actor != local_hunter()
            && read::<u8>(actor + 5068) & 8 == 0
            && inventory::actor_equipment(actor) == equipment
            && gu!(0x27617c, manager, slot) == equipment
            && (inventory::selected_item().is_some() || status_entry(equipment).is_some())
    }
}

// 200A7C still applies stats while the hunter is loading, but drops the
// transform. Keep only XYZ, never the packet, actions or equipment data.
#[forge::hook(offset = 0x200a7c)]
unsafe fn receive(packet: u32, slot: u32) -> u32 {
    if slot < PLAYERS as u32 {
        let actor = ROOM.with(|room| room[slot as usize].actor);
        if actor != 0 && unsafe { live_peer(actor, slot) } && unsafe { gu!(0x27c664, actor) } == 0 {
            let xyz: [f32; 3] = unsafe { read(packet + 32) };
            ROOM.with(|hunters| {
                let hunter = &mut hunters[slot as usize];
                if hunter.actor == actor {
                    hunter.pending = xyz.iter().all(|v| v.is_finite()).then_some(xyz);
                }
            });
        }
    }
    original!(packet, slot)
}

// All native position corrections take precedence, including periodic packets.
#[forge::hook(offset = 0x280548)]
unsafe fn correct(actor: u32, frames: u32) -> u32 {
    if unsafe { read::<u32>(actor + 5064) } == 1 {
        ROOM.with(|hunters| {
            if let Some(hunter) = hunters.iter_mut().find(|h| h.actor == actor) {
                hunter.pending = None;
            }
        });
    }
    original!(actor, frames)
}

// 28CFC0 advances lobby movement here. Apply the same zero-frame correction
// as 200A7C once, before GU interpolates, without replaying the action.
#[forge::hook(offset = 0x2806e0)]
unsafe fn interpolate(actor: u32) -> u32 {
    unsafe {
        if read::<u32>(actor + 5064) == 1 && gu!(0x27c664, actor) == 1 {
            let slot = u32::from(read::<u8>(actor + 4177));
            if let Some(xyz) = ROOM.with(|hunters| {
                hunters
                    .get_mut(slot as usize)
                    .filter(|h| h.actor == actor)?
                    .pending
                    .take()
            }) && live_peer(actor, slot)
            {
                set(actor, 5248, xyz);
                set(actor, 5260, 0u32);
                gu!(0x280548, actor, 0);
            }
        }
    }
    original!(actor)
}

pub(super) fn install(base: u32) {
    forge::install_hook!(base, receive);
    forge::install_hook!(base, correct);
    forge::install_hook!(base, interpolate);
}
