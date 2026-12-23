//! Monster-owned HDE contacts with an independent lifetime and world or animated HTS shapes.
use super::context::MonsterContext;
use crate::combat::collision::Contact;
use crate::{
    combat::collision::{ContactPool, hurt::MonsterSpawn},
    memory::{Field, Object, entry},
    service,
    sync::Shared,
};
use alloc::vec::Vec;

mod dynamic_collision;
mod sweep;
pub use dynamic_collision::{CollisionResource, DynamicCollisionHandle, DynamicCollisionKind};
#[doc(hidden)]
#[deprecated(note = "use mhgu_sdk::gather::GatherNodeService")]
pub type GatherNodeService = crate::gather::GatherNodeService;

/// # Safety
/// Only the resident runtime may publish the gather service.
#[doc(hidden)]
#[deprecated(note = "use mhgu_sdk::gather::publish_gather")]
pub unsafe fn publish_gather(api: &'static crate::gather::GatherNodeService) -> bool {
    unsafe { crate::gather::publish_gather(api) }
}

#[deprecated(note = "use mhgu_sdk::gather::GatherDropRow")]
pub type GatherDropRow = crate::gather::GatherDropRow;
#[deprecated(note = "use mhgu_sdk::gather::GatherNodeHandle")]
pub type GatherNodeHandle = crate::gather::GatherNodeHandle;
#[deprecated(note = "use mhgu_sdk::gather::GatherNodeSpec")]
pub type GatherNodeSpec = crate::gather::GatherNodeSpec;
/// Deprecated. Import from mhgu_sdk::gather. Preserve old variant imports.
#[deprecated(note = "use mhgu_sdk::gather::GatherKind")]
pub use crate::gather::GatherKind;
pub use sweep::{WorldCapsuleSweep, WorldShellAttack};
#[doc(hidden)]
pub use sweep::{finish_sweeps, prepare_sweeps, sweep_monster_reaction};

const SERVICE: service::Endpoint<Service> =
    service::Endpoint::new(c"mhgu::MonsterWorldAttack", *b"MWA1");
#[repr(C)]
pub struct WorldAttack {
    pub row: u16,
    pub yaw: u16,
    pub position: [f32; 3],
    pub scale: f32,
    pub delay: f32,
    pub elapsed: f32,
    pub damage_flags: u32,
}
#[repr(C)]
struct Service {
    create: unsafe extern "C" fn(u32, &WorldAttack) -> u32,
    cancel: unsafe extern "C" fn(u32, u32),
    keep: unsafe extern "C" fn(u32, u32, &[f32; 3]),
}

// Separate service so older consumers/providers retain their MWA1 ABI.
const ATTACHED_SERVICE: service::Endpoint<AttachedService> =
    service::Endpoint::new(c"mhgu::MonsterAttachedAttack", *b"MAA1");
#[repr(transparent)]
struct AttachedService(unsafe extern "C" fn(u32, u16, f32) -> bool);

// MAA1 returns a bool. Keep its signature and publish a separate handle entry.
const ATTACHED_HANDLE_SERVICE: service::Endpoint<AttachedHandleService> =
    service::Endpoint::new(c"mhgu::MonsterAttachedAttack::Handle", *b"MAA2");
#[repr(transparent)]
struct AttachedHandleService(unsafe extern "C" fn(u32, u16, f32) -> u32);

// Separate creation entry keeps the original world-contact ABI intact.
const PITCHED_SERVICE: service::Endpoint<PitchedService> =
    service::Endpoint::new(c"mhgu::MonsterPitchedWorldAttack", *b"MPW1");
#[repr(transparent)]
struct PitchedService(unsafe extern "C" fn(u32, &WorldAttack, u16) -> u32);

const SWEEP_HDE_SERVICE: service::Endpoint<SweepHdeService> =
    service::Endpoint::new(c"mhgu::MonsterWorldAttack::HdeSweep", *b"MWH2");
#[repr(transparent)]
struct SweepHdeService(unsafe extern "C" fn(u32, u32, &[f32; 3]) -> bool);

