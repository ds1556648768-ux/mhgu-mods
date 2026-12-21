//! Generic GU-native dynamic gather/mining/carve nodes (`sItemGather` at `0x1889EC0`).
//!
//! Wraps the native 128-byte gather node lifecycle (`0x31B6E0`, `0x3191A0`, `0x319358`,
//! `0x319554`, `0x31ABAC`, `0x31B16C`, `0x31AAF4`) so content plugins can spawn timed
//! mining points or bone-attached monster gather points with custom weighted drop tables.
use crate::{
    memory::{Field, Object, entry, singleton},
    monster::context::MonsterContext,
    service,
    stage::MAX_STAGE_AREAS,
};

const SERVICE: service::Endpoint<GatherNodeService> =
    service::Endpoint::new(c"mhgu::GatherNodeV1", *b"GTN1");

#[doc(hidden)]
#[repr(C)]
pub struct GatherNodeService {
    pub enable: extern "C" fn() -> bool,
    pub generation: extern "C" fn(u32, u32) -> u64,
}

/// # Safety
/// Publish once from the resident runtime on GU's initialization thread.
#[doc(hidden)]
pub unsafe fn publish_gather(service: &'static GatherNodeService) -> bool {
    unsafe { SERVICE.publish(service) }
}

/// One weighted row in a GU gather drop table (`<u8 weight, u8 quantity, u16 item>`).
///
/// Terminate every table with [`GatherDropRow::END`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct GatherDropRow {
    pub weight: u8,
    pub quantity: u8,
    pub item: u16,
}

impl GatherDropRow {
    pub const END: Self = Self {
        weight: 0xFF,
        quantity: 0xFF,
        item: 0,
    };

    pub const fn new(weight: u8, quantity: u8, item: u16) -> Self {
        Self {
            weight,
            quantity,
            item,
        }
    }
}

/// Native GU gather interaction animation/icon type (`node + 100`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum GatherKind {
    Carve = 1,
    BugNet = 16,
    Mining = 18,
}

/// Run GU's extra-carve roll for the local hunter, including food skills.
/// Call once when allocating a carve point, never as a per-frame predicate.
pub fn extra_carve() -> bool {
    if !service::on_game_thread()
        || unsafe { singleton(0x1885b58).is_none() || singleton(0x188ca48).is_none() }
    {
        return false;
    }
    let roll: unsafe extern "C" fn() -> u32 = unsafe { core::mem::transmute(entry(0x69bfc)) };
    unsafe { roll() != 0 }
}

/// Parameters for spawning a dynamic GU gather node.
#[derive(Clone, Copy)]
pub struct GatherNodeSpec {
    pub area: u8,
    pub position: [f32; 3],
    pub radius: f32,
    pub height: f32,
    pub count: u16,
    /// Lifetime in GU frames; negative values (`-1.0`) stay active until exhausted or unregistered.
    pub lifetime_frames: f32,
    pub kind: GatherKind,
    /// Static drop table terminated by [`GatherDropRow::END`]. Must remain valid for the node's lifetime.
    pub drops: &'static [GatherDropRow],
}

/// Handle to a registered GU gather node (`i16` handle at `node + 76`), tagged with its
/// `sItemGather` manager, node address, monotonic generation, drop table pointer, area, and kind
/// so stale handles across quest transitions or 15-bit native handle wraparound become no-ops.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GatherNodeHandle {
    handle: i16,
    manager: u32,
    node: u32,
    generation: u64,
    drops: u32,
    max_count: u16,
    area: u8,
    kind: u32,
}

pub(crate) fn track_allocations() -> bool {
    unsafe { SERVICE.find_on_game_thread() }.is_some_and(|service| (service.enable)())
}

/// A borrowed GU corpse point. The monster retains responsibility for
/// unregistering it. A reused native ID cannot be used to move a new node.
#[derive(Clone, Copy)]
pub struct BodyCarve(GatherNodeHandle);

