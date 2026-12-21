//! GU 282DA8 and 2B8178 share one input sample and one controller update.
//! Native dispatch retains the prologue for private actions and all climbing.
use super::{
    AUTOMATIC, ExitReason, IDLE, Layer, MANAGER, MODES, Member, Transition, action, api, change,
    clear_transient, forced, ground_input, hunter, locate, mode, party, rank, retire,
};
use crate::weapon::style::{actor_entry, routes};
use core::{ptr, sync::atomic::Ordering};
use mhgu_sdk::weapon::style::{Input, PASS, input, movement};

unsafe fn equipped(key: super::HunterKey, selected: Option<Member>) -> Option<Member> {
    let index = key.index();
    let actor = key.actor;
    unsafe { super::observe(index, actor) };
    if party::find(actor) != Some(key) {
        return None;
    }
    let (busy, current) = MANAGER.with(|m| {
        let s = &m.hunters[index];
        (s.busy, s.top())
    });
    if busy {
        return None;
    }
    if current.is_some_and(Layer::mode) || ground_input::in_controller(actor) {
        return None;
    }
    if let Some(layer) = current
        && selected.is_some_and(|member| ptr::eq(member, layer.member))
    {
        return selected;
    }
    if current.is_none() && selected.is_none() {
        return None;
    }
    let tx = Transition::begin(index, actor)?;
    if let Some(member) = selected {
        let layer = unsafe { Layer::new(actor, member, 0) };
        return unsafe { tx.enter(layer, || {}) }.then_some(member);
    }
    if current.is_some() {
        clear_transient(actor);
        unsafe { tx.remove(0, ExitReason::Replaced, true) };
    }
    None
}

unsafe fn sample_input(actor: u32, (group, slot): (u16, u16)) -> Input {
    unsafe {
        let pressed = if movement::sheathed_movement((group, slot))
            && *((actor + 10057) as *const u8) & 1 == 0
        {
            // 2A79CC saves the press in +5124 before its sprint filter
            // reduces +5112 to the dash shoulder. Recover only the extra key.
            *((actor + 5124) as *const u32)
        } else {
            u32::from(*((actor + 5112) as *const u16))
        };
        Input {
            common: *((actor + 5140) as *const [u32; 4]),
            weapon: *((actor + 5156) as *const [u32; 4]),
            stick_angle: *((actor + 5132) as *const u16),
            stick_strength: *((actor + 5136) as *const i16),
            auxiliary_pressed: pressed & input::auxiliary_shoulder_mask(),
        }
    }
}

pub(in crate::weapon::style) unsafe fn update_equipment(actor: u32, custom_id: Option<u8>) -> u32 {
    unsafe {
        let Some(key) = party::controlled(actor) else {
            return PASS;
        };
        // Lobby actors are too small for quest-only state.
        if !hunter::is_quest(actor) {
            retire(actor);
            return PASS;
        }
        let selected = actor_entry(actor);
        if let Some(id) = custom_id
            && !selected.is_some_and(|entry| entry.style.actions.contains(id))
        {
            return PASS;
        }
        let Some(owner) = equipped(key, selected.and_then(|e| e.style.controls)) else {
            return PASS;
        };
        let (group, slot) = action::current(actor);
        if action::custom(group, slot) != custom_id.is_some() {
            return PASS;
        }
        // Keep the native dispatch prologue, including priority for a forced
        // action (damage, scene transitions) or status restraint (2A98AC/2F1900),
        // before handing control to a style.
        if *((actor + 9493) as *const u8) & 4 != 0
            || (custom_id.is_none() && hunter::is_restrained(actor))
        {
            return PASS;
        }
        if group == 1
            && let Some(entry) = selected
            && let Some(finish) = entry.rules().and_then(|rules| rules.ground_motion)
        {
            routes::finish_ground_motion(actor, entry.style, slot, finish);
        }
        *((actor + 9472) as *mut u32) &= !1;
        let input = sample_input(actor, (group, slot));
        let result = ground_input::during_controller(actor, || (owner.update)(actor, &input));
        if party::find(actor) != Some(key) {
            return 0;
        }
        if result == PASS {
            let (group, slot) = action::current(actor);
            if action::custom(group, slot) {
                // Keep nested dispatch away from the stock weapon tables.
                return 0;
            }
        }
        result
    }
}