// Keep both the legacy attack table and MonsterWorldV1 binary compatible.
const RADIUS_SERVICE: service::Endpoint<RadiusService> =
    service::Endpoint::new(c"mhgu::MonsterWorldAttack::Radius", *b"MWR1");
#[repr(transparent)]
struct RadiusService(extern "C" fn(u32, u32, f32) -> bool);

#[repr(C)]
struct MonsterWorldV1 {
    world: &'static Service,
    pitched: &'static PitchedService,
    attached: &'static AttachedService,
    handle: &'static AttachedHandleService,
    swept: &'static SweepHdeService,
    sweep: &'static sweep::ExtendedSweepService,
}

const WORLD: service::Endpoint<MonsterWorldV1> =
    service::Endpoint::new(c"mhgu::MonsterWorldV1", *b"MWD1");

fn lookup<T: 'static>(
    field: fn(&MonsterWorldV1) -> &'static T,
    legacy: &service::Endpoint<T>,
) -> Option<&'static T> {
    unsafe { WORLD.find_on_game_thread() }
        .map(field)
        .or_else(|| unsafe { legacy.find_on_game_thread() })
}

impl MonsterContext<'_> {
    /// Spawn a local HDE contact at a fixed world coordinate on any console.
    pub fn world_attack_at(
        &mut self,
        row: u16,
        position: [f32; 3],
        scale: f32,
        delay: f32,
        elapsed: f32,
    ) -> bool {
        self.spawn_world_attack(&WorldAttack {
            row,
            yaw: 0,
            position,
            scale,
            delay,
            elapsed,
            damage_flags: 0,
        })
        .is_some()
    }
    /// The native contact keeps the pose at spawn while GU clocks its HDE window.
    pub fn spawn_world_attack(&mut self, attack: &WorldAttack) -> Option<u32> {
        self.spawn_world_attack_with_pitch(attack, 0)
    }
    /// Rotate directional HTS endpoints about local X before applying the
    /// attack yaw. The initial pose remains fixed throughout the HDE window.
    pub fn spawn_world_attack_with_pitch(
        &mut self,
        attack: &WorldAttack,
        pitch: u16,
    ) -> Option<u32> {
        if !attack.position.iter().all(|v| v.is_finite())
            || !attack.scale.is_finite()
            || attack.scale <= 0.
            || !attack.delay.is_finite()
            || attack.delay < 0.
            || !attack.elapsed.is_finite()
            || attack.elapsed < 0.
        {
            return None;
        }
        let id = if pitch == 0 {
            let s = lookup(|api| api.world, &SERVICE)?;
            unsafe { (s.create)(self.actor_address(), attack) }
        } else {
            let s = lookup(|api| api.pitched, &PITCHED_SERVICE)?;
            unsafe { (s.0)(self.actor_address(), attack, pitch) }
        };
        (id != 0).then_some(id)
    }
    /// Spawn one independent native HDE contact. GU expands the owner's current
    /// animated HTS group each pass and advances its window on the scene clock.
    pub fn spawn_attached_attack(&mut self, row: u16, elapsed: f32) -> bool {
        if !elapsed.is_finite() || elapsed < 0. {
            return false;
        }
        lookup(|api| api.attached, &ATTACHED_SERVICE)
            .is_some_and(|s| unsafe { (s.0)(self.actor_address(), row, elapsed) })
    }
    /// Spawn a joint-bound contact whose lifetime the caller may shorten with
    /// cancel_world_attack. Returns None without spawning if MAA2 is unavailable.
    pub fn spawn_attached_attack_with_handle(&mut self, row: u16, elapsed: f32) -> Option<u32> {
        if !elapsed.is_finite() || elapsed < 0. {
            return None;
        }
        let service = lookup(|api| api.handle, &ATTACHED_HANDLE_SERVICE)?;
        let id = unsafe { (service.0)(self.actor_address(), row, elapsed) };
        (id != 0).then_some(id)
    }
    /// Move a retained contact and renew its lifetime without changing its hit serial or delay.
    pub fn sustain_world_attack(&self, id: u32, position: [f32; 3]) {
        if position.iter().all(|v| v.is_finite())
            && let Some(s) = lookup(|api| api.world, &SERVICE)
        {
            unsafe { (s.keep)(self.actor_address(), id, &position) }
        }
    }
    /// Move and renew a spherical HDE world attack. The next collision pass
    /// uses a capsule between every pair of successive centers, with the
    /// original HTS radius. Following passes use the sphere
    /// at the new center until the attack moves again.
    ///
    /// Returns false if the handle does not identify a live single-sphere
    /// HDE contact owned by this monster, or the runtime lacks this extension.
    pub fn sustain_world_attack_swept(&self, id: u32, position: [f32; 3]) -> bool {
        position.iter().all(|v| v.is_finite())
            && lookup(|api| api.swept, &SWEEP_HDE_SERVICE)
                .is_some_and(|s| unsafe { (s.0)(self.actor_address(), id, &position) })
    }
    /// Set the absolute radius of one live HDE world sphere in game units.
    /// Keeps its center, timing, serial and hit history. A pending swept path
    /// must be consumed before resizing, so each leg retains its own geometry.
    /// Returns false for unsupported providers, handles or radii.
    pub fn set_world_sphere_radius(&self, id: u32, radius: f32) -> bool {
        radius.is_finite()
            && radius > 0.
            && unsafe { RADIUS_SERVICE.find_on_game_thread() }
                .is_some_and(|s| (s.0)(self.actor_address(), id, radius))
    }
    pub fn cancel_world_attack(&self, id: u32) {
        if let Some(s) = lookup(|api| api.world, &SERVICE) {
            unsafe { (s.cancel)(self.actor_address(), id) }
        }
    }
    /// Point all default hitzones at their corresponding alternate DTT rows or restore defaults.
    pub fn select_alternate_zones(&mut self, count: u8, alternate: bool) {
        let actor = self.actor_address();
        if unsafe { (actor.wrapping_add(30188) as *const u32).read() } == 0 {
            return;
        }
        unsafe {
            let reset: unsafe extern "C" fn(u32) = core::mem::transmute(entry(0xbabf4));
            let select: unsafe extern "C" fn(u32, u32, u32) = core::mem::transmute(entry(0xbabb8));
            reset(actor);
            if alternate {
                for i in 0..u32::from(count.min(8)) {
                    select(actor, i, i);
                }
            }
        }
    }
}

