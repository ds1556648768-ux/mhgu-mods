//! Quest hunter identity and control. All slots use GU's live manager order.
//! The player owns presentation and transmission. Simulated members run local
//! commands without acquiring the player's native flag. Remote members replay.
use super::Hunter;
use crate::{service, sync::Shared, weapon::EquipmentId};
use core::sync::atomic::{AtomicPtr, Ordering};

pub const PLAYER_COUNT: usize = 4;

#[derive(Clone, Copy, Default, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Role {
    #[default]
    Remote,
    Player,
    Simulated,
}

impl Role {
    pub fn controlled(self) -> bool {
        self != Self::Remote
    }
}

/// A value key, not a borrowed actor. The same address can be recycled.
#[derive(Clone, Copy, Default, Debug, Eq, PartialEq)]
#[repr(C)]
pub struct Member {
    pub actor: u32,
    pub generation: u32,
    pub slot: u8,
    pub role: Role,
}

impl Member {
    pub fn index(self) -> usize {
        usize::from(self.slot)
    }

    pub fn current(self) -> bool {
        member(self.actor) == Some(self)
    }

    /// # Safety
    /// Use on the game thread within this callback, before any retirement.
    pub unsafe fn hunter(&self) -> Option<Hunter<'_>> {
        self.current()
            .then(|| unsafe { Hunter::from_raw(self.actor) })
            .flatten()
    }

    /// Information from the actual quest equipment, including SDK identities.
    pub fn loadout(self) -> Option<Loadout> {
        let mut value = Loadout::default();
        let api = api()?;
        (api.loadout)(&self, &mut value).then_some(value)
    }

    /// Active registered weapon style, suppressed while a higher-priority
    /// controller owns this hunter. Stock styles have no registry ID.
    pub fn style(self) -> Option<u32> {
        let id = (api()?.style)(&self);
        (id != 0).then_some(id)
    }

    /// Optional world-space target supplied by this member's input provider.
    pub fn aim(self) -> Option<[f32; 3]> {
        let mut point = [0.; 3];
        (api()?.aim)(&self, &mut point).then_some(point)
    }
}

#[derive(Clone, Copy, Default, Debug)]
#[repr(C)]
pub struct Loadout {
    /// GU type or independent WeaponId (without the registry's style-key bit).
    pub weapon: u16,
    /// GU cEquip weapon record number (+30, one-based) or a full SDK EquipmentId.
    pub equipment: u16,
    /// Registered style ID, or the native 0..=5 style.
    pub style: u16,
    pub upgrade: u16,
}

/// Only valid for the current game-thread callback.
#[repr(C)]
#[derive(Default)]
pub struct Roster {
    #[doc(hidden)]
    pub slots: [Member; PLAYER_COUNT],
    #[doc(hidden)]
    pub player: u32,
}

impl Roster {
    /// # Safety
    /// Call on GU's game thread. Do not retain across calls into the engine.
    pub unsafe fn current() -> Option<Self> {
        let mut roster = Self::default();
        if let Some(service) = unsafe { service_unchecked() } {
            (service.snapshot)(&mut roster);
        } else {
            let manager = unsafe { super::manager() }?;
            roster.player = unsafe { super::local_in(manager) };
            for (i, slot) in roster.slots.iter_mut().enumerate() {
                let actor = unsafe { ((manager + 28) as *const u32).add(i).read() };
                *slot = Member {
                    actor,
                    generation: 0,
                    slot: i as u8,
                    role: if actor == roster.player {
                        Role::Player
                    } else {
                        Role::Remote
                    },
                };
            }
        }
        (roster.player != 0 && unsafe { super::is_quest(roster.player) }).then_some(roster)
    }

    /// The single GU player, which can occupy any slot.
    pub fn local(&self) -> u32 {
        self.player
    }

    pub fn get(&self, index: usize) -> Option<Member> {
        self.slots.get(index).copied().filter(|s| s.actor != 0)
    }

