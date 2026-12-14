//! Style identity carried alongside GU's room equipment records.
mod room;
pub(super) use room::{bind_room, forget_hunter};
use super::{
    gu, inventory, local_hunter, model,
    records::{self, DisplayEquipment},
    style::{Entry, active_equipment, controller, registered_entry},
};
use mhgu_sdk::sync::Shared;

const MANAGER: u32 = 0x1885b58;
const NETWORK: u32 = 0x18843f0;
const ATTR: u32 = 1400;
const STOCK_FLAGS: u32 = 0xf;
// netPlData serializes all 32 bits of mAttr. GU checks bit 0 to request a reply.
const TAG: u32 = 0x4d70_0000;
const TAG_MASK: u32 = 0xfff0_0000;
const EQUIPMENT_TAG: u32 = 0x9800_0000;
const EQUIPMENT_MASK: u32 = 0xfe00_0000;
const PLAYERS: usize = 4;

#[derive(Clone, Copy)]
struct PeerStyle {
    manager: u32,
    id: u32,
    weapon: u32,
    upgrade: Option<u8>,
}

// Equipment may precede the hunter. Only retire the profile when the slot leaves.
#[derive(Clone, Copy, Default)]
struct RoomSlot {
    profile: Option<PeerStyle>,
    actor: u32,
    pending: Option<[f32; 3]>,
}

impl RoomSlot {
    fn bind(&mut self, actor: u32) {
        if self.actor != actor {
            self.actor = actor;
            self.pending = None;
        }
    }
}

static ROOM: Shared<[RoomSlot; PLAYERS]> = Shared::new([RoomSlot {
    profile: None, actor: 0, pending: None,
}; PLAYERS]);
static RECEIVING: Shared<Option<(u32, u32, PeerStyle)>> = Shared::new(None);

unsafe fn read<T: Copy>(address: u32) -> T {
    unsafe { (address as *const T).read_unaligned() }
}

pub(super) unsafe fn equipment_weapon(equipment: u32) -> u32 {
    u32::from(unsafe { read::<u8>(equipment + 1236) })
}

pub(super) fn selection_changed() {
    unsafe {
        let base = forge::mem::text_addr();
        let network: u32 = read(base + NETWORK);
        if network != 0 {
            let dirty: unsafe extern "C" fn(u32) = core::mem::transmute(base + 0x22e474);
            dirty(network);
        }
    }
}

pub(super) unsafe fn status_entry(equipment: u32) -> Option<&'static Entry> {
    if let Some(w) = unsafe { records::display(equipment) } {
        return Some(w.definition.entry);
    }
    unsafe { native_status_entry(equipment) }
}

pub(super) unsafe fn native_status_entry(equipment: u32) -> Option<&'static Entry> {
    unsafe {
        if equipment != 0
            && (inventory::is_native_local(equipment)
                || inventory::is_local_room(equipment)
                || equipment == inventory::actor_equipment(local_hunter()))
        {
            return active_equipment(equipment);
        }
        room(equipment).map(|v| v.0)
    }
}

pub(super) unsafe fn room(equipment: u32) -> Option<(&'static Entry, Option<DisplayEquipment>)> {
    unsafe {
        let manager: u32 = read(forge::mem::text_addr() + MANAGER);
        if manager == 0 || !(manager + 7004..manager + 12508).contains(&equipment) {
            return None;
        }
        let slot = (equipment - manager - 7004) / 1376;
        let peer = ROOM.with(|room| room[slot as usize].profile)?;
        if peer.manager != manager || equipment != manager + 7004 + 1376 * slot
            || gu!(0x27617c, manager, slot) != equipment
            || peer.weapon != equipment_weapon(equipment)
        {
            return None;
        }
        resolved(peer).map(|entry| {
            let display = peer_display(peer).map(|mut display| {
                display.jewels = read(equipment + 34);
                display
            });
            (entry, display)
        })
    }
}

fn peer_display(peer: PeerStyle) -> Option<DisplayEquipment> {
    DisplayEquipment::registered(peer.id as u16, u16::from(peer.upgrade?))
}

fn resolved(peer: PeerStyle) -> Option<&'static Entry> {
    if peer.upgrade.is_some() {
        peer_display(peer)?;
        return inventory::definition(peer.id as u16).map(|v| v.0);
    }
    registered_entry(peer.id)
        .filter(|entry| entry.kind.is_none() && entry.style.weapon == peer.weapon)
}

