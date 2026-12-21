//! Commit, suspend and unwind group members with no locks across callbacks.
use super::{
    ExitReason, GroupEvent, IDLE, Layer, Member, Transition, action, change, clear_transient,
    eligible, forced, rank, reserved_current,
};
use crate::{gu::set, weapon::style::equipped_entry};
use core::ptr;

impl Transition {
    pub(super) unsafe fn remove(
        &self,
        index: usize,
        reason: ExitReason,
        leave: bool,
    ) -> Option<Layer> {
        let (removed, visible) = self.with(|s| {
            let removed = s.layers.remove(index);
            let visible = removed.member.packet_group != 0
                && index < s.layers.len()
                && s.layers[index..]
                    .iter()
                    .all(|layer| layer.member.packet_group == 0);
            (removed, visible)
        })?;
        unsafe { removed.stop(self.owner.actor, reason, leave) };
        if visible {
            unsafe { self.announce() };
        }
        if !removed.mode() && self.live() {
            let (group, slot) = unsafe { action::current(self.owner.actor) };
            if action::custom(group, slot) {
                unsafe { action::finish_weapon_state(self.owner.actor) };
            }
        }
        Some(removed)
    }

    unsafe fn suspend(&self, current: Layer) {
        if !self.peer() {
            clear_transient(self.owner.actor);
        }
        if let Some(suspend) = current.member.suspend {
            unsafe { suspend(self.owner.actor) };
        }
        if self.live() {
            unsafe { current.notify(self.owner.actor, GroupEvent::Suspend) };
        }
    }

    // All fallible work happens before the old controller is suspended. No
    // observer sees a half-started member and a failed entry sends no packet.
    pub(super) unsafe fn enter(&self, mut next: Layer, request: impl FnOnce()) -> bool {
        let actor = self.owner.actor;
        let old = self.top();
        let same = old.is_some_and(|l| l.member.group.id == next.member.group.id);
        if self.with(|s| s.pending = Some(next)).is_none() {
            return false;
        }
        request();
        if !self.live() {
            return false;
        }
        let accepted = (!next.mode()
            || unsafe { eligible(actor) && action::current(actor) == next.key() })
            && next
                .member
                .enter
                .is_none_or(|enter| unsafe { enter(actor, self.peer(), next.value) });
        if !self.live() {
            return false;
        }
        if !accepted
            || (next.mode() && unsafe { !eligible(actor) || action::current(actor) != next.key() })
        {
            self.with(|s| s.pending = None);
            unsafe { next.stop(actor, ExitReason::Rejected, false) };
            if next.mode() && self.live() && unsafe { action::current(actor) } == next.key() {
                unsafe {
                    change(actor, next.previous, false);
                    if self.live() && action::current(actor) == next.previous {
                        set(actor, 9480, next.history.0);
                        set(actor, 9484, next.history.1);
                    }
                }
            }
            return false;
        }
        if let Some(current) = old {
            if current.mode() && next.previous == current.key() {
                // Remember the ordinary action independently of lower layers:
                // a local-only member can outlive the one it suspended.
                next.previous = current.previous;
                next.history = current.history;
            }
            if same || !next.mode() {
                if !self.peer() {
                    clear_transient(actor);
                }
                let Some(last) = self.with(|s| s.layers.len() - 1) else {
                    return false;
                };
                unsafe { self.remove(last, ExitReason::Replaced, !same) };
            } else {
                unsafe { self.suspend(current) };
            }
        }
        if self
            .with(|s| {
                s.pending = None;
                s.layers.push(next);
            })
            .is_none()
        {
            return false;
        }
        if !same {
            unsafe { next.notify(actor, GroupEvent::Enter) };
        }
        if next.member.packet_group != 0
            || (same && old.is_some_and(|l| l.member.packet_group != 0))
        {
            unsafe { self.announce() };
        }
        self.live()
    }

    pub(super) unsafe fn start(&self, member: Member, value: u16) -> bool {
        if let Some(current) = self.top()
            && (ptr::eq(current.member, member) || rank(current.member.group) > rank(member.group))
        {
            return false;
        }
        let next = unsafe { Layer::new(self.owner.actor, member, value) };
        unsafe { self.enter(next, || change(self.owner.actor, next.key(), false)) }
    }