    pub fn iter(&self) -> impl Iterator<Item = Member> + '_ {
        self.slots.iter().copied().filter(|s| s.actor != 0)
    }

    pub fn find(&self, actor: u32) -> Option<Member> {
        self.iter().find(|m| m.actor == actor)
    }

    pub fn peer(&self, index: usize) -> Option<u32> {
        self.get(index)
            .filter(|s| s.role == Role::Remote)
            .map(|s| s.actor)
    }

    pub fn peer_index(&self, actor: u32) -> Option<usize> {
        self.find(actor)
            .filter(|s| s.role == Role::Remote)
            .map(Member::index)
    }
}

/// Fresh sample for one simulated hunter. Supply buttons in GU's translated
/// layout. GU filters the edges, then resolves common and weapon commands.
/// Command banks can also be submitted directly, independently of buttons.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Sample {
    pub held: u16,
    /// Absolute world yaw, in GU turns (65536 units per turn).
    pub yaw: u16,
    pub strength: u16,
    pub has_aim: u16,
    pub aim: [f32; 3],
    pub common: [u32; 4],
    pub weapon: [u32; 4],
    /// Low three bits request Hunter Arts I, II and III (GU gestures 64..66).
    /// The engine still checks the equipped Art and charge.
    pub arts: u32,
}

impl Sample {
    pub fn press(&mut self, button: crate::weapon::style::input::PadButton) {
        self.held |= button as u16;
    }

    pub fn aim_at(&mut self, target: [f32; 3]) {
        self.aim = target;
        self.has_aim = 1;
    }
}

pub type Poll = unsafe extern "C" fn(&Member, &mut Sample);

/// One-shot binding to the matching live manager, quest slot and source
/// cEquip. Zero equipment keeps the native weapon already in the record.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Simulation {
    pub equipment: u16,
    pub upgrade: u16,
    pub jewels: [u16; 3],
    /// Zero keeps the GU style in cEquip, or the independent weapon's style.
    pub style: u16,
    pub poll: Option<Poll>,
}

impl Simulation {
    pub fn with_equipment(mut self, id: EquipmentId, upgrade: u16) -> Self {
        self.equipment = id.get();
        self.upgrade = upgrade;
        self
    }

    /// Reserve the next GU 275A68 creation for this slot. Returns a ticket
    /// that can cancel an unused reservation. GU still owns actor creation.
    ///
    /// # Safety
    /// Use a ready, unoccupied GU quest record for this slot on the game
    /// thread. Keep the provider resident until retirement and cancel an
    /// unused ticket if the caller abandons creation.
    pub unsafe fn prepare(&self, slot: u8, source: u32) -> Option<Ticket> {
        let id = unsafe { (api()?.prepare)(u32::from(slot), source, self) };
        (id != 0).then_some(Ticket(id))
    }

    /// Populate a vacant, unprepared GU quest record from another live
    /// hunter's native equipment. SDK equipment and style are explicit here.
    /// Does not change the template, its inventory or character preferences.
    ///
    /// # Safety
    /// Same lifetime and game-thread requirements as [Self::prepare]. Only
    /// use during quest setup, after GU has populated the network slots.
    pub unsafe fn prepare_from(&self, slot: u8, template: Member) -> Option<Ticket> {
        let id = unsafe { (api()?.prepare_from)(u32::from(slot), &template, self) };
        (id != 0).then_some(Ticket(id))
    }
}

#[must_use = "let GU create the hunter, call spawn, or cancel the reservation"]
#[derive(Clone, Copy)]
pub struct Ticket(u32);
impl Ticket {
    /// Create the reserved actor immediately with GU's quest factory. Skip
    /// this call when GU or a companion plugin will perform the creation.
    ///
    /// # Safety
    /// Use on the game thread at the same point GU accepts 274CF0(slot, 0).
    /// The caller owns further quest setup (placement, initialization, AI).
    pub unsafe fn spawn(self) -> Option<Member> {
        let mut key = Member::default();
        unsafe { (api()?.spawn)(self.0, &mut key) }.then_some(key)
    }

    pub fn cancel(self) -> bool {
        api().is_some_and(|a| (a.cancel)(self.0))
    }
}

/// Native quest record, never the player's inventory. The slot must be ready.
pub fn quest_equipment(slot: u8) -> Option<u32> {
    let record = (api()?.equipment)(u32::from(slot));
    (record != 0).then_some(record)
}

