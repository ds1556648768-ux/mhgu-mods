//! Monster world contacts initialized with GU's shell damage format.
use super::{next_id, owner_is_live};
use crate::{
    combat::collision::{Contact, hurt::MonsterSpawn},
    memory::{Field, Object, entry, singleton},
    monster::context::MonsterContext,
    service,
    sync::Shared,
};
use alloc::{boxed::Box, vec::Vec};
use core::cell::UnsafeCell;

#[repr(C)]
pub struct WorldShellAttack {
    /// GU HDS row. The native constructor copies the fields it consumes.
    pub row: [u8; 56],
    pub hts: u32,
    pub group: u8,
    pub targets: u8,
    /// Receiver reaction for monsters. 255 uses the HDS reaction for all targets.
    pub monster_reaction: u8,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct WorldCapsuleSweep {
    pub previous: [f32; 3],
    pub current: [f32; 3],
    pub radius: f32,
    pub duration: f32,
    pub power: u16,
    pub amount: u16,
    pub status_flags: u32,
}

#[repr(C)]
struct SweepService {
    spawn: unsafe extern "C" fn(u32, &WorldShellAttack) -> u32,
    sweep: extern "C" fn(u32, u32, &WorldCapsuleSweep) -> bool,
    contact: extern "C" fn(u32, u32) -> i32,
}

const fn endpoint<T>() -> service::Endpoint<T> {
    service::Endpoint::new(c"mhgu::MonsterWorldAttack::Sweep", *b"MWS1")
}

const SERVICE: service::Endpoint<SweepService> = endpoint();

// The first three entries are the original MWS1 ABI used by existing NROs.
// A consumer must check the provider's size before borrowing the longer table.
#[repr(C)]
pub(super) struct ExtendedSweepService {
    base: SweepService,
    spawn_group: unsafe extern "C" fn(u32, &WorldShellAttack, u32, u16) -> u32,
    submit_group: unsafe extern "C" fn(u32, u32, *const WorldCapsuleSweep, u32) -> bool,
}

const _: () = {
    assert!(size_of::<SweepService>() == 12);
    assert!(core::mem::offset_of!(ExtendedSweepService, spawn_group) == 12);
    assert!(size_of::<ExtendedSweepService>() == 20);
    assert!(size_of::<WorldShellAttack>() == 64);
    assert!(size_of::<WorldCapsuleSweep>() == 40);
};

fn extended_service() -> Option<&'static ExtendedSweepService> {
    if let Some(api) = unsafe { super::WORLD.find_on_game_thread() } {
        return Some(api.sweep);
    }
    let base = unsafe { SERVICE.find_on_game_thread() }?;
    // No live actor or attack can have this pair. Original MWS1 returns -1.
    if (base.contact)(0, 0) < size_of::<ExtendedSweepService>() as i32 {
        return None;
    }
    unsafe { endpoint::<ExtendedSweepService>().find_on_game_thread() }
}

impl MonsterContext<'_> {
    /// Allocate one HDS contact for swept shapes sharing a hit serial.
    /// A serial of 0xffff requests GU's default serial.
    ///
    /// # Safety
    /// The loaded HTS must remain live during the call and contain exactly
    /// `count` shapes in the selected group. GU retains its own reference.
    pub unsafe fn spawn_world_shell_group(
        &self,
        attack: &WorldShellAttack,
        count: u32,
        serial: u16,
    ) -> Option<u32> {
        let service = extended_service()?;
        let id = unsafe { (service.spawn_group)(self.actor_address(), attack, count, serial) };
        (id != 0).then_some(id)
    }

    /// Submit all shapes together. Damage, duration and status belong to the
    /// contact and must agree across the group. Each radius is independent.
    pub fn sweep_world_group(&self, id: u32, shapes: &[WorldCapsuleSweep]) -> bool {
        let Ok(count) = u32::try_from(shapes.len()) else {
            return false;
        };
        extended_service().is_some_and(|s| unsafe {
            (s.submit_group)(self.actor_address(), id, shapes.as_ptr(), count)
        })
    }

    /// Create a world attack using GU's HDS damage and owner attribution.
    /// Cancel it with `cancel_world_attack` when no longer needed.
    ///
    /// # Safety
    /// `attack.hts` must be a live, loaded GU HTS resource for the call.
    /// GU retains a reference. The selected group must contain a single shape.
    pub unsafe fn spawn_world_shell_attack(&self, attack: &WorldShellAttack) -> Option<u32> {
        let service = super::lookup(|api| &api.sweep.base, &SERVICE)?;
        let id = unsafe { (service.spawn)(self.actor_address(), attack) };
        (id != 0).then_some(id)
    }

    /// Replace the capsule and damage values to use in the next GU scan.
    /// Each update is consumed once. The contact keeps its native hit serial.
    pub fn sweep_world_attack(&self, id: u32, sweep: &WorldCapsuleSweep) -> bool {
        super::lookup(|api| &api.sweep.base, &SERVICE)
            .is_some_and(|s| (s.sweep)(self.actor_address(), id, sweep))
    }

    /// Contact byte from the last completed GU scan for a world HDS or HDE
    /// attack. For a swept HDE, returns the first hit in travel order.
    /// 255 means no hit. None means absent or unsupported by the resident SDK.
    pub fn world_attack_contact(&self, id: u32) -> Option<u8> {
        let service = super::lookup(|api| &api.sweep.base, &SERVICE)?;
        u8::try_from((service.contact)(self.actor_address(), id)).ok()
    }
}

