//! Style identity carried alongside GU's room equipment records.
mod room;
mod native;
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
    native: Option<DisplayEquipment>,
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

pub(crate) unsafe fn equipment_weapon(equipment: u32) -> u32 {
    if equipment != 0 && unsafe { inventory::is_native_local(equipment) }
        && let Some(kind) = inventory::selected_native()
    {
        return u32::from(kind);
    }
    u32::from(unsafe { read::<u8>(equipment + 1236) })
}

pub(crate) fn selection_changed() {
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
        return w.definition.entry.or_else(|| unsafe { native_status_entry(equipment) });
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
        crate::weapon::party::record_style(equipment).or_else(|| room(equipment).and_then(resolved))
    }
}

unsafe fn room(equipment: u32) -> Option<PeerStyle> {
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
        Some(peer)
    }
}

pub(super) unsafe fn room_display(equipment: u32) -> Option<DisplayEquipment> {
    let peer = unsafe { room(equipment) }?;
    let mut display = peer_display(peer)?;
    if display.definition.native.is_none() {
        display.jewels = unsafe { read(equipment + 34) };
    }
    Some(display)
}

fn peer_display(peer: PeerStyle) -> Option<DisplayEquipment> {
    if let Some(display) = peer.native { return Some(display); }
    DisplayEquipment::registered(peer.id as u16, u16::from(peer.upgrade?))
        .filter(|w| w.definition.native.is_none())
}

fn resolved(peer: PeerStyle) -> Option<&'static Entry> {
    if peer.upgrade.is_some() {
        peer_display(peer)?;
        return inventory::definition(peer.id as u16).and_then(|v| v.entry);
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
    if weapon.definition.native.is_none() { weapon.jewels = unsafe { read(equipment + 34) }; }
    Some(weapon)
}

