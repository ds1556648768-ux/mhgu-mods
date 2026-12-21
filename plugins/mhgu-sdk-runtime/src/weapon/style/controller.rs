//! One control owner per hunter. Only the manager mutates the group stack.
//! GU calls and content callbacks always run outside the manager lock.
use super::{attack, deflection, ground_input, guard, hunter, local_hunter};
use crate::{
    gu::{gu, read},
    weapon::party,
};
use alloc::vec::Vec;
use core::{
    cmp::Reverse,
    ptr,
    sync::atomic::{AtomicBool, Ordering},
};
use mhgu_sdk::hunter::party::{Member as HunterKey, Role};
use mhgu_sdk::{
    sync::Shared,
    weapon::{
        controller::{
            self as api, ControllerGroup, ExitReason, GroupEvent, HunterController, Service,
        },
        style::{action, remote::PLAYER_COUNT},
    },
};

mod frame;
mod network;
mod transition;
pub(super) use frame::{after_change, before_dispatch, update_equipment, update_mode};
pub(super) use network::{pack, sheathe_history, unpack};

type Member = &'static HunterController;
type Group = &'static ControllerGroup;
type Action = (u16, u16);
const IDLE: Action = (1, 0);
// GU 2AB670 skips its synchronous netPlAction send when bit 1 is set.
const NO_SEND: u32 = 2;

struct RegisteredGroup {
    definition: Group,
    members: Vec<Member>,
}

fn rank(group: Group) -> (u32, Reverse<u32>) {
    (group.priority, Reverse(group.id))
}

impl RegisteredGroup {
    // NROs may have separate copies of the same immutable group definition.
    fn agrees(&self, other: Group) -> bool {
        let group = self.definition;
        group.priority == other.priority
            && group.matches.map(|f| f as usize) == other.matches.map(|f| f as usize)
            && group.select.map(|f| f as usize) == other.select.map(|f| f as usize)
            && group.notify.map(|f| f as usize) == other.notify.map(|f| f as usize)
    }
}

struct ControllerManager {
    groups: Vec<RegisteredGroup>,
    hunters: [Session; PLAYER_COUNT],
}

static MANAGER: Shared<ControllerManager> = Shared::new(ControllerManager {
    groups: Vec::new(),
    hunters: [const { Session::new() }; PLAYER_COUNT],
});
// On installations with equipment only, no mode lookups on the hot GU paths.
static MODES: AtomicBool = AtomicBool::new(false);
static AUTOMATIC: AtomicBool = AtomicBool::new(false);

impl ControllerManager {
    fn members(&self) -> impl Iterator<Item = Member> + '_ {
        self.groups.iter().flat_map(|g| g.members.iter().copied())
    }

    fn register(&mut self, member: Member) -> bool {
        let group = member.group;
        if group.id == 0 || member.id == 0 {
            return false;
        }
        if member.slot != 0
            && self.members().any(|old| {
                old.slot == member.slot
                    || (member.packet_group != 0 && old.packet_group == member.packet_group)
            })
        {
            return false;
        }
        if let Some(found) = self.groups.iter_mut().find(|g| g.definition.id == group.id) {
            if !found.agrees(group) || found.members.iter().any(|m| m.id == member.id) {
                return false;
            }
            found.members.push(member);
        } else {
            let at = self
                .groups
                .partition_point(|g| rank(g.definition) > rank(group));
            self.groups.insert(
                at,
                RegisteredGroup {
                    definition: group,
                    members: alloc::vec![member],
                },
            );
        }
        if group.select.is_some() {
            AUTOMATIC.store(true, Ordering::Release);
        }
        if member.slot != 0 {
            MODES.store(true, Ordering::Release);
        }
        true
    }
}

pub(super) fn register_equipment(member: Member, id: u32) -> bool {
    member.id == id
        && member.group.priority == 0
        && member.group.select.is_none()
        && member.group.matches.is_none()
        && member.slot == 0
        && member.packet_group == 0
        && member.keep_native.is_none()
        && member.receive.is_none()
        && MANAGER.with(|manager| manager.register(member))
}

