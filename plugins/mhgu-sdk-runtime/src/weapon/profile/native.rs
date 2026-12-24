//! One complete native weapon snapshot per netPlData, for both GU senders.
//! 201DE8 serializes the six mParam words of all seven records. Armor
//! (kinds 1..5) has no gun, kinsect or talisman union. Only borrow a
//! *zeroed*, inactive union in the outgoing copy. Keep every name byte,
//! the weapon-specific parameters and the original mAttr interpretation.
use super::{DisplayEquipment, PLAYERS, read};
use crate::equipment::{
    inventory::{STARTER_KINSECT, WeaponParameters},
    wide::mix,
};
use crate::weapon::{decorations::fits, set};
use mhgu_sdk::sync::Shared;

const MAGIC: u32 = u32::from_le_bytes(*b"WID2");

fn signature(w: DisplayEquipment, flags: u32) -> Option<u32> {
    let n = w.definition.native?;
    let mut hash = crate::equipment::manager::weapon_profile(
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
    hash = mix(hash, u32::from(w.upgrade));
    for jewel in w.jewels {
        hash = mix(hash, u32::from(jewel));
    }
    if let Some(p) = w.parameters {
        for byte in p.bytes() {
            hash = mix(hash, u32::from(byte));
        }
    }
    Some(hash)
}

// Never use the charm, weapon or a record owned by another extension.
unsafe fn envelope(equipment: u32, sending: bool) -> Option<u32> {
    (1..=5).find_map(|slot| unsafe {
        let record = equipment + 24 + 44 * slot;
        let p = record + 16;
        let kind = u32::from(read::<u16>(record + 4) & 31);
        if kind != 0 && kind != slot {
            return None;
        }
        let matches = if sending {
            read::<[u32; 6]>(p) == [0; 6]
        } else {
            read::<u32>(p) == MAGIC
        };
        matches.then_some(p)
    })
}

#[derive(Clone, Copy, Default)]
struct Peer {
    session: u32,
    last: u16,
    retired: u32,
}

impl Peer {
    fn leave(&mut self) {
        if self.session != 0 {
            self.retired = self.session;
            self.session = 0;
        }
    }

    fn accept(&mut self, session: u32, serial: u16) -> bool {
        if session == 0 || self.retired == session {
            return false;
        }
        if self.session != session {
            self.leave();
            self.session = session;
        } else if !(1..0x8000).contains(&serial.wrapping_sub(self.last)) {
            return false;
        }
        self.last = serial;
        true
    }
}

static PEERS: Shared<[Peer; PLAYERS]> = Shared::new(
    [Peer {
        session: 0,
        last: 0,
        retired: 0,
    }; PLAYERS],
);
static SENDER: Shared<(u32, u16)> = Shared::new((0, 0));

pub(super) fn leave(slot: usize) {
    PEERS.with(|peers| {
        if let Some(peer) = peers.get_mut(slot) {
            peer.leave();
        }
    });
}

pub(super) fn reset() {
    // A local rejoin may meet the same peers still in their original session.
    PEERS.with(|peers| peers.fill(Peer::default()));
    SENDER.with(|sender| *sender = (0, 0));
}

pub(super) fn active() -> bool {
    SENDER.with(|sender| sender.0 != 0)
}

pub(super) unsafe fn prepare(copy: u32, shown: Option<DisplayEquipment>, flags: u32) {
    unsafe {
        // Even if no transport space or definition is available, GU gets a
        // legal Lv.1 row of this class. No backing jewels or engine pointers.
        if let Some(w) = shown {
            let mut fallback = w;
            fallback.jewels = [0; 3];
            fallback.write_payload(copy + 24, w.carrier());
            set(copy, 1236, w.definition.native.unwrap().kind);
        }
        let Some(p) = envelope(copy, true) else {
            return;
        };
        let (session, serial) = SENDER.with(|(session, serial)| {
            if *session == 0 {
                // GU 83EC90 wraps GetSystemTick. Never transmit a local instance ID.
                let tick: unsafe extern "C" fn() -> u64 =
                    core::mem::transmute(forge::mem::text_addr() + 0x83ec90);
                let time = tick();
                *session = ((time as u32) ^ (time >> 32) as u32).max(1);
            }
            *serial = serial.wrapping_add(1);
            (*session, *serial)
        });
        set(p, 0, MAGIC);
        set(p, 4, session);
        set(p, 8, serial);
        // A zero ID is an explicit return to GU or to the independent tag.
        if let Some(w) = shown
            && let Some(n) = w.definition.native
            && let Some(hash) = signature(w, flags)
        {
            set(p, 10, w.definition.equipment.id.get());
            set(p, 12, w.upgrade as u8);
            set(
                p,
                13,
                n.kind | if w.parameters.is_some() { 0x80 } else { 0 },
            );
            set(p, 14, w.jewels);
            set(p, 20, hash);
        }
    }
}

// Err discards the entire stale profile, including its GU half. Ok(None)
// still applies the ordinary profile, replacing any earlier extension.
pub(super) unsafe fn decode(packet: u32, sender: usize) -> Result<Option<DisplayEquipment>, ()> {
    unsafe {
        let Some(p) = envelope(packet + 8, false) else {
            return Ok(None);
        };
        let session = read::<u32>(p + 4);
        let serial = read::<u16>(p + 8);
        let id = read::<u16>(p + 10);
        let rank = read::<u8>(p + 12);
        let tag = read::<u8>(p + 13);
        let kind = tag & 0x7f;
        let jewels = read::<[u16; 3]>(p + 14);
        let checksum = read::<u32>(p + 20);
        set(p, 0, [0u32; 6]);
        if !PEERS.with(|peers| peers[sender].accept(session, serial)) {
            return Err(());
        }
        if id == 0 {
            return Ok(None);
        }
        // WID2 carriers have no retail attachments of their own. Never
        // pass a mismatching/invalid insect index or gun flag to GU.
        let raw = read::<[u8; 24]>(packet + 48);
        let header = read::<u32>(packet + 36) & !0x8000;
        let fallback = || {
            set(packet, 48, [0u8; 24]);
            if header == (20 | (1 << 16)) {
                // The GU carrier is the first glaive. A zero insect has
                // no attack class and is not its starting kinsect.
                super::records::init_kinsect(packet + 32, STARTER_KINSECT);
            }
            Ok(None)
        };
        if id < 256
            || kind != read::<u8>(packet + 1244)
            || header != ((u32::from(kind) + 7) | (1 << 16))
            || read::<[u16; 4]>(packet + 40) != [0; 4]
        {
            return fallback();
        }
        if let Some(mut display) = DisplayEquipment::registered(id, u16::from(rank))
            && display.definition.native.is_some_and(|n| n.kind == kind)
            && fits(display, jewels)
        {
            display.jewels = jewels;
            if tag & 0x80 != 0 {
                let Some(params) = WeaponParameters::decode(kind, raw) else {
                    return fallback();
                };
                display.parameters = Some(params);
            }
            if signature(display, read(packet + super::ATTR)) == Some(checksum) {
                // Rebuild default parameters from the local class table
                // instead of trusting unannounced bytes from the sender.
                let mut carrier = display;
                carrier.jewels = [0; 3];
                carrier.write_payload(packet + 32, carrier.carrier());
                return Ok(Some(display));
            }
        }
        fallback()
    }
}