// Preserve the GU shell's source class, attribution and native hit direction.
// Only the shape expansion is supplied as a world-space capsule.
#[repr(C, align(16))]
struct ShellBytes(UnsafeCell<[u8; 0x15d0]>);

struct Shell(Box<ShellBytes>);

impl Shell {
    unsafe fn new(owner: u32, attack: &WorldShellAttack) -> Self {
        let shell = Self(Box::new(ShellBytes(UnsafeCell::new([0; 0x15d0]))));
        let address = shell.object().addr();
        let construct: unsafe extern "C" fn(u32) = unsafe { core::mem::transmute(entry(0x43b3f8)) };
        let init: unsafe extern "C" fn(u32, u32, u32, *const u8, u32, u32, u32, u32) =
            unsafe { core::mem::transmute(entry(0x168e98)) };
        let contact = shell.contact();
        unsafe {
            construct(address);
            init(
                contact.as_raw(),
                2,
                address,
                attack.row.as_ptr(),
                attack.hts,
                u32::from(attack.group),
                u32::from(attack.targets),
                2,
            );
        }
        contact.0.set(Field::at(110), 1u8);
        contact.0.set(Field::at(112), owner);
        contact.disable();
        shell
    }

    fn object(&self) -> Object<'_> {
        Object::from_cell(&self.0.0)
    }

    fn contact(&self) -> Contact<'_> {
        Contact(unsafe { self.object().embedded(0x13a8) })
    }
}

impl Drop for Shell {
    fn drop(&mut self) {
        let destroy: unsafe extern "C" fn(u32) = unsafe { core::mem::transmute(entry(0x43b488)) };
        unsafe { destroy(self.object().addr()) };
    }
}

struct Slot {
    id: u32,
    owner: u32,
    spawn: MonsterSpawn,
    area: u8,
    manager: u32,
    shell: Shell,
    monster_reaction: u8,
    cancelled: bool,
    count: usize,
    pending: Vec<WorldCapsuleSweep>,
    submitted: bool,
    result: Option<u8>,
}

static SLOTS: Shared<Vec<Slot>> = Shared::new(Vec::new());

unsafe extern "C" fn spawn(owner: u32, attack: &WorldShellAttack) -> u32 {
    unsafe { spawn_group(owner, attack, 1, u16::MAX) }
}

unsafe extern "C" fn spawn_group(
    owner: u32, attack: &WorldShellAttack, count: u32, serial: u16,
) -> u32 {
    if !(1..=64).contains(&count) {
        return 0;
    }
    let Some(ctx) = (unsafe { MonsterContext::from_raw(owner) }) else {
        return 0;
    };
    if ctx.health().0 == 0 || attack.hts == 0 {
        return 0;
    }
    let Some(manager) = (unsafe { singleton(0x1857830) }) else {
        return 0;
    };
    let get_group: unsafe extern "C" fn(u32, u32) -> u32 =
        unsafe { core::mem::transmute(entry(0x16a4e4)) };
    let Some(group) = (unsafe { Object::at(get_group(attack.hts, u32::from(attack.group))) })
    else {
        return 0;
    };
    let rows: u32 = group.get(Field::at(8));
    if group.get::<u32>(Field::at(4)) != count
        || rows == 0
        || (0..count).any(|i| unsafe { (rows as *const u32).add(i as usize).read() } == 0)
    {
        return 0;
    }
    let shell = unsafe { Shell::new(owner, attack) };
    if serial != u16::MAX {
        shell.contact().0.set(Field::at(52), serial);
    }
    let id = next_id();
    let slot = Slot {
        id,
        owner,
        spawn: ctx.spawn(),
        area: ctx.character().area(),
        manager: manager.addr(),
        shell,
        monster_reaction: attack.monster_reaction,
        cancelled: false,
        count: count as usize,
        pending: Vec::with_capacity(count as usize),
        submitted: false,
        result: None,
    };
    SLOTS.with(|slots| slots.push(slot));
    id
}

extern "C" fn sweep(owner: u32, id: u32, capsule: &WorldCapsuleSweep) -> bool {
    submit(owner, id, core::slice::from_ref(capsule))
}

unsafe extern "C" fn submit_group(
    owner: u32, id: u32, shapes: *const WorldCapsuleSweep, count: u32,
) -> bool {
    if shapes.is_null() || !(1..=64).contains(&count) {
        return false;
    }
    submit(owner, id, unsafe { core::slice::from_raw_parts(shapes, count as usize) })
}