// A tagged but unresolved style must suppress the fallback for untagged packets.
unsafe fn peer_in_slot(slot: usize, equipment: u32) -> Option<PeerStyle> {
    let equipment = super::quest_equipment::source(equipment);
    if equipment == 0 {
        return None;
    }
    let manager: u32 = unsafe { read(forge::mem::text_addr() + MANAGER) };
    let peer = ROOM.with(|room| room.get(slot)?.profile)?;
    if manager != peer.manager || unsafe { equipment_weapon(equipment) } != peer.weapon {
        return None;
    }
    Some(peer)
}

pub(super) unsafe fn peer_style(slot: usize, equipment: u32) -> Option<Option<&'static Entry>> {
    unsafe { peer_in_slot(slot, equipment).map(resolved) }
}

pub(super) unsafe fn peer_display_in_slot(slot: usize, equipment: u32) -> Option<DisplayEquipment> {
    peer_display(unsafe { peer_in_slot(slot, equipment) }?)
}

pub(super) unsafe fn quest_display(manager: u32, slot: u32, equipment: u32) -> Option<DisplayEquipment> {
    // GU copies the room equipment to its quest array before creating a peer.
    if equipment != manager + 1500 + 1376 * slot {
        return None;
    }
    let mut weapon = unsafe { peer_display_in_slot(slot as usize, equipment) }?;
    weapon.jewels = unsafe { read(equipment + 34) };
    Some(weapon)
}

pub(super) unsafe fn peer_model(actor: u32, equipment: u32) -> Option<DisplayEquipment> {
    unsafe {
        let manager: u32 = read(forge::mem::text_addr() + MANAGER);
        if manager == 0 || actor == 0 || actor == local_hunter() {
            return None;
        }
        // The four native room/quest actors occupy manager +28 through +40.
        let slot = (0..PLAYERS).find(|&i| read::<u32>(manager + 28 + 4 * i as u32) == actor)?;
        peer_display_in_slot(slot, equipment)
    }
}

unsafe fn advertised(equipment: u32, flags: u32) -> u32 {
    if equipment == 0 || flags & !STOCK_FLAGS != 0 {
        return flags;
    }
    if let Some(item) = unsafe { records::display(equipment) } {
        // Current GU senders pass only the reply bit. Leave any other flags intact.
        if flags & !1 == 0 {
            return EQUIPMENT_TAG
                | (u32::from(item.upgrade) << 17)
                | (u32::from(item.definition.equipment.id.get()) << 1)
                | flags;
        }
        return flags;
    }
    let id = unsafe { active_equipment(equipment) }.map_or(0, |entry| entry.style.id);
    if id == 0 {
        flags
    } else {
        TAG | (id << 4) | flags
    }
}

// The two retail senders copy cEquip before serializing. Only the copy
// carries extension jewels; the native weapon keeps its own decorations.
unsafe fn send_equipment(equipment: u32, flags: u32, send: impl FnOnce(u32) -> u32) -> u32 {
    if flags & EQUIPMENT_MASK == EQUIPMENT_TAG
        && let Some(weapon) = unsafe { records::display(equipment) }
    {
        let jewels = weapon.jewels;
        if unsafe { read::<[u16; 3]>(equipment + 34) } != jewels {
            let mut copy = unsafe { read::<[u32; 344]>(equipment) };
            let at = copy.as_mut_ptr() as u32;
            unsafe {
                super::set(at, 34, jewels);
            }
            return records::with_record(at + 24, weapon, || send(at));
        }
    }
    send(equipment)
}

#[forge::hook(offset = 0x202640)]
unsafe fn broadcast(process: u32, equipment: u32, flags: u32) -> u32 {
    let flags = unsafe { advertised(equipment, flags) };
    unsafe { send_equipment(equipment, flags, |eq| original!(process, eq, flags)) }
}

#[forge::hook(offset = 0x202764)]
unsafe fn unicast(process: u32, equipment: u32, flags: u32, target: u32) -> u32 {
    let flags = unsafe { advertised(equipment, flags) };
    unsafe { send_equipment(equipment, flags, |eq| original!(process, eq, flags, target)) }
}