enum Geometry {
    Attached(usize),
    SweepSegment {
        from: [f32; 3],
        to: [f32; 3],
        radius: f32,
    },
    World {
        position: [f32; 3],
        shapes: Vec<(u32, [f32; 3], [f32; 3], f32)>,
        sweep_from: Option<[f32; 3]>,
    },
}
impl Geometry {
    fn len(&self) -> usize {
        match self {
            Self::Attached(count) => *count,
            Self::SweepSegment { .. } => 1,
            Self::World { shapes, .. } => shapes.len(),
        }
    }
}
struct Slot {
    id: u32,
    storage: ContactPool,
    spawn: MonsterSpawn,
    area: u8,
    geometry: Geometry,
    earlier_segments: Vec<usize>,
    submitted: bool,
    result: Option<u8>,
}
static SLOTS: Shared<Vec<Slot>> = Shared::new(Vec::new());
static SERVICE_API: Service = Service {
    create,
    cancel,
    keep,
};
#[doc(hidden)]
pub unsafe fn publish() {
    static ATTACHED: AttachedService = AttachedService(create_attached);
    static ATTACHED_HANDLE: AttachedHandleService = AttachedHandleService(create_attached_handle);
    static PITCHED: PitchedService = PitchedService(create_pitched);
    static SWEEP_HDE: SweepHdeService = SweepHdeService(keep_swept);
    static RADIUS: RadiusService = RadiusService(set_radius);
    unsafe {
        PITCHED_SERVICE.publish(&PITCHED);
        SERVICE.publish(&SERVICE_API);
        ATTACHED_SERVICE.publish(&ATTACHED);
        ATTACHED_HANDLE_SERVICE.publish(&ATTACHED_HANDLE);
        SWEEP_HDE_SERVICE.publish(&SWEEP_HDE);
        RADIUS_SERVICE.publish(&RADIUS);
        sweep::publish();
        static API: MonsterWorldV1 = MonsterWorldV1 {
            world: &SERVICE_API,
            pitched: &PITCHED,
            attached: &ATTACHED,
            handle: &ATTACHED_HANDLE,
            swept: &SWEEP_HDE,
            sweep: &sweep::API,
        };
        WORLD.publish(&API);
    }
}