unsafe extern "C" fn register(member: Member) -> bool {
    member.group.priority != 0
        && member.slot > action::FIRST + u8::MAX as u16
        && (member.packet_group == 0 || member.packet_group >= 0x8000)
        && (member.receive.is_none() || member.packet_group != 0)
        && MANAGER.with(|manager| manager.register(member))
}

pub(super) fn reserved(group: u16, slot: u16) -> bool {
    group == action::GROUP
        && slot > action::FIRST + u8::MAX as u16
        && MODES.load(Ordering::Acquire)
        && MANAGER.with(|m| m.members().any(|c| c.slot == slot))
}

#[derive(Clone, Copy)]
struct Layer {
    member: Member,
    area: u8,
    value: u16,
    serial: u16,
    previous: Action,
    history: Action,
}

impl Layer {
    fn key(self) -> Action {
        (action::GROUP, self.member.slot)
    }

    fn mode(self) -> bool {
        self.member.slot != 0
    }

    unsafe fn matches(self, actor: u32, peer: bool) -> bool {
        peer || self
            .member
            .group
            .matches
            .is_none_or(|test| unsafe { test(actor) })
    }

    unsafe fn keeps(self, actor: u32, current: Action) -> bool {
        current == self.key()
            || (!action::custom(current.0, current.1)
                && !reserved(current.0, current.1)
                && self
                    .member
                    .keep_native
                    .is_some_and(|keep| unsafe { keep(actor, current.0, current.1) }))
    }

    unsafe fn notify(self, actor: u32, event: GroupEvent) {
        if let Some(notify) = self.member.group.notify {
            unsafe { notify(actor, event) };
        }
    }

    unsafe fn stop(self, actor: u32, reason: ExitReason, leaving_group: bool) {
        unsafe { (self.member.exit)(actor, reason) };
        if leaving_group {
            unsafe { self.notify(actor, GroupEvent::Exit) };
        }
    }
}

struct Session {
    owner: Option<HunterKey>,
    generation: u32,
    busy: bool,
    // Strictly increasing priority. A group occurs at most once.
    layers: Vec<Layer>,
    pending: Option<Layer>,
    last_serial: Option<u16>,
}

impl Session {
    const fn new() -> Self {
        Self {
            owner: None,
            generation: 0,
            busy: false,
            layers: Vec::new(),
            pending: None,
            last_serial: None,
        }
    }

    fn top(&self) -> Option<Layer> {
        self.layers.last().copied()
    }
}

fn locate(actor: u32) -> Option<usize> {
    if actor == 0 {
        return None;
    }
    MANAGER.with(|m| {
        m.hunters
            .iter()
            .position(|h| h.owner.is_some_and(|m| m.actor == actor))
    })
}

fn mode(actor: u32) -> Option<Layer> {
    if actor == 0 || !MODES.load(Ordering::Acquire) {
        return None;
    }
    current_layer(actor).filter(|layer| layer.mode())
}

fn current_layer(actor: u32) -> Option<Layer> {
    let key = party::find(actor)?;
    MANAGER.with(|m| {
        let s = &m.hunters[key.index()];
        (s.owner == Some(key)).then(|| s.top()).flatten()
    })
}

pub(super) fn active_mode(actor: u32) -> Option<Member> {
    mode(actor).map(|l| l.member)
}

pub(super) fn mode_active(actor: u32) -> bool {
    active_mode(actor).is_some()
}

// Combat hooks also receive non-hunter owners. Only inspect known sessions.
pub(super) fn active(actor: u32) -> Option<Member> {
    current_layer(actor).map(|l| l.member)
}

// The first pad sample or camera tick can precede dispatch and session entry.
pub(super) unsafe fn input_owner(actor: u32) -> Option<Member> {
    party::controlled(actor)?;
    active_mode(actor).or_else(|| unsafe { super::equipped_entry(actor) }?.style.controls)
}

pub(super) unsafe fn camera_owner(actor: u32) -> Option<Member> {
    if actor == 0 || actor != unsafe { local_hunter() } {
        return None;
    }
    unsafe { input_owner(actor) }
}

pub(super) fn player_mode_active() -> bool {
    MODES.load(Ordering::Acquire) && mode_active(unsafe { local_hunter() })
}

