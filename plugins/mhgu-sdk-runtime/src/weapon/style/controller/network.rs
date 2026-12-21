//! Only private netPlAction packets use the high twelve bits of mPlAttr.
//! GU retains bits 0..19. Ordinary packets keep the existing style encoding.
use super::{ExitReason, Layer, MANAGER, MODES, Role, Transition, eligible, observe, party, rank};
use crate::gu::{gu, read, set};
use crate::weapon::style::multiplayer::packet_action;
use core::{
    ptr,
    sync::atomic::{AtomicU32, Ordering},
};
use mhgu_sdk::{hunter, weapon::style::action};

const SHIFT: u32 = 20;
const MASK: u16 = 0xfff;
const GU_FLAGS: u32 = (1 << SHIFT) - 1;
static SERIAL: AtomicU32 = AtomicU32::new(0);

pub(super) fn next_serial() -> u16 {
    SERIAL.fetch_add(1, Ordering::Relaxed) as u16 & MASK
}

pub(super) unsafe fn send(actor: u32) {
    unsafe {
        let network = read::<u32>(forge::mem::text_addr(), 0x18843f0);
        if network == 0 {
            return;
        }
        let process = gu!(0x227b3c, network, 0);
        if process != 0 && read::<u8>(process, 16) != 0 && read::<u32>(process, 36) != 0 {
            gu!(0x1ffbf8, process, actor, 0);
        }
    }
}

unsafe fn write_action(packet: u32, (group, slot): (u16, u16)) {
    unsafe {
        set(packet, 54, group);
        set(packet, 56, slot);
    }
}

pub(in crate::weapon::style) unsafe fn pack(packet: u32, actor: u32) -> bool {
    if !MODES.load(Ordering::Acquire) || actor == 0 {
        return false;
    }
    let Some(member) = party::find(actor).filter(|m| m.role == Role::Player) else {
        return false;
    };
    let current = unsafe { packet_action(packet) };
    let visible = MANAGER.with(|m| {
        let s = &m.hunters[member.index()];
        if s.owner != Some(member)
            || !s
                .pending
                .or(s.top())
                .is_some_and(|l| l.mode() && l.key() == current)
        {
            return None;
        }
        // A local-only layer never exposes a private GU slot. Preserve the
        // last visible network member, or the ordinary action beneath it.
        let public = s
            .layers
            .iter()
            .rev()
            .find(|l| l.member.packet_group != 0)
            .copied();
        Some((public, s.top().filter(|l| l.mode()).or(s.pending)?.previous))
    });
    let Some((public, previous)) = visible else {
        return false;
    };
    unsafe {
        if let Some(layer) = public {
            let flags = read::<u32>(packet, 16);
            set(
                packet,
                16,
                (flags & GU_FLAGS) | (u32::from(layer.serial) << SHIFT),
            );
            write_action(packet, (layer.member.packet_group, layer.value));
            return true;
        }
        write_action(packet, previous);
    }
    false
}

pub(in crate::weapon::style) unsafe fn sheathe_history(actor: u32) -> (u16, u16) {
    if let Some(layer) = super::mode(actor)
        && unsafe { action::current(actor) } == layer.key()
    {
        return layer.history;
    }
    unsafe { action::previous(actor) }
}

impl Transition {
    // A local-only member is invisible to peers. Refresh the sequence of the
    // highest visible member only when playback on the wire actually changes.
    pub(super) unsafe fn announce(&self) {
        if self.owner.role != Role::Player {
            return;
        }
        let live = self.with(|session| {
            if let Some(owner) = session
                .layers
                .iter_mut()
                .rev()
                .find(|l| l.member.packet_group != 0)
            {
                owner.serial = next_serial();
            }
        });
        if live.is_some() {
            unsafe { send(self.owner.actor) };
        }
    }

    fn accept(&self, serial: u16) -> bool {
        self.with(|s| {
            if let Some(last) = s.last_serial {
                let delta = serial.wrapping_sub(last) & MASK;
                if delta == 0 || delta > MASK / 2 {
                    return false;
                }
            }
            s.last_serial = Some(serial);
            true
        })
        .unwrap_or(false)
    }

    // A newer packet for a suspended group pops only the groups above it.
    // Peer playback never calls the local equipment's update or lifecycle.
    unsafe fn reveal(&self, next: Layer) -> bool {
        loop {
            let Some(old) = self.top() else {
                return false;
            };
            if ptr::eq(old.member, next.member) {
                return true;
            }
            if rank(old.member.group) <= rank(next.member.group) {
                return false;
            }
            let Some(last) = self.with(|s| s.layers.len() - 1) else {
                return false;
            };
            unsafe { self.remove(last, ExitReason::Interrupted, true) };
        }
    }
}

pub(in crate::weapon::style) unsafe fn unpack(
    packet: u32,
    actor: u32,
    index: usize,
    original: impl FnOnce() -> u32,
) -> Option<u32> {
    if !MODES.load(Ordering::Acquire) {
        return None;
    }
    unsafe { observe(index, actor) };
    let wire = unsafe { packet_action(packet) };
    let member = (wire.0 >= 0x8000)
        .then(|| MANAGER.with(|m| m.members().find(|c| c.packet_group == wire.0)))
        .flatten();
    let Some(member) = member else {
        if super::mode(actor).is_some()
            && let Some(tx) = Transition::begin(index, actor)
        {
            while let Some(old) = tx.top() {
                if unsafe { old.keeps(actor, wire) } {
                    break;
                }
                let Some(last) = tx.with(|s| s.layers.len() - 1) else {
                    break;
                };
                unsafe { tx.remove(last, ExitReason::Interrupted, true) };
            }
        }
        return None;
    };
    if !unsafe { eligible(actor) } || unsafe { read::<u8>(packet, 8) != hunter::area(actor) } {
        return Some(0);
    }
    let flags = unsafe { read::<u32>(packet, 16) };
    let Some(tx) = Transition::begin(index, actor) else {
        return Some(0);
    };
    if !tx.accept((flags >> SHIFT) as u16) {
        return Some(0);
    }
    let mut next = unsafe { Layer::new(actor, member, wire.1) };
    let running = tx.top().is_some_and(|l| ptr::eq(l.member, member));
    if running
        && next.previous == next.key()
        && let Some(receive) = member.receive
    {
        tx.with(|s| s.layers.last_mut().unwrap().value = wire.1);
        unsafe { receive(actor, wire.1) };
        return Some(0);
    }
    // Without an incremental codec a fresh serial restarts playback, e.g.
    // after a dropped exit packet. Never exit the same instance after entry.
    if running && next.previous == next.key() {
        let last = tx.with(|s| s.layers.len() - 1)?;
        unsafe { tx.remove(last, ExitReason::Interrupted, true) };
    }
    let resume = unsafe { tx.reveal(next) } && (!running || next.previous != next.key());
    if !tx.live() {
        return Some(0);
    }
    if !resume && tx.top().is_none() && unsafe { super::reserved_current(actor) } {
        next.previous = super::IDLE;
    }
    unsafe {
        write_action(packet, next.key());
        set(packet, 16, flags & GU_FLAGS);
        let mut result = 0;
        if resume {
            result = original();
            if tx.live() {
                tx.with(|s| s.layers.last_mut().unwrap().value = next.value);
                let ready = action::current(actor) == next.key()
                    && if running {
                        tx.restart(next)
                    } else {
                        tx.resume(next, false)
                    };
                if !ready {
                    tx.finish(ExitReason::Rejected);
                }
            }
        } else {
            tx.enter(next, || result = original());
        }
        set(packet, 16, flags);
        write_action(packet, wire);
        Some(result)
    }
}