unsafe extern "C" fn keep(actor: u32, id: u32, pos: &[f32; 3]) {
    move_world(actor, id, pos, false);
}

unsafe extern "C" fn keep_swept(actor: u32, id: u32, pos: &[f32; 3]) -> bool {
    move_world(actor, id, pos, true)
}

extern "C" fn set_radius(actor: u32, id: u32, radius: f32) -> bool {
    if !radius.is_finite() || radius <= 0. {
        return false;
    }
    SLOTS.with(|slots| {
        let Some(slot) = slots
            .iter_mut()
            .find(|s| s.id == id && matches!(s.geometry, Geometry::World { .. }))
        else {
            return false;
        };
        let hit = slot.storage.iter().next().unwrap();
        if !hit.enabled()
            || hit.owner_address() != actor
            || !owner_is_live(actor, slot.spawn, slot.area)
        {
            return false;
        }
        let Geometry::World {
            shapes,
            sweep_from: None,
            ..
        } = &mut slot.geometry
        else {
            return false;
        };
        let [(1, _, _, current)] = shapes.as_mut_slice() else {
            return false;
        };
        *current = radius;
        true
    })
}

fn move_world(actor: u32, id: u32, pos: &[f32; 3], swept: bool) -> bool {
    SLOTS.with(|slots| {
        let Some(index) = slots
            .iter()
            .position(|s| s.id == id && !matches!(s.geometry, Geometry::SweepSegment { .. }))
        else {
            return false;
        };
        let s = &mut slots[index];
        let hit = s.storage.iter().next().unwrap();
        if !hit.enabled() || hit.owner_address() != actor {
            return false;
        }
        let Geometry::World {
            position,
            shapes,
            sweep_from,
        } = &mut s.geometry
        else {
            return false;
        };
        let previous = if swept {
            let [(1, center, _, radius)] = shapes.as_slice() else {
                return false;
            };
            if *position == *pos {
                hit.set_window(hit.delay(), hit.duration().max(10.));
                return true;
            }
            sweep_from
                .replace(*center)
                .map(|from| Geometry::SweepSegment {
                    from,
                    to: *center,
                    radius: *radius,
                })
        } else {
            *sweep_from = None;
            None
        };
        for (_, start, end, _) in shapes {
            for k in 0..3 {
                let delta = pos[k] - position[k];
                start[k] += delta;
                end[k] += delta;
            }
        }
        *position = *pos;
        hit.set_window(hit.delay(), hit.duration().max(10.));
        let (source, spawn, area) = (hit.as_raw(), s.spawn, s.area);
        if let Some(segment) = previous {
            let leg = allocate_slot(slots, id, spawn, area, segment);
            copy_segment(source, slots[leg].storage.iter().next().unwrap());
            slots[index].earlier_segments.push(leg);
        } else if !swept {
            while let Some(leg) = slots[index].earlier_segments.pop() {
                slots[leg].storage.iter().next().unwrap().disable();
            }
        }
        true
    })
}