    // A paused group can expire before the current owner does. Removing it
    // here never changes the running member or restarts its native action.
    pub(super) unsafe fn prune(&self) {
        if self.peer() {
            return;
        }
        let Some(depth) = self.with(|s| s.layers.len()) else {
            return;
        };
        for i in (0..depth.saturating_sub(1)).rev() {
            let Some(layer) = self.with(|s| s.layers[i]) else {
                return;
            };
            if !layer.mode() {
                let equipped =
                    unsafe { equipped_entry(self.owner.actor) }.and_then(|e| e.style.controls);
                if !equipped.is_some_and(|m| ptr::eq(m, layer.member)) {
                    unsafe { self.remove(i, ExitReason::Replaced, true) };
                }
            } else if !unsafe { layer.matches(self.owner.actor, self.peer()) } {
                unsafe { self.remove(i, ExitReason::Ineligible, true) };
            }
        }
    }

    pub(super) unsafe fn resume(&self, layer: Layer, restore_slot: bool) -> bool {
        let actor = self.owner.actor;
        if layer.mode() && restore_slot {
            unsafe { change(actor, layer.key(), false) };
            if !self.live() || unsafe { action::current(actor) } != layer.key() {
                return false;
            }
        }
        if !unsafe { self.restart(layer) } {
            return false;
        }
        unsafe { layer.notify(actor, GroupEvent::Resume) };
        self.live()
    }

    // Returning from a retained GU action restarts the member's pose, but
    // does not resume the group: it never relinquished control.
    pub(super) unsafe fn restart(&self, layer: Layer) -> bool {
        if !self.live() {
            return false;
        }
        let actor = self.owner.actor;
        if let Some(resume) = layer.member.resume
            && !unsafe { resume(actor, self.peer(), layer.value) }
        {
            return false;
        }
        if !self.live() {
            return false;
        }
        if layer.mode() && unsafe { layer.interruption(actor) }.is_some() {
            return false;
        }
        true
    }

    pub(super) unsafe fn finish(&self, reason: ExitReason) {
        let actor = self.owner.actor;
        let Some(current) = self.top() else {
            return;
        };
        let mut broadcast = false;
        let mut restore = unsafe { action::current(actor) } == current.key();
        let mut cause = reason;
        // Forced/native actions must never be overwritten by a resumed mode.
        // If a resume fails, discard just that member and try the next one.
        loop {
            let Some(last) = self.with(|s| s.layers.len() - 1) else {
                return;
            };
            let Some(removed) = (unsafe { self.remove(last, cause, true) }) else {
                return;
            };
            broadcast |= self.owner.role == super::Role::Player && removed.member.packet_group != 0;
            if !self.live() {
                return;
            }
            let next = self.top();
            if !next.is_some_and(Layer::mode) && restore {
                unsafe { change(actor, IDLE, broadcast) };
                if !self.live() {
                    return;
                }
            }
            let Some(layer) = next else {
                return;
            };
            if !layer.mode()
                && !unsafe { equipped_entry(actor) }
                    .and_then(|entry| entry.style.controls)
                    .is_some_and(|member| ptr::eq(member, layer.member))
            {
                cause = ExitReason::Replaced;
                restore = false;
                continue;
            }
            if layer.mode() {
                if matches!(reason, ExitReason::AreaChanged | ExitReason::Fainted)
                    || unsafe { forced(actor) }
                    || (!restore && !unsafe { layer.keeps(actor, action::current(actor)) })
                {
                    cause = reason;
                    continue;
                }
                if !unsafe { layer.matches(actor, self.peer()) } {
                    cause = ExitReason::Ineligible;
                    continue;
                }
            }
            if unsafe { self.resume(layer, restore) } {
                if layer.mode() && restore && broadcast {
                    unsafe { self.announce() };
                }
                return;
            }
            if !self.live() {
                return;
            }
            restore = layer.mode() && unsafe { reserved_current(actor) };
            cause = ExitReason::Rejected;
        }
    }
}