pub(super) fn owns(actor: u32, group: u16, slot: u16) -> bool {
    let Some(key) = party::find(actor) else {
        return false;
    };
    MANAGER.with(|m| {
        let s = &m.hunters[key.index()];
        s.owner == Some(key)
            && [s.pending, s.top()]
                .into_iter()
                .flatten()
                .any(|l| l.key() == (group, slot))
    })
}

pub(super) unsafe fn owns_motion(actor: u32) -> bool {
    if !MODES.load(Ordering::Acquire) {
        return false;
    }
    let Some(key) = party::find(actor) else {
        return false;
    };
    MANAGER.with(|m| {
        let s = &m.hunters[key.index()];
        s.owner == Some(key)
            && (s.top().is_some_and(Layer::mode)
                || s.pending
                    .is_some_and(|p| p.key() == unsafe { action::current(actor) }))
    })
}

fn clear_transient(actor: u32) {
    ground_input::clear(actor);
    deflection::clear(actor);
    attack::clear(actor);
    guard::clear(actor);
}

unsafe fn change(actor: u32, key: Action, broadcast: bool) {
    let flags = if broadcast { 0 } else { NO_SEND };
    unsafe { gu!(0x2ab670, actor, key.0.into(), key.1.into(), flags) };
}

unsafe fn forced(actor: u32) -> bool {
    unsafe { read::<u8>(actor, 9493) & 4 != 0 || hunter::is_restrained(actor) }
}

unsafe fn eligible(actor: u32) -> bool {
    unsafe { actor != 0 && hunter::is_quest(actor) && hunter::is_alive(actor) && !forced(actor) }
}

// Reentrant GU hooks can retire an actor or recycle its address. A transition
// may only commit into the exact generation in which it began.
struct Transition {
    owner: HunterKey,
    generation: u32,
}

impl Drop for Transition {
    fn drop(&mut self) {
        self.with(|s| s.busy = false);
    }
}

impl Transition {
    fn begin(index: usize, actor: u32) -> Option<Self> {
        let owner = party::find(actor).filter(|m| m.index() == index)?;
        unsafe { observe(index, actor) };
        // Roster compaction can move an address before the next local poll.
        if let Some(previous) = locate(actor).filter(|&old| old != index) {
            unsafe { retire_slot(previous) };
        }
        if party::find(actor) != Some(owner) {
            return None;
        }
        MANAGER.with(|m| {
            let s = &mut m.hunters[index];
            if s.busy {
                return None;
            }
            s.owner = Some(owner);
            s.busy = true;
            Some(Self {
                owner,
                generation: s.generation,
            })
        })
    }

    fn peer(&self) -> bool {
        self.owner.role == Role::Remote
    }

    fn with<T>(&self, f: impl FnOnce(&mut Session) -> T) -> Option<T> {
        MANAGER.with(|m| {
            let s = &mut m.hunters[self.owner.index()];
            (s.owner == Some(self.owner) && s.generation == self.generation).then(|| f(s))
        })
    }

    fn live(&self) -> bool {
        self.with(|_| ()).is_some() && party::find(self.owner.actor) == Some(self.owner)
    }

    fn top(&self) -> Option<Layer> {
        self.with(|s| s.top()).flatten()
    }
}

impl Layer {
    unsafe fn new(actor: u32, member: Member, value: u16) -> Self {
        Self {
            member,
            value,
            serial: 0,
            area: unsafe { hunter::area(actor) },
            previous: unsafe { action::current(actor) },
            history: unsafe { action::previous(actor) },
        }
    }

    unsafe fn interruption(self, actor: u32) -> Option<ExitReason> {
        unsafe {
            if !hunter::is_alive(actor) {
                Some(ExitReason::Fainted)
            } else if hunter::area(actor) != self.area {
                Some(ExitReason::AreaChanged)
            } else if forced(actor) || !self.keeps(actor, action::current(actor)) {
                Some(ExitReason::Interrupted)
            } else {
                None
            }
        }
    }
}

unsafe fn reserved_current(actor: u32) -> bool {
    let (group, slot) = unsafe { action::current(actor) };
    reserved(group, slot)
}