// Each native HTS group has one descriptor. Give each additional capsule its
// own scene entry while sharing GU's hit serial and the recorded direction.
// 1688C8 releases only +132. The intrusive next link belongs to the destination.
fn copy_segment(source: u32, dest: Contact<'_>) {
    unsafe {
        let dst = dest.as_raw() as *mut u8;
        let next = dest.0.get::<u32>(Field::at(44));
        let old = dest.0.get::<u32>(Field::at(132));
        let resource = ((source + 132) as *const u32).read();
        let retain: unsafe extern "C" fn(u32) = core::mem::transmute(entry(0x887648));
        let release: unsafe extern "C" fn(u32) = core::mem::transmute(entry(0x887660));
        retain(resource);
        if old != 0 {
            release(old);
        }
        core::ptr::copy_nonoverlapping(source as *const u8, dst, 184);
        dest.0.set(Field::at(44), next);
    }
    super::direction::copy_for_segment(source, dest.as_raw());
}

fn allocate_slot(
    slots: &mut Vec<Slot>,
    id: u32,
    spawn: MonsterSpawn,
    area: u8,
    geometry: Geometry,
) -> usize {
    if let Some(i) = slots
        .iter()
        .position(|s| !s.storage.iter().next().unwrap().enabled())
    {
        let s = &mut slots[i];
        s.id = id;
        s.spawn = spawn;
        s.area = area;
        s.geometry = geometry;
        s.earlier_segments.clear();
        s.submitted = false;
        s.result = None;
        return i;
    }
    slots.push(Slot {
        id,
        storage: unsafe { ContactPool::new(1) },
        spawn,
        area,
        geometry,
        earlier_segments: Vec::new(),
        submitted: false,
        result: None,
    });
    slots.len() - 1
}

unsafe extern "C" fn cancel(actor: u32, id: u32) {
    SLOTS.with(|slots| {
        for s in slots {
            let hit = s.storage.iter().next().unwrap();
            if s.id == id && hit.owner_address() == actor {
                hit.disable();
            }
        }
    });
    sweep::cancel(actor, id);
}
/// Retire independent contacts before GU destroys their owner.
/// # Safety
/// Must run on the game thread while the owner address is still valid.
#[doc(hidden)]
pub unsafe fn retire(actor: u32) {
    SLOTS.with(|slots| {
        for slot in slots {
            let hit = slot.storage.iter().next().unwrap();
            if hit.owner_address() == actor {
                hit.disable();
            }
        }
    });
    sweep::retire(actor);
    super::direction::retire(actor);
}