pub(super) unsafe fn peer_model(actor: u32, equipment: u32) -> Option<DisplayEquipment> {
    unsafe {
        let manager: u32 = read(forge::mem::text_addr() + MANAGER);
        if manager == 0 || actor == 0 || crate::weapon::party::controlled(actor).is_some() {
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
        if let Some(n) = item.definition.native {
            let style = super::style::active(u32::from(n.kind));
            return style.map_or(flags, |e| TAG | (e.style.id << 4) | flags);
        }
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
unsafe fn send_equipment(
    equipment: u32, flags: u32, target: Option<u32>, send: impl FnOnce(u32) -> u32,
) -> u32 {
    if equipment == 0 || unsafe { read::<u8>(equipment + 1236) } == 15 {
        return send(equipment);
    }
    let custom = flags & EQUIPMENT_MASK == EQUIPMENT_TAG;
    if !custom && !native::enabled() {
        return send(equipment);
    }
    let shown = unsafe { records::display(equipment) };
    let wide = shown.filter(|w| w.definition.native.is_some());
    let jewels = shown.filter(|w| custom && w.definition.native.is_none())
        .map(|w| w.jewels).filter(|&j| unsafe { read::<[u16; 3]>(equipment + 34) } != j);
    let negotiate = native::enabled()
        && (wide.is_some() || native::targets().into_iter().any(|ready| ready));
    if !negotiate && jewels.is_none() {
        return send(equipment);
    }
    let mut copy = unsafe { read::<[u32; 344]>(equipment) };
    let at = copy.as_mut_ptr() as u32;
    if negotiate {
        unsafe { native::prepare(equipment, at, target, wide, flags) };
    }
    if let Some(jewels) = jewels {
        unsafe { super::set(at, 34, jewels) };
    }
    if let Some(w) = shown {
        records::with_record(at + 24, w, || send(at))
    } else {
        send(at)
    }
}

#[forge::hook(offset = 0x202640)]
unsafe fn broadcast(process: u32, equipment: u32, flags: u32) -> u32 {
    if crate::weapon::party::simulated_equipment(equipment) {
        return 0;
    }
    let flags = unsafe { advertised(equipment, flags) };
    let result =
        unsafe { send_equipment(equipment, flags, None, |eq| original!(process, eq, flags)) };
    if native::enabled() && (flags & !STOCK_FLAGS == 0 || flags & TAG_MASK == TAG) {
        if equipment == 0
            || !unsafe { records::display(equipment) }
                .is_some_and(|w| w.definition.native.is_some())
            || unsafe { read::<[u8; 32]>(equipment + 1332) } != [0; 32]
        {
            return result;
        }
        let session: u32 = unsafe { read(forge::mem::text_addr() + 0x188ca48) };
        let local = if session == 0 {
            u32::MAX
        } else {
            unsafe { gu!(0x3f8398, session) }
        };
        let network: u32 = unsafe { read(forge::mem::text_addr() + NETWORK) };
        for (slot, ready) in native::targets().into_iter().enumerate() {
            if ready
                && slot as u32 != local
                && network != 0
                && unsafe { gu!(0x22d8b4, network, slot as u32) } == 1
            {
                unsafe { gu!(0x202764, process, equipment, 0, slot as u32) };
            }
        }
    }
    result
}

#[forge::hook(offset = 0x202764)]
unsafe fn unicast(process: u32, equipment: u32, flags: u32, target: u32) -> u32 {
    if crate::weapon::party::simulated_equipment(equipment) {
        return 0;
    }
    let flags = unsafe { advertised(equipment, flags) };
    unsafe {
        send_equipment(equipment, flags, Some(target), |eq| {
            original!(process, eq, flags, target)
        })
    }
}

#[forge::hook(offset = 0x202894)]
unsafe fn receive(process: u32, packet: u32, sender: u32) {
    if sender as usize >= PLAYERS {
        return original!(process, packet, sender);
    }
    if crate::weapon::party::simulated_slot(sender as usize) {
        return;
    }
    crate::weapon::party::discard(sender as usize);
    unsafe {
        let prior = ROOM
            .with(|room| room[sender as usize].profile)
            .and_then(peer_display);
        let flags: u32 = read(packet + ATTR);
        let manager: u32 = read(forge::mem::text_addr() + MANAGER);
        let extension = flags & EQUIPMENT_MASK == EQUIPMENT_TAG;
        let update = if native::enabled() {
            let Some(update) = native::decode(packet, sender as usize) else { return; };
            Some(update)
        } else { None };
        let native = update.as_ref().and_then(|u| u.display).filter(|_| !extension);
        let style = (extension || flags & TAG_MASK == TAG || native.is_some()).then(|| PeerStyle {
            native,
            upgrade: extension.then_some((flags >> 17) as u8),
            manager,
            id: if extension { (flags >> 1) & 0xffff } else if flags & TAG_MASK == TAG { (flags >> 4) & 0xffff } else { 0 },
            weapon: equipment_weapon(packet + 8),
        });
        let previous = RECEIVING.with(|pending| {
            core::mem::replace(pending, style.map(|style| (sender, packet + 8, style)))
        });
        original!(process, packet, sender);
        RECEIVING.with(|pending| *pending = previous);
        if update.is_some_and(|u| u.reply) {
            selection_changed();
        }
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
    crate::weapon::party::discard(slot as usize);
    let next = RECEIVING.with(|pending| {
        pending.filter(|&(sender, address, style)| {
            sender == slot && address == equipment && style.manager == manager
        }).map(|(_, _, style)| style)
    });
    if equipment != 0 && next.is_none() && RECEIVING.with(|pending| pending.is_none())
        && unsafe { read::<u8>(equipment + 1236) } == 15 {
        native::clear(Some(slot as usize));
    }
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
    native::leave(slot as usize);
    unsafe { controller::remove_player(manager, slot as usize) };
    crate::weapon::party::clear(Some(slot as usize));
    ROOM.with(|room| {
        if let Some(member) = room.get_mut(slot as usize) {
            *member = RoomSlot::default();
        }
    });
    original!(manager, slot)
}

#[forge::hook(offset = 0x273be0)]
unsafe fn reset_manager(manager: u32) -> u32 {
    native::clear(None);
    unsafe { controller::reset() };
    crate::weapon::party::clear(None);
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