impl BodyCarve {
    pub(crate) fn capture(id: i32, area: u8) -> Option<Self> {
        let handle = i16::try_from(id).ok().filter(|&v| v >= 0)?;
        let service = unsafe { SERVICE.find_on_game_thread() }?;
        let manager = unsafe { singleton(0x1889ec0) }?;
        let find: unsafe extern "C" fn(u32, i32) -> u32 =
            unsafe { core::mem::transmute(entry(0x31b16c)) };
        let node = unsafe { Object::at(find(manager.addr(), id)) }?;
        let generation = (service.generation)(manager.addr(), node.addr());
        let kind: u32 = node.get(Field::at(100));
        if generation == 0 || !matches!(kind, 1 | 17) || node.get::<u8>(Field::at(85)) != area {
            return None;
        }
        Some(Self(GatherNodeHandle {
            handle,
            manager: manager.addr(),
            node: node.addr(),
            generation,
            area,
            kind,
            drops: node.get(Field::at(56)),
            max_count: node.get(Field::at(80)),
        }))
    }

    /// Set the centre and full vertical extent of GU's 319278 cylinder.
    pub fn set_volume(self, position: [f32; 3], height: f32) -> bool {
        if !height.is_finite() || height <= 0. || !position.iter().all(|v| v.is_finite()) {
            return false;
        }
        let Some(node) = self.0.resolve() else {
            return false;
        };
        node.set(Field::at(72), height);
        set_position(node, position);
        true
    }
}

fn set_position(node: Object<'_>, position: [f32; 3]) {
    node.set(Field::at(4), position);
    if let Some(effect) = unsafe { Object::at(node.get::<u32>(Field::at(52))) } {
        effect.set(Field::at(64), position);
        effect.set(Field::at(76), 0.0f32);
    }
}

impl GatherNodeHandle {
    pub const fn raw(self) -> i16 {
        self.handle
    }

    /// Spawn a world-space dynamic gather node via GU's `sItemGather` manager (`0x1889EC0`).
    pub fn spawn(spec: &GatherNodeSpec) -> Option<Self> {
        Self::spawn_inner(spec, None)
    }

    /// Spawn a bone-attached dynamic gather node that tracks `owner`'s logical `bone` origin
    /// (`sItemGather` follow mode 1; GU `0x3189B0` mode 1 copies the bone origin without a local
    /// offset — callers requiring a bone-local offset should use [`Self::spawn`] and update via
    /// [`Self::set_position`] from [`crate::character::Character::joint_transform`]).
    pub fn spawn_attached(
        spec: &GatherNodeSpec,
        owner: &MonsterContext<'_>,
        bone: u8,
    ) -> Option<Self> {
        Self::spawn_inner(spec, Some((owner.actor_address(), bone)))
    }

    fn spawn_inner(spec: &GatherNodeSpec, attach: Option<(u32, u8)>) -> Option<Self> {
        if !service::on_game_thread()
            || spec.area >= MAX_STAGE_AREAS
            || spec.count == 0
            || spec.drops.len() < 2
            || spec.drops[0].weight == GatherDropRow::END.weight
            || !spec
                .drops
                .iter()
                .any(|row| row.weight == GatherDropRow::END.weight)
            || !spec.position.iter().all(|v| v.is_finite())
            || !spec.radius.is_finite()
            || spec.radius <= 0.0
            || !spec.height.is_finite()
            || spec.height <= 0.0
            || !spec.lifetime_frames.is_finite()
        {
            return None;
        }
        let manager = unsafe { singleton(0x1889_ec0) }?;
        if manager.get::<u32>(Field::at(36)) == 0 {
            return None;
        }
        let service = unsafe { SERVICE.find() }?;
        if !(service.enable)() {
            return None;
        }
        let manager_addr = manager.addr();
        let alloc_node: unsafe extern "C" fn(u32, u32) -> u32 =
            unsafe { core::mem::transmute(entry(0x31b6e0)) };
        let set_area: unsafe extern "C" fn(u32, u32) =
            unsafe { core::mem::transmute(entry(0x3191a0)) };
        let set_drops: unsafe extern "C" fn(u32, *const GatherDropRow, u32) =
            unsafe { core::mem::transmute(entry(0x319358)) };
        let set_follow: unsafe extern "C" fn(u32, u32, u32, u32, *const f32) =
            unsafe { core::mem::transmute(entry(0x319554)) };
        let register: unsafe extern "C" fn(u32, u32, u32) =
            unsafe { core::mem::transmute(entry(0x31abac)) };

        let node_addr = unsafe { alloc_node(manager_addr, 0) };
        let node = unsafe { Object::at(node_addr) }?;
        let generation = (service.generation)(manager_addr, node_addr);
        if generation == 0 {
            let remove: unsafe extern "C" fn(u32, u32) =
                unsafe { core::mem::transmute(entry(0x31aaf4)) };
            unsafe { remove(manager_addr, node_addr) };
            return None;
        }

        node.set(Field::<f32>::at(4), spec.position[0]);
        node.set(Field::<f32>::at(8), spec.position[1]);
        node.set(Field::<f32>::at(12), spec.position[2]);
        node.set(Field::<f32>::at(64), spec.lifetime_frames);
        node.set(Field::<f32>::at(68), spec.radius);
        node.set(Field::<f32>::at(72), spec.height);
        node.set(Field::<u16>::at(78), spec.count);
        node.set(Field::<u16>::at(80), spec.count);
        node.set(Field::<u8>::at(86), 0x09u8);
        node.set(Field::<u32>::at(92), 0u32);
        node.set(Field::<u32>::at(96), 3u32);
        node.set(Field::<u32>::at(100), spec.kind as u32);

        let drops_ptr = spec.drops.as_ptr();
        unsafe {
            set_area(node_addr, u32::from(spec.area));
            set_drops(node_addr, drops_ptr, 0);
            if let Some((owner, bone)) = attach {
                let zero = [0.0f32; 4];
                set_follow(node_addr, owner, 1, u32::from(bone), zero.as_ptr());
            }
            register(manager_addr, node_addr, 0);
        }

        let handle: i16 = node.get(Field::at(76));
        if handle < 0 {
            return None;
        }
        Some(Self {
            handle,
            manager: manager_addr,
            node: node_addr,
            generation,
            drops: drops_ptr as u32,
            max_count: spec.count,
            area: spec.area,
            kind: spec.kind as u32,
        })
    }

