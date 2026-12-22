//! A complete netPlData carries a stock fallback and, for a negotiated
//! recipient only, the identity for that very same snapshot. 201498 sends
//! all 32 mTempOwnerName bytes. A human with an empty owner uses no bytes
//! after the first NUL. 202894 copies the string with strncpy, not memcpy.
use super::{DisplayEquipment, PLAYERS, read};
use crate::equipment::wide::mix;
use crate::weapon::{records, set};
use mhgu_sdk::sync::Shared;

fn signature(w: DisplayEquipment, flags: u32) -> Option<u32> {
    let n = w.definition.native?;
    let mut hash = crate::equipment::traits::weapon_profile(
        w.definition.equipment.id,
        n.trait_count,
        mix(n.signature, MAGIC),
    )?;
    if flags & super::TAG_MASK == super::TAG {
        let style = super::registered_entry((flags >> 4) & 0xffff)?.style;
        if style.weapon != u32::from(n.kind) {
            return None;
        }
        hash = mix(hash, style.id);
        for action in 0..=u8::MAX {
            if style.actions.contains(action) {
                hash = mix(hash, u32::from(action) + 1);
            }
        }
    } else if flags & !super::STOCK_FLAGS != 0 {
        return None;
    }
    Some(hash)
}

fn fits(w: DisplayEquipment, jewels: [u16; 3]) -> bool {
    let slots = jewels
        .into_iter()
        .filter(|&j| j != 0)
        .try_fold(0u8, |sum, j| {
            sum.checked_add(crate::weapon::decorations::cost(j)?)
        });
    slots.is_some_and(|used| used <= w.level().slots)
}

const OWNER: u32 = 1332;
const TEMP_OWNER: u32 = 1436;
const MAGIC: u32 = u32::from_le_bytes(*b"WID1");

#[derive(Default, Clone, Copy)]
struct Peer {
    session: u32,
    last: u16,
    retired: u32,
}
struct Channel {
    session: u32,
    serial: u16,
    peers: [Peer; PLAYERS],
}
static CHANNEL: Shared<Channel> = Shared::new(Channel {
    session: 0,
    serial: 0,
    peers: [Peer {
        session: 0,
        last: 0,
        retired: 0,
    }; PLAYERS],
});

// Remember the departed session separately. A reordered announcement
// followed by an old unicast must not attach to the next occupant.
pub(super) fn leave(slot: usize) {
    CHANNEL.with(|state| {
        if let Some(peer) = state.peers.get_mut(slot) {
            if peer.session != 0 {
                peer.retired = peer.session;
            }
            peer.session = 0;
            peer.last = 0;
        }
    });
}

pub(super) fn clear(slot: Option<usize>) {
    CHANNEL.with(|state| {
        if let Some(slot) = slot {
            if let Some(peer) = state.peers.get_mut(slot) {
                peer.session = 0;
                peer.last = 0;
            }
        } else {
            state.peers.fill(Peer::default());
            state.session = 0;
            state.serial = 0;
        }
    });
}

pub(super) fn targets() -> [bool; PLAYERS] {
    CHANNEL.with(|state| state.peers.map(|p| p.session != 0))
}