#[forge::hook(offset = 0x202894)]
unsafe fn receive(process: u32, packet: u32, sender: u32) {
    if sender as usize >= PLAYERS {
        return original!(process, packet, sender);
    }
    unsafe {
        let prior = ROOM
            .with(|room| room[sender as usize].profile)
            .and_then(peer_display);
        let flags: u32 = read(packet + ATTR);
        let manager: u32 = read(forge::mem::text_addr() + MANAGER);
        let extension = flags & EQUIPMENT_MASK == EQUIPMENT_TAG;
        let style = (extension || flags & TAG_MASK == TAG).then(|| PeerStyle {
            upgrade: extension.then_some((flags >> 17) as u8),
            manager,
            id: (flags >> if extension { 1 } else { 4 }) & u16::MAX as u32,
            weapon: equipment_weapon(packet + 8),
        });
        let previous = RECEIVING.with(|pending| {
            core::mem::replace(pending, style.map(|style| (sender, packet + 8, style)))
        });
        original!(process, packet, sender);
        RECEIVING.with(|pending| *pending = previous);
        let shown = |display: DisplayEquipment| (display.definition.equipment.id, display.upgrade);
        if manager != 0 && prior.map(shown) != style.and_then(peer_display).map(shown) {
            let actor: u32 = read(manager + 28 + sender * 4);
            let equipment = inventory::actor_equipment(actor);
            if equipment != 0
                && actor != local_hunter()
                && (read::<u32>(actor + 5064) != 1
                    || (equipment == manager + 7004 + 1376 * sender
                        && read::<u32>(equipment + 1292) == actor))
                && (7..=21).contains(&(read::<u16>(equipment + 28) & 31))
            {
                model::refresh_weapon(actor, equipment + 24);
            }
        }
    }
}

// Both the hunter and Prowler packets pass through the native record writer.
#[forge::hook(offset = 0x274400)]
unsafe fn replace_equipment(manager: u32, slot: u32, equipment: u32) -> u32 {
    if slot >= 4 {
        return original!(manager, slot, equipment);
    }
    let next = RECEIVING.with(|pending| {
        pending.filter(|&(sender, address, style)| {
            sender == slot && address == equipment && style.manager == manager
        }).map(|(_, _, style)| style)
    });
    let previous = ROOM.with(|room| room[slot as usize].profile.take());
    let room = manager + 7004 + 1376 * slot;
    let extended = next.and_then(peer_display).is_some()
        || previous.filter(|peer| peer.manager == manager).and_then(peer_display).is_some();
    let out = original!(manager, slot, equipment);
    records::remember(room, None);
    ROOM.with(|room| room[slot as usize].profile = next);
    // 274400 copies the decoded cEquip, including its empty +1292.
    // Restore the owner before 202894 recalculates stats and 26E964 needs
    // this link to schedule the hunter's initial armor requests.
    if extended && unsafe { equipment_weapon(room) } != 15 {
        let actor = ROOM.with(|room| room[slot as usize].actor);
        unsafe {
            if actor != 0 && read::<u32>(manager + 28 + 4 * slot) == actor
                && inventory::actor_equipment(actor) == room && read::<u8>(actor + 5068) & 8 == 0
            {
                gu!(0x26fd90, room, actor);
            }
        }
    }
    out
}

#[forge::hook(offset = 0x2776d4)]
unsafe fn remove_player(manager: u32, slot: u32) -> u32 {
    unsafe { controller::remove_player(manager, slot as usize) };
    ROOM.with(|room| {
        if let Some(member) = room.get_mut(slot as usize) {
            *member = RoomSlot::default();
        }
    });
    original!(manager, slot)
}

#[forge::hook(offset = 0x273be0)]
unsafe fn reset_manager(manager: u32) -> u32 {
    unsafe { controller::reset() };
    ROOM.with(|room| room.fill(RoomSlot::default()));
    original!(manager)
}

pub(super) fn install(base: u32) {
    room::install(base);
    forge::install_hook!(base, broadcast);
    forge::install_hook!(base, unicast);
    forge::install_hook!(base, receive);
    forge::install_hook!(base, replace_equipment);
    forge::install_hook!(base, remove_player);
    forge::install_hook!(base, reset_manager);
}