/// Resolve only live roster identities. No access to arbitrary actor memory.
pub fn member(actor: u32) -> Option<Member> {
    if actor == 0 {
        return None;
    }
    let mut m = Member::default();
    (api()?.member)(actor, &mut m).then_some(m)
}

/// For native weapon hooks which may also be called for another style,
/// another equipment group, or a remote playback of the same weapon.
pub fn controls_style(actor: u32, id: u32) -> bool {
    member(actor).is_some_and(|m| m.role.controlled() && m.style() == Some(id))
}

/// Opt in only after isolating this style's mutable state by hunter.
/// # Safety
/// The caller owns the registered style and its callbacks must support
/// simultaneous controlled hunters, including suspend, exit and reentry.
pub unsafe fn enable_style(id: u32) -> bool {
    api().is_some_and(|a| unsafe { (a.enable_style)(id) })
}

// Publish ownership separately. A GU contact or model hook can be called
// inside update() and must still see the owner without borrowing T twice.
struct State<T> {
    owner: Shared<Option<Member>>,
    value: Shared<Option<T>>,
}

impl<T> State<T> {
    const EMPTY: Self = Self {
        owner: Shared::new(None),
        value: Shared::new(None),
    };

    fn reset(&self, matches: impl FnOnce(Member) -> bool) -> bool {
        let removed = self
            .owner
            .with(|owner| owner.take_if(|m| matches(*m)).is_some());
        if removed {
            // If retired inside the callback, drop after returning to visit.
            self.value.try_with(|value| {
                if self.owner.with(|owner| owner.is_none()) {
                    *value = None;
                }
            });
        }
        removed
    }

    fn visit<R>(
        &self,
        key: Member,
        init: fn() -> T,
        f: impl FnOnce(&mut T, bool) -> R,
    ) -> Option<R> {
        self.value.try_with(|value| {
            let changed = self.owner.with(|owner| owner.replace(key) != Some(key));
            if changed {
                *value = None;
            }
            let result = f(value.get_or_insert_with(init), changed);
            if self.owner.with(|owner| owner.is_none()) {
                *value = None;
            }
            result
        })
    }
}

/// Four independent slots. Identity includes role and generation, even if GU
/// recycles an address. No roster lock is held during a callback.
pub struct HunterStates<T> {
    init: fn() -> T,
    slots: [State<T>; PLAYER_COUNT],
}

impl<T> HunterStates<T> {
    pub const fn new(init: fn() -> T) -> Self {
        Self {
            init,
            slots: [const { State::EMPTY }; PLAYER_COUNT],
        }
    }

    /// Look up a current owner without taking the value lock or creating state.
    pub fn owner(&self, actor: u32) -> Option<Member> {
        let key = member(actor)?;
        self.slots[key.index()]
            .owner
            .with(|old| (*old == Some(key)).then_some(key))
    }

    pub fn try_with<R>(&self, actor: u32, f: impl FnOnce(&mut T) -> R) -> Option<R> {
        let key = member(actor)?;
        self.slots[key.index()].visit(key, self.init, |value, _| f(value))
    }

    /// Missing or reentrant callbacks return the result's neutral default.
    pub fn with<R: Default>(&self, actor: u32, f: impl FnOnce(&mut T) -> R) -> R {
        self.try_with(actor, f).unwrap_or_default()
    }

    /// Retire only replay state on an absent or hidden peer. Its replacement
    /// might already have a local controller in the same slot.
    pub fn update_peer(&self, index: usize, actor: u32, visit: impl FnOnce(&mut T, bool)) {
        let Some(cell) = self.slots.get(index) else {
            return;
        };
        if actor == 0 {
            // A peer observer can run within a controller callback. Do not
            // borrow or clear a new local owner, even during slot reuse.
            cell.value.try_with(|value| {
                let previous = cell
                    .owner
                    .with(|owner| owner.take_if(|m| m.role == Role::Remote));
                if previous.is_some() {
                    *value = None;
                    visit(&mut (self.init)(), true);
                } else if cell.owner.with(|owner| owner.is_none()) {
                    visit(&mut (self.init)(), false);
                }
            });
            return;
        }
        let Some(key) = member(actor).filter(|m| m.index() == index && m.role == Role::Remote)
        else {
            return;
        };
        cell.visit(key, self.init, visit);
    }