pub(super) unsafe fn prepare(
    source: u32,
    copy: u32,
    target: Option<u32>,
    shown: Option<DisplayEquipment>,
    flags: u32,
) {
    unsafe {
        if let Some(w) = shown {
            // Never expose the physical backing weapon's type, sockets,
            // transmog, gunner or kinsect parameters on a different class.
            set(copy, 28, [0u32; 10]);
            set(copy, 28, w.carrier());
            set(copy, 1236, w.definition.native.unwrap().kind);
        }
        if read::<[u8; 32]>(source + OWNER) != [0; 32]
            || read::<u8>(source + 1236) == 15
            || flags & !super::STOCK_FLAGS != 0
                && flags & super::TAG_MASK != super::TAG
                && flags & super::EQUIPMENT_MASK != super::EQUIPMENT_TAG
            || shown.is_none() && !targets().into_iter().any(|active| active)
        {
            return;
        }
        let (session, echo, serial) = CHANNEL.with(|state| {
            if state.session == 0 {
                // GU 83EC90 wraps nn::os::GetSystemTick. No persistent player ID.
                let tick: unsafe extern "C" fn() -> u64 =
                    core::mem::transmute(forge::mem::text_addr() + 0x83ec90);
                let time = tick();
                state.session = ((time as u32) ^ (time >> 32) as u32).max(1);
            }
            let echo = target
                .and_then(|s| state.peers.get(s as usize))
                .map_or(0, |p| p.session);
            state.serial = state.serial.wrapping_add(1);
            (state.session, echo, state.serial)
        });
        // A broadcast only advertises capability. Old clients still receive
        // an empty, NUL-terminated owner and the unchanged mAttr layout.
        set(copy, OWNER + 4, MAGIC);
        set(copy, OWNER + 8, session);
        set(copy, OWNER + 12, echo);
        set(copy, OWNER + 16, serial);
        if echo != 0
            && let Some(w) = shown
            && let Some(n) = w.definition.native
            && let Some(hash) = signature(w, flags)
        {
            set(copy, OWNER + 18, w.definition.equipment.id.get());
            set(copy, OWNER + 20, w.upgrade as u8);
            set(copy, OWNER + 21, n.kind);
            set(copy, OWNER + 22, w.jewels);
            set(copy, OWNER + 28, hash);
        }
    }
}

pub(super) struct Update {
    pub display: Option<DisplayEquipment>,
    pub reply: bool,
}

pub(super) unsafe fn decode(packet: u32, sender: usize) -> Option<Update> {
    let p = packet + TEMP_OWNER;
    let basic = Update {
        display: None,
        reply: false,
    };
    unsafe {
        if read::<u32>(p) != 0 || read::<u32>(p + 4) != MAGIC || read::<u8>(packet + 1244) == 15 {
            clear(Some(sender));
            return Some(basic);
        }
        let session = read::<u32>(p + 8);
        let echo = read::<u32>(p + 12);
        let serial = read::<u16>(p + 16);
        let id = read::<u16>(p + 18);
        let rank = read::<u8>(p + 20);
        let kind = read::<u8>(p + 21);
        let jewels = read::<[u16; 3]>(p + 22);
        let checksum = read::<u32>(p + 28);
        // The padding is not player data. Strip it before dispatching GU.
        set(p, 4, [0u32; 7]);
        if session == 0 {
            clear(Some(sender));
            return Some(basic);
        }
        let reply = CHANNEL.with(|state| {
            if echo != 0 && echo != state.session {
                return None;
            }
            let peer = &mut state.peers[sender];
            if peer.retired == session {
                return None;
            }
            let new = peer.session != session;
            if !new && !(1..0x8000).contains(&serial.wrapping_sub(peer.last)) {
                return None;
            }
            // Only an announcement can introduce a new peer. A stale direct
            // packet after a slot was recycled must never rebind that slot.
            if new && echo != 0 {
                return None;
            }
            *peer = Peer {
                session,
                last: serial,
                retired: if new && peer.session != 0 {
                    peer.session
                } else {
                    peer.retired
                },
            };
            Some(new)
        })?;
        let mut update = Update {
            display: None,
            reply,
        };
        if id == 0
            || echo == 0
            || kind != read::<u8>(packet + 1244)
            || read::<u32>(packet + 36) & !0x8000 != (u32::from(kind) + 7 | (1 << 16))
        {
            return Some(update);
        }
        if let Some(mut display) = records::DisplayEquipment::registered(id, u16::from(rank))
            && let Some(n) = display.definition.native
            && n.kind == kind
            && signature(display, read(packet + super::ATTR)) == Some(checksum)
            && fits(display, jewels)
        {
            display.jewels = jewels;
            update.display = Some(display);
        }
        Some(update)
    }
}

pub(super) fn enabled() -> bool {
    crate::equipment::wide::enabled()
}