fn next_id() -> u32 {
    use core::sync::atomic::{AtomicU32, Ordering};
    static NEXT: AtomicU32 = AtomicU32::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

fn owner_is_live(owner: u32, spawn: MonsterSpawn, area: u8) -> bool {
    // AI handoff leaves the same actor and its local hit history in play.
    crate::entity::roster::slot_of(owner).is_some()
        && unsafe { MonsterContext::from_raw(owner) }
            .is_some_and(|c| c.spawn() == spawn && c.character().area() == area && c.health().0 > 0)
}

unsafe extern "C" fn create(actor: u32, attack: &WorldAttack) -> u32 {
    spawn_contact(actor, attack.row, attack.elapsed, Some((attack, 0)))
}
unsafe extern "C" fn create_pitched(actor: u32, attack: &WorldAttack, pitch: u16) -> u32 {
    spawn_contact(actor, attack.row, attack.elapsed, Some((attack, pitch)))
}

unsafe extern "C" fn create_attached(actor: u32, row: u16, elapsed: f32) -> bool {
    spawn_contact(actor, row, elapsed, None) != 0
}

unsafe extern "C" fn create_attached_handle(actor: u32, row: u16, elapsed: f32) -> u32 {
    spawn_contact(actor, row, elapsed, None)
}

fn spawn_contact(actor: u32, row: u16, elapsed: f32, world: Option<(&WorldAttack, u16)>) -> u32 {
    let Some(ctx) = (unsafe { MonsterContext::from_raw(actor) }) else {
        return 0;
    };
    let data: unsafe extern "C" fn(u32, u32) -> u32 =
        unsafe { core::mem::transmute(entry(0x70ffc)) };
    let Some(hde) = (unsafe { Object::at(data(actor, u32::from(row))) }) else {
        return 0;
    };
    let hts: unsafe extern "C" fn(u32, u32) -> u32 =
        unsafe { core::mem::transmute(entry(0x7105c)) };
    let Some(res) = (unsafe { Object::at(hts(actor, u32::from(row))) }) else {
        return 0;
    };
    let idx = hde.get::<u8>(Field::at(25));
    let group: unsafe extern "C" fn(u32, u32) -> u32 =
        unsafe { core::mem::transmute(entry(0x16a4e4)) };
    let Some(group) = (unsafe { Object::at(group(res.addr(), u32::from(idx))) }) else {
        return 0;
    };
    let count = group.get::<u32>(Field::at(4)) as usize;
    if !(1..=64).contains(&count) {
        return 0;
    }
    let geometry = if let Some((attack, pitch)) = world {
        let Some(shapes) = world_geometry(attack, group, count, pitch) else {
            return 0;
        };
        shapes
    } else {
        Geometry::Attached(count)
    };
    SLOTS.with(|slots| {
        let index = allocate_slot(slots, next_id(), ctx.spawn(), ctx.character().area(), geometry);
        let s = &mut slots[index];
        let hit = s.storage.iter().next().unwrap();
        let init: unsafe extern "C" fn(u32, u32, u32, u32, u32, u32, u32, u32) =
            unsafe { core::mem::transmute(entry(0x168be8)) };
        // Target categories selected by 7DC2C for an ordinary monster HDE.
        let mut targets = 23;
        if world.is_none() {
            let flags = hde.get::<u32>(Field::at(12));
            targets |= (flags >> 16) & 8 | (flags >> 15) & 0x20;
        }
        unsafe {
            init(
                hit.as_raw(),
                1,
                actor,
                hde.addr(),
                res.addr(),
                u32::from(idx),
                targets,
                2,
            )
        };
        // 7DC2C gives an ordinary body strike bit 4. Leave its owner-motion
        // clock bit clear so 16919C advances this independent HDE on scene time.
        if world.is_none() {
            hit.0
                .set(Field::at(48), hit.0.get::<u32>(Field::at(48)) | 0x10);
        }
        let damage_flags = world.map_or(0, |(a, _)| a.damage_flags);
        if damage_flags != 0 {
            unsafe {
                let flags = (hit.as_raw() + 64) as *mut u32;
                flags.write(flags.read() | damage_flags);
            }
        }
        let remaining = world.map_or(0., |(a, _)| a.delay) + hit.delay() - elapsed;
        let duration = hit.duration() + remaining.min(0.);
        if duration <= 0. {
            hit.disable();
            return 0;
        }
        hit.set_window(remaining.max(0.), duration);
        if !hit.enabled() {
            return 0;
        }
        super::direction::record(&ctx, row, hit);
        s.id
    })
}

fn world_geometry(
    attack: &WorldAttack,
    group: Object<'_>,
    count: usize,
    pitch: u16,
) -> Option<Geometry> {
    let WorldAttack {
        position: center,
        scale,
        yaw,
        ..
    } = *attack;
    let list = unsafe { Object::at(group.get(Field::at(8))) }?;
    let (pitch_sin, pitch_cos) = crate::geometry::Angle::from_units(pitch).sin_cos();
    let (sin, cos) = crate::geometry::Angle::from_units(yaw).sin_cos();
    let mut shapes = Vec::with_capacity(count);
    for i in 0..count {
        let Some(shape) = (unsafe { Object::at(list.get(Field::at(4 * i))) }) else {
            return None;
        };
        let anchor = shape.get::<u16>(Field::at(0));
        let kind = shape.get::<u16>(Field::at(4));
        if anchor < 0xfffe || kind > 1 {
            return None;
        }
        let world = |[x, y, z]: [f32; 3]| {
            let (x, y, z) = if anchor == 0xfffe {
                let (y, z) = (y * pitch_cos - z * pitch_sin, z * pitch_cos + y * pitch_sin);
                (x * cos + z * sin, y, z * cos - x * sin)
            } else {
                (x, y, z)
            };
            [
                center[0] + scale * x,
                center[1] + scale * y,
                center[2] + scale * z,
            ]
        };
        let radius = scale * shape.get::<f32>(Field::at(12));
        let start = world(shape.get(Field::at(16)));
        let end = world(shape.get(Field::at(32)));
        if !radius.is_finite() || radius <= 0. || !start.iter().chain(&end).all(|v| v.is_finite()) {
            return None;
        }
        shapes.push((1 + u32::from(kind), start, end, radius));
    }
    Some(Geometry::World {
        position: center,
        shapes,
        sweep_from: None,
    })
}

/// # Safety
/// Invoke on the game thread before GU traverses its collision list.
#[doc(hidden)]
pub unsafe fn enqueue(manager: u32) {
    SLOTS.with(|slots| {
        if slots.is_empty() {
            return;
        }
        let head = (manager + 8224) as *mut u32;
        let original = unsafe { head.read() };
        for i in 0..slots.len() {
            let s = &slots[i];
            let hit = s.storage.iter().next().unwrap();
            if !hit.enabled() {
                let resource = (hit.as_raw() + 132) as *mut u32;
                let old = unsafe { resource.replace(0) };
                if old != 0 {
                    let release: unsafe extern "C" fn(u32) =
                        unsafe { core::mem::transmute(entry(0x887660)) };
                    unsafe { release(old) }
                }
                continue;
            }
            if matches!(s.geometry, Geometry::SweepSegment { .. }) {
                continue;
            }
            if owner_is_live(hit.owner_address(), s.spawn, s.area) {
                // GU prepends to the list. Visit the retained legs backwards
                // so the native history check sees the first intersection first.
                unsafe { hit.enqueue(manager) };
                for &index in s.earlier_segments.iter().rev() {
                    let segment = slots[index].storage.iter().next().unwrap();
                    if segment.enabled() {
                        unsafe { segment.enqueue(manager) };
                    }
                }
                slots[i].submitted = matches!(s.geometry, Geometry::World { .. });
            } else {
                hit.disable()
            }
        }
        // Native contacts get their normal slots first. The deferred hunter
        // resolver can recover any world group beyond the scene limit.
        let first = unsafe { head.read() };
        if original != 0 && first != original {
            unsafe {
                let mut last = first;
                while ((last + 44) as *const u32).read() != original {
                    last = ((last + 44) as *const u32).read();
                }
                ((last + 44) as *mut u32).write(0);
                let mut tail = original;
                while ((tail + 44) as *const u32).read() != 0 {
                    tail = ((tail + 44) as *const u32).read();
                }
                ((tail + 44) as *mut u32).write(first);
                head.write(original);
            }
        }
    })
}

/// # Safety
/// Invoke only inside GU's contact expansion.
#[doc(hidden)]
pub unsafe fn expand(raw: u32) -> Option<u32> {
    SLOTS.with(|slots| {
        let slot = slots
            .iter()
            .find(|s| s.storage.iter().next().unwrap().as_raw() == raw)?;
        let hit = slot.storage.iter().next().unwrap();
        if !hit.enabled() {
            return Some(0);
        }
        let manager = unsafe { hit.begin_world_shapes() }?;
        if manager
            .get::<u32>(Field::at(10288))
            .saturating_add(slot.geometry.len() as u32)
            > 64
        {
            unsafe { ((raw + 28) as *mut u32).write(64) };
            return Some(0);
        }
        if let Geometry::SweepSegment { from, to, radius } = slot.geometry {
            unsafe { Contact::submit_world_shape(manager, 2, from, to, radius) };
            return Some(1);
        }
        let Geometry::World {
            shapes, sweep_from, ..
        } = &slot.geometry
        else {
            // The hook's original 1696FC transforms the current owner bones
            // and applies the native broken-part gates.
            return None;
        };
        for &(kind, start, end, radius) in shapes {
            let (kind, start, end) = match sweep_from {
                Some(from) if *from != start => (2, *from, start),
                _ => (kind, start, end),
            };
            unsafe {
                crate::combat::collision::Contact::submit_world_shape(
                    manager, kind, start, end, radius,
                )
            }
        }
        Some(slot.geometry.len() as u32)
    })
}

// HDS shells and HDE attacks share next_id(). Only the retained world
// owner is queryable, never an attached strike or an individual sweep leg.
fn hde_contact(owner: u32, id: u32) -> Option<u8> {
    SLOTS.with(|slots| {
        let slot = slots
            .iter()
            .find(|s| s.id == id && matches!(s.geometry, Geometry::World { .. }))?;
        let hit = slot.storage.iter().next()?;
        if hit.enabled() && hit.owner_address() == owner {
            slot.result
        } else {
            None
        }
    })
}

/// Drop swept geometry after all receivers have used it, including hunters
/// that needed deferred expansion when GU's shape slots were full.
/// # Safety
/// Invoke on the game thread after GU finishes the collision pass.
#[doc(hidden)]
pub unsafe fn finish_hde_sweeps() {
    SLOTS.with(|slots| {
        // Native 16919C resets +6 before a scan. Both 175FF4 and 178B00
        // write the receiver byte. Keep the first hit in trajectory order,
        // including an intermediate leg that will be freed below.
        for i in 0..slots.len() {
            let slot = &slots[i];
            if slot.submitted {
                let result = slot
                    .earlier_segments
                    .iter()
                    .copied()
                    .chain(core::iter::once(i))
                    .filter_map(|leg| {
                        let hit = slots[leg].storage.iter().next()?;
                        hit.enabled().then(|| hit.0.get::<u8>(Field::at(6)))
                    })
                    .find(|&value| value != 255)
                    .unwrap_or(255);
                slots[i].result = Some(result);
                slots[i].submitted = false;
            } else {
                slots[i].result = None;
            }
        }
        for slot in slots {
            slot.earlier_segments.clear();
            if let Geometry::World { sweep_from, .. } = &mut slot.geometry {
                *sweep_from = None;
            } else if matches!(slot.geometry, Geometry::SweepSegment { .. }) {
                slot.storage.iter().next().unwrap().disable();
            }
        }
    });
}

/// Resolve a retained group that did not fit GU's 64 scene entries. Its
/// native hunter test sees the same shapes, serial and HDE as an ordinary hit.
/// # Safety
/// Call only inside the native hunter collision routine on the game thread.
#[doc(hidden)]
pub unsafe fn resolve_hunter(manager: u32, raw: u32, resolve: impl FnOnce() -> u32) -> u32 {
    if raw == 0 || unsafe { ((raw + 28) as *const u32).read() } != 64 {
        return resolve();
    }
    let Some(scene) = (unsafe { Object::at(manager) }) else {
        return resolve();
    };
    let count = scene.get::<u32>(Field::at(10288));
    let scratch = SLOTS.with(|slots| {
        let slot = slots
            .iter()
            .find(|s| s.storage.iter().next().unwrap().as_raw() == raw)?;
        let n = slot.geometry.len() * 32;
        let saved =
            unsafe { core::slice::from_raw_parts((manager + 8240) as *const u8, n) }.to_vec();
        scene.set(Field::at(10288), 0u32);
        unsafe { ((raw + 28) as *mut u32).write(0) };
        Some(saved)
    });
    let Some(saved) = scratch else {
        return resolve();
    };
    let expanded = unsafe { expand(raw) }.unwrap_or_else(|| {
        // No pool lock across native bone queries. With space available the
        // installed expansion hook passes this animated group through to GU.
        let native: unsafe extern "C" fn(u32) -> u32 =
            unsafe { core::mem::transmute(entry(0x1696fc)) };
        unsafe { native(raw) }
    });
    let result = if expanded == 0 { 0 } else { resolve() };
    unsafe {
        core::ptr::copy_nonoverlapping(saved.as_ptr(), (manager + 8240) as *mut u8, saved.len());
        ((raw + 28) as *mut u32).write(64);
    }
    scene.set(Field::at(10288), count);
    result
}