    /// Update world position on a live gather node (`node + 4/8/12`) and its attached effect if any.
    pub fn set_position(self, position: [f32; 3]) -> bool {
        if !position.iter().all(|v| v.is_finite()) {
            return false;
        }
        let Some(node) = self.resolve() else {
            return false;
        };
        set_position(node, position);
        true
    }

    /// Enable or disable interaction on a live gather node (`node + 112` bit 2 = disabled).
    pub fn set_enabled(self, enabled: bool) -> bool {
        let Some(node) = self.resolve() else {
            return false;
        };
        let flags: u32 = node.get(Field::at(112));
        let next = if enabled { flags & !4 } else { flags | 4 };
        node.set(Field::at(112), next);
        true
    }

    /// Check whether this gather node is still registered and has remaining gathers.
    pub fn is_active(self) -> bool {
        let Some(node) = self.resolve() else {
            return false;
        };
        node.get::<u32>(Field::at(92)) == 0 && node.get::<u16>(Field::at(78)) > 0
    }

    /// Unregister and release this gather node (`0x31AAF4`).
    pub fn unregister(self) {
        let Some(node) = self.resolve() else {
            return;
        };
        let remove: unsafe extern "C" fn(u32, u32) =
            unsafe { core::mem::transmute(entry(0x31aaf4)) };
        unsafe { remove(self.manager, node.addr()) };
    }

    fn resolve(self) -> Option<Object<'static>> {
        let service = unsafe { SERVICE.find_on_game_thread() }?;
        if (service.generation)(self.manager, self.node) != self.generation {
            return None;
        }
        let manager = unsafe { singleton(0x1889_ec0) }?;
        if manager.addr() != self.manager || manager.get::<u32>(Field::at(36)) == 0 {
            return None;
        }
        let find: unsafe extern "C" fn(u32, i32) -> u32 =
            unsafe { core::mem::transmute(entry(0x31b16c)) };
        let addr = unsafe { find(manager.addr(), i32::from(self.handle)) };
        if addr == 0 || addr != self.node {
            return None;
        }
        let node = unsafe { Object::at(addr) }?;
        if node.get::<i16>(Field::at(76)) != self.handle
            || node.get::<u8>(Field::at(85)) != self.area
            || node.get::<u32>(Field::at(100)) != self.kind
            || node.get::<u32>(Field::at(56)) != self.drops
            || node.get::<u16>(Field::at(80)) != self.max_count
        {
            return None;
        }
        Some(node)
    }
}