pub(in crate::weapon::style) unsafe fn before_dispatch(actor: u32) {
    if !MODES.load(Ordering::Acquire) || actor == 0 || ground_input::in_controller(actor) {
        return;
    }
    let controlled = party::controlled(actor);
    let top = mode(actor);
    if top.is_none() && (controlled.is_none() || !AUTOMATIC.load(Ordering::Acquire)) {
        return;
    }
    if !unsafe { hunter::is_quest(actor) } {
        unsafe { retire(actor) };
        return;
    }
    let Some(index) = controlled.map(|m| m.index()).or_else(|| locate(actor)) else {
        return;
    };
    let Some(tx) = Transition::begin(index, actor) else {
        return;
    };
    if let Some(current) = top {
        unsafe { tx.prune() };
        if !tx.live() {
            return;
        }
        if let Some(reason) = unsafe { current.interruption(actor) } {
            unsafe { tx.finish(reason) };
            return;
        }
        if !unsafe { current.matches(actor, tx.peer()) } {
            unsafe { tx.finish(ExitReason::Ineligible) };
        }
    }
    if controlled.is_none()
        || !AUTOMATIC.load(Ordering::Acquire)
        || !tx.live()
        || !unsafe { hunter::is_alive(actor) }
        || unsafe { forced(actor) }
    {
        return;
    }
    let (group, slot) = unsafe { action::current(actor) };
    if routes::climbing(group, slot) {
        return;
    }
    // The registry is sorted once, not on every frame. Selection is local;
    // the wire identity, never the receiver's environment, selects peer modes.
    let count = MANAGER.with(|m| m.groups.len());
    for i in 0..count {
        let group = MANAGER.with(|m| m.groups[i].definition);
        let owner = tx.top();
        if group.priority == 0 || owner.is_some_and(|l| rank(l.member.group) > rank(group)) {
            break;
        }
        let Some(select) = group.select else {
            continue;
        };
        let running = owner.filter(|l| l.member.group.id == group.id);
        if running.is_none() && group.matches.is_some_and(|test| !unsafe { test(actor) }) {
            continue;
        }
        if !tx.live() {
            return;
        }
        let mut value = 0;
        let id = unsafe { select(actor, &mut value) };
        if !tx.live() {
            return;
        }
        if running.is_some_and(|l| l.member.id == id) {
            break;
        }
        let next = MANAGER.with(|m| m.groups[i].members.iter().copied().find(|c| c.id == id));
        if let Some(member) = next
            && unsafe { tx.start(member, value) }
        {
            break;
        }
        if !tx.live() {
            return;
        }
    }
}

pub(in crate::weapon::style) unsafe fn after_change(actor: u32) {
    if !ground_input::in_controller(actor)
        && let Some(owner) = mode(actor)
        && let Some(tx) = locate(actor).and_then(|index| Transition::begin(index, actor))
        && let Some(reason) = unsafe { owner.interruption(actor) }
    {
        unsafe { tx.finish(reason) };
    }
}

pub(in crate::weapon::style) unsafe fn update_mode(actor: u32, private: bool) -> u32 {
    let Some(owner) = mode(actor) else {
        if private
            && !MANAGER.with(|m| {
                m.hunters
                    .iter()
                    .any(|s| s.owner.is_some_and(|key| key.actor == actor) && s.busy)
            })
        {
            unsafe { change(actor, IDLE, false) };
        }
        return PASS;
    };
    if ground_input::in_controller(actor) {
        return 0;
    }
    let Some(index) = locate(actor) else {
        return PASS;
    };
    if MANAGER.with(|m| m.hunters[index].busy) {
        return 0;
    }
    let current = unsafe { action::current(actor) };
    if (current == owner.key()) != private {
        return PASS;
    }
    if let Some(reason) = unsafe { owner.interruption(actor) } {
        if let Some(tx) = Transition::begin(index, actor) {
            unsafe { tx.finish(reason) };
        }
        return PASS;
    }
    let Some(key) = party::find(actor) else {
        return PASS;
    };
    let input = if key.role.controlled() {
        unsafe { sample_input(actor, current) }
    } else {
        Input {
            common: [0; 4],
            weapon: [0; 4],
            stick_angle: 0,
            stick_strength: 0,
            auxiliary_pressed: 0,
        }
    };
    let result =
        ground_input::during_controller(actor, || unsafe { (owner.member.update)(actor, &input) });
    if party::find(actor) != Some(key)
        || !mode(actor).is_some_and(|l| ptr::eq(l.member, owner.member))
    {
        return 0;
    }
    let Some(tx) = Transition::begin(index, actor) else {
        return 0;
    };
    if let Some(reason) = unsafe { owner.interruption(actor) } {
        unsafe { tx.finish(reason) };
    } else if result == api::FINISH {
        unsafe { tx.finish(ExitReason::Finished) };
    } else if result == api::RETURN_TO_SLOT {
        if !private {
            unsafe { change(actor, owner.key(), false) };
            if tx.live() && unsafe { action::current(actor) } == owner.key() {
                if !unsafe { tx.restart(owner) } {
                    unsafe { tx.finish(ExitReason::Rejected) };
                } else if owner.member.packet_group != 0 {
                    unsafe { tx.announce() };
                }
            }
        }
    } else {
        return result;
    }
    0
}