unsafe extern "C" fn start(member: Member, actor: u32, value: u16) -> bool {
    let Some(owner) = party::controlled(actor) else {
        return false;
    };
    if !unsafe { eligible(actor) }
        || ground_input::in_controller(actor)
        || member.slot == 0
        || !MANAGER.with(|m| m.members().any(|c| ptr::eq(c, member)))
    {
        return false;
    }
    let (group, slot) = unsafe { action::current(actor) };
    if super::routes::climbing(group, slot) {
        return false;
    }
    let Some(tx) = Transition::begin(owner.index(), actor) else {
        return false;
    };
    if member
        .group
        .matches
        .is_some_and(|test| !unsafe { test(actor) })
    {
        return false;
    }
    tx.live() && unsafe { tx.start(member, value) }
}

unsafe extern "C" fn release(member: Member, actor: u32) {
    if member.slot == 0 || ground_input::in_controller(actor) {
        return;
    }
    let Some(tx) = locate(actor).and_then(|index| Transition::begin(index, actor)) else {
        return;
    };
    let Some((index, top)) = tx
        .with(|s| {
            s.layers
                .iter()
                .position(|l| ptr::eq(l.member, member))
                .map(|i| (i, i + 1 == s.layers.len()))
        })
        .flatten()
    else {
        return;
    };
    if top {
        unsafe {
            tx.prune();
            tx.finish(ExitReason::Finished);
        }
    } else {
        unsafe { tx.remove(index, ExitReason::Finished, true) };
    }
}

unsafe extern "C" fn sync(member: Member, actor: u32, value: u16) -> bool {
    if actor == 0
        || member.receive.is_none()
        || member.packet_group == 0
        || !mode(actor).is_some_and(|l| ptr::eq(l.member, member))
        || unsafe { action::current(actor) } != (action::GROUP, member.slot)
    {
        return false;
    }
    let Some(owner) = party::find(actor).filter(|m| m.role == Role::Player) else {
        return false;
    };
    let changed = MANAGER.with(|m| {
        let s = &mut m.hunters[owner.index()];
        if s.owner != Some(owner) || s.busy {
            return false;
        }
        let Some(top) = s.layers.last_mut() else {
            return false;
        };
        if top.value == value {
            return false;
        }
        top.value = value;
        top.serial = network::next_serial();
        true
    });
    if changed {
        unsafe { network::send(actor) };
    }
    changed
}

pub(super) unsafe fn observe(index: usize, actor: u32) {
    let old = MANAGER.with(|m| m.hunters[index].owner);
    if old.is_some_and(|key| key.actor != actor || party::find(actor) != Some(key)) {
        unsafe { retire_slot(index) };
    }
}

pub(in crate::weapon) unsafe fn retire(actor: u32) {
    if let Some(index) = locate(actor) {
        unsafe { retire_slot(index) };
    } else if actor != 0 {
        clear_transient(actor);
    }
}

pub(in crate::weapon) unsafe fn reset() {
    for index in 0..PLAYER_COUNT {
        unsafe { retire_slot(index) };
    }
}

pub(in crate::weapon) unsafe fn remove_player(_manager: u32, index: usize) {
    if index < PLAYER_COUNT {
        unsafe { retire_slot(index) };
    }
}

unsafe fn retire_slot(index: usize) {
    let session = MANAGER.with(|m| {
        let old = &mut m.hunters[index];
        let next = Session {
            generation: old.generation.wrapping_add(1),
            ..Session::new()
        };
        core::mem::replace(old, next)
    });
    let Some(owner) = session.owner else {
        return;
    };
    clear_transient(owner.actor);
    if let Some(pending) = session.pending {
        unsafe { pending.stop(owner.actor, ExitReason::Retired, false) };
    }
    for layer in session.layers.iter().rev() {
        unsafe { layer.stop(owner.actor, ExitReason::Retired, true) };
    }
}

#[forge::hook(offset = 0x2b2928)]
unsafe fn destroy_hunter(actor: u32) -> u32 {
    unsafe { retire(actor) };
    party::retire(actor);
    original!(actor)
}

pub(super) fn install(base: u32) {
    static API: Service = Service {
        register,
        start,
        release,
        sync,
    };
    if unsafe { api::publish(&API) } {
        forge::install_hook!(base, destroy_hunter);
    }
}