fn submit(owner: u32, id: u32, shapes: &[WorldCapsuleSweep]) -> bool {
    let capsule = &shapes[0];
    if !capsule.duration.is_finite()
        || capsule.duration <= 0.
        || capsule.power > i16::MAX as u16
        || capsule.amount > i16::MAX as u16
        || shapes.iter().any(|shape| {
            shape.duration != capsule.duration || shape.power != capsule.power
                || shape.amount != capsule.amount || shape.status_flags != capsule.status_flags
                || !shape.radius.is_finite() || shape.radius <= 0.
                || !shape.previous.iter().chain(&shape.current).all(|v| v.is_finite())
        })
    {
        return false;
    }
    SLOTS.with(|slots| {
        let Some(slot) = slots
            .iter_mut()
            .find(|s| s.owner == owner && s.id == id && !s.cancelled)
        else {
            return false;
        };
        if slot.count != shapes.len() {
            return false;
        }
        slot.pending.clear();
        slot.pending.extend_from_slice(shapes);
        true
    })
}

extern "C" fn contact(owner: u32, id: u32) -> i32 {
    if owner == 0 && id == 0 {
        return size_of::<ExtendedSweepService>() as i32;
    }
    SLOTS
        .with(|slots| {
            slots
                .iter()
                .find(|s| s.owner == owner && s.id == id && !s.cancelled)
                .and_then(|s| s.result)
        })
        .or_else(|| super::hde_contact(owner, id))
        .map_or(-1, i32::from)
}

fn stop(slot: &mut Slot) {
    slot.cancelled = true;
    slot.pending.clear();
    slot.submitted = false;
    slot.shell.contact().disable();
}

pub(super) fn cancel(owner: u32, id: u32) {
    SLOTS.with(|slots| {
        if let Some(slot) = slots.iter_mut().find(|s| s.owner == owner && s.id == id) {
            stop(slot);
        }
    });
}

pub(super) fn retire(owner: u32) {
    SLOTS.with(|slots| {
        for slot in slots.iter_mut().filter(|s| s.owner == owner) {
            stop(slot);
        }
    });
}

/// Submit world capsules after GU's native expansion and before 16B15C resolves them.
///
/// # Safety
/// `manager` must be the live collision manager on the game thread.
pub unsafe fn prepare_sweeps(manager: u32) -> bool {
    let Some(scene) = (unsafe { singleton(0x1857830) }).filter(|scene| scene.addr() == manager)
    else {
        return false;
    };
    SLOTS.with(|slots| {
        let mut needs_override = false;
        slots.retain_mut(|slot| {
            slot.result = None;
            if slot.manager != manager || !owner_is_live(slot.owner, slot.spawn, slot.area) {
                stop(slot);
            }
            let hit = slot.shell.contact();
            if slot.cancelled {
                return unsafe { hit.is_enqueued(manager) };
            }
            let Some(&capsule) = slot.pending.first() else {
                return true;
            };
            let shapes = slot.pending.drain(..);
            if scene.get::<u32>(Field::at(10288)) > 64 - shapes.len() as u32
                || unsafe { hit.is_enqueued(manager) } {
                return true;
            }
            // GU's 1001 shell expansion writes current at the first endpoint.
            let Some(target) = (unsafe { hit.begin_world_shapes() }) else {
                return true;
            };
            for shape in shapes {
                unsafe { Contact::submit_world_shape(target, 2, shape.current, shape.previous, shape.radius) };
            }
            slot.shell.object().set(Field::at(64), capsule.current);
            slot.shell.object().set(Field::at(4180), slot.area);
            hit.0.set(Field::at(7), slot.area);
            hit.0.set(Field::at(56), capsule.power);
            hit.0.set(Field::at(72), capsule.status_flags);
            hit.0.set(Field::at(80), capsule.amount);
            hit.set_window(0., capsule.duration);
            hit.0.set(Field::at(6), 255u8);
            hit.0.set(Field::at(5), 1u8);
            unsafe { hit.enqueue(manager) };
            slot.submitted = true;
            needs_override |= slot.monster_reaction != 255;
            true
        });
        needs_override
    })
}

/// Snapshot native results and disable the one-scan contacts before the next update.
///
/// # Safety
/// Run on the game thread immediately after the prepared manager's GU scan.
pub unsafe fn finish_sweeps(manager: u32) {
    SLOTS.with(|slots| {
        for slot in slots
            .iter_mut()
            .filter(|s| s.manager == manager && s.submitted)
        {
            let hit = slot.shell.contact();
            slot.result = Some(hit.0.get(Field::at(6)));
            hit.disable();
            slot.submitted = false;
        }
    });
}

/// Only the active world shell's monster receiver may override its HDS reaction.
pub fn sweep_monster_reaction(raw: u32) -> Option<u8> {
    SLOTS.with(|slots| {
        slots
            .iter()
            .find(|s| s.submitted && s.monster_reaction != 255 && s.shell.contact().as_raw() == raw)
            .map(|s| s.monster_reaction)
    })
}

pub(super) static API: ExtendedSweepService = ExtendedSweepService {
    base: SweepService {
        spawn,
        sweep,
        contact,
    },
    spawn_group,
    submit_group,
};

pub(super) unsafe fn publish() {
    unsafe { endpoint().publish(&API) };
}