    /// Check the recorded owner against the roster before reading its equipment.
    /// # Safety
    /// Use a snapshot from the current game-thread callback.
    pub unsafe fn live_peer(&self, index: usize, roster: &Roster, weapon: u8) -> Option<u32> {
        let recorded = self.slots.get(index)?.owner.with(|key| *key)?;
        let actor = roster
            .peer(index)
            .filter(|_| roster.get(index) == Some(recorded))?;
        (unsafe { super::is_quest(actor) && super::equipped_weapon(actor) == Some(weapon) })
            .then_some(actor)
    }

    pub fn clear(&self) {
        for cell in &self.slots {
            cell.reset(|_| true);
        }
    }

    /// For retirement callbacks, where the actor is already unsafe to read.
    /// A borrowed value will be dropped when its callback returns.
    pub fn take(&self, actor: u32) -> Option<T> {
        for cell in &self.slots {
            if cell
                .owner
                .with(|key| key.take_if(|m| m.actor == actor).is_some())
            {
                return cell
                    .value
                    .try_with(|value| {
                        if cell.owner.with(|key| key.is_none()) {
                            value.take()
                        } else {
                            None
                        }
                    })
                    .flatten();
            }
        }
        None
    }

    pub fn remove(&self, actor: u32) {
        self.take(actor);
    }
}

impl<T> HunterStates<Option<T>> {
    /// Retire departed peers and visit live replay state, leaving controlled
    /// hunters untouched even if their equipment has the same weapon type.
    /// # Safety
    /// Call on the game thread. Do not retire hunters inside the visitor.
    pub unsafe fn visit_peers(&self, weapon: u8, mut visit: impl FnMut(usize, u32, &mut T)) {
        let roster = unsafe { Roster::current() };
        for index in 0..PLAYER_COUNT {
            let actor = roster
                .as_ref()
                .and_then(|r| unsafe { self.live_peer(index, r, weapon) })
                .unwrap_or(0);
            self.update_peer(index, actor, |saved, _| {
                if let Some(battle) = saved {
                    visit(index, actor, battle);
                }
            });
        }
    }
}

const API: service::Endpoint<Service> = service::Endpoint::new(c"mhgu::HunterPartyV1", *b"HPT1");
static CACHED: AtomicPtr<Service> = AtomicPtr::new(core::ptr::null_mut());

unsafe fn service_unchecked() -> Option<&'static Service> {
    if let Some(api) = unsafe { CACHED.load(Ordering::Acquire).as_ref() } {
        return Some(api);
    }
    let api = unsafe { API.find() }?;
    CACHED.store(core::ptr::from_ref(api).cast_mut(), Ordering::Release);
    Some(api)
}

fn api() -> Option<&'static Service> {
    service::on_game_thread()
        .then(|| unsafe { service_unchecked() })
        .flatten()
}

#[doc(hidden)]
#[repr(C)]
pub struct Service {
    pub snapshot: extern "C" fn(&mut Roster),
    pub member: extern "C" fn(u32, &mut Member) -> bool,
    pub loadout: extern "C" fn(&Member, &mut Loadout) -> bool,
    pub equipment: extern "C" fn(u32) -> u32,
    pub prepare: unsafe extern "C" fn(u32, u32, &Simulation) -> u32,
    pub cancel: extern "C" fn(u32) -> bool,
    pub enable_style: unsafe extern "C" fn(u32) -> bool,
    pub aim: extern "C" fn(&Member, &mut [f32; 3]) -> bool,
    pub style: extern "C" fn(&Member) -> u32,
    pub prepare_from: unsafe extern "C" fn(u32, &Member, &Simulation) -> u32,
    pub spawn: unsafe extern "C" fn(u32, &mut Member) -> bool,
}

#[doc(hidden)]
/// # Safety
/// Publish once during Forge initialization and keep the service resident.
pub unsafe fn publish(api: &'static Service) -> bool {
    unsafe { API.publish(api) }
}
