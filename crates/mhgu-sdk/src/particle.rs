//! GU particle resources, anchors, unit lifecycle tracking, and model particle renderers.
mod radial;
pub use radial::RadialBlur;

use crate::{
    memory::{Field, Object, entry, singleton},
    resource::{CachedResource, Resource, ResourcePath, ResourceRef},
    service,
};
use core::{
    ffi::CStr,
    sync::atomic::{AtomicBool, AtomicU32, Ordering},
};

const RELEASE_SERVICE: service::Endpoint<ReleaseService> =
    service::Endpoint::new(c"mhgu::ParticleReleaseV1", *b"PRL1");
pub type OnRelease = extern "C" fn(u32);

#[doc(hidden)]
#[repr(C)]
pub struct ReleaseService(pub extern "C" fn(u32, OnRelease) -> bool);

/// # Safety
/// Publish once from the registry during Forge initialization.
#[doc(hidden)]
pub unsafe fn publish_release(api: &'static ReleaseService) -> bool {
    unsafe { RELEASE_SERVICE.publish(api) }
}

/// Subscribe a style-keyed particle release callback before retaining native unit pointers.
pub fn on_release(style: u32, released: OnRelease) -> bool {
    unsafe { RELEASE_SERVICE.find_on_game_thread() }.is_some_and(|api| (api.0)(style, released))
}

const UNIT_RELEASE_SERVICE: service::Endpoint<ParticleObservers> =
    service::Endpoint::new(c"mhgu::ParticleObservers", *b"PUR1");

#[repr(C)]
pub struct ParticleObservers(pub extern "C" fn(OnRelease));

/// # Safety
/// Publish with the native release hook on the game thread.
#[doc(hidden)]
pub unsafe fn publish_observers(service: &'static ParticleObservers) -> bool {
    unsafe { UNIT_RELEASE_SERVICE.publish(service) }
}

/// Subscribe a global content callback before retaining native particle unit handles.
pub fn observe_release(callback: OnRelease) -> bool {
    let Some(api) = (unsafe { UNIT_RELEASE_SERVICE.find_on_game_thread() }) else {
        return false;
    };
    (api.0)(callback);
    true
}

const MODEL_SERVICE: service::Endpoint<ModelService> =
    service::Endpoint::new(c"mhgu::ParticleModelV1", *b"PMD1");

/// GU 1.4's synchronous type-5 model draw.
pub type DrawModel = unsafe extern "C" fn(generator: u32, context: u32, gain: u32) -> u32;

#[repr(C)]
pub struct ModelRenderer {
    /// Select this renderer from the live particle definition.
    pub matches: unsafe extern "C" fn(params: u32) -> bool,
    /// Draw synchronously. The native continuation borrows the same GU objects.
    pub draw: unsafe extern "C" fn(
        DrawModel,
        generator: u32,
        params: u32,
        context: u32,
        gain: u32,
    ) -> u32,
}

#[doc(hidden)]
#[repr(C)]
pub struct ModelService(pub unsafe extern "C" fn(*const ModelRenderer));

/// # Safety
/// Publish once from the registry on the Forge init thread.
#[doc(hidden)]
pub unsafe fn publish_model(api: &'static ModelService) -> bool {
    unsafe { MODEL_SERVICE.publish(api) }
}

/// Attach a process-lifetime renderer for a set of private GU models.
pub fn bind_model(renderer: &'static ModelRenderer) -> bool {
    let Some(api) = (unsafe { MODEL_SERVICE.find_on_game_thread() }) else {
        return false;
    };
    unsafe { (api.0)(renderer) };
    true
}

/// End a live, release-tracked unit on GU's particle thread.
///
/// # Safety
/// The caller must remove the handle on native release and before stopping it.
pub unsafe fn stop_unit(unit: u32) {
    let stop: unsafe extern "C" fn(u32, u32) = unsafe { core::mem::transmute(entry(0x32a400)) };
    unsafe { stop(unit, 1) };
}

/// Translate a world-anchored unit. Its live generators keep their current age.
///
/// # Safety
/// Call on the game thread for a live unit emitted with a world anchor by
/// `Bank`. The caller must drop the handle before the native unit is freed.
pub unsafe fn move_world_unit(unit: u32, position: [f32; 3]) {
    unsafe {
        let Some(unit) = Object::at(unit) else { return };
        // The deferred emitter reads this override before creating its children.
        unit.embedded(128).set(Field::at(176), position);
        // GU uses this setter for moving effects, including 3FCFE4 and 400F44.
        // Each private bank row spawns one generator list.
        let translate: unsafe extern "C" fn(u32, *const f32, u32) =
            core::mem::transmute(entry(0x32a45c));
        translate(unit.addr(), position.as_ptr(), 0);
    }
}

/// Update a world-anchored unit's position and orientation without restarting emission.
///
/// # Safety
/// The unit must meet the game-thread and live-handle requirements of `move_world_unit`.
pub unsafe fn pose_world_unit(unit: u32, position: [f32; 3], angles: [u16; 3]) {
    unsafe {
        let Some(unit) = Object::at(unit) else { return };
        move_world_unit(unit.addr(), position);
        let degrees = angles.map(|angle| f32::from(angle) * 360. / 65536.);
        unit.embedded(128).set(Field::at(32), degrees);
        let rotate: unsafe extern "C" fn(u32, *const f32, u32) =
            core::mem::transmute(entry(0x32a4c4));
        rotate(unit.addr(), degrees.as_ptr(), 0);
    }
}

/// Tracks particle units owned by one action, including units waiting to emit.
pub struct TrackedUnits<const N: usize> {
    units: [AtomicU32; N],
    ready: AtomicBool,
}

impl<const N: usize> TrackedUnits<N> {
    pub const fn new() -> Self {
        Self {
            units: [const { AtomicU32::new(0) }; N],
            ready: AtomicBool::new(false),
        }
    }

    pub fn bind(&'static self, style: u32, released: OnRelease) -> bool {
        let ready = on_release(style, released);
        self.ready.store(ready, Ordering::Release);
        ready
    }

    pub fn forget(&self, unit: u32) {
        for slot in &self.units {
            let _ = slot.compare_exchange(unit, 0, Ordering::AcqRel, Ordering::Acquire);
        }
    }

    /// Move all remaining layers without restarting their generators.
    ///
    /// # Safety
    /// Use on the game thread only with world anchors and a bound release callback.
    pub unsafe fn move_world(&self, position: [f32; 3]) {
        for slot in &self.units {
            let unit = slot.load(Ordering::Acquire);
            if unit != 0 {
                unsafe { move_world_unit(unit, position) };
            }
        }
    }

    /// # Safety
    /// Call on the particle system's game thread.
    pub unsafe fn stop(&self) {
        unsafe { self.stop_slots(0..N) };
    }

    /// Stop the units tracked for one owner, including pending emissions.
    ///
    /// # Safety
    /// Call on the particle system's game thread.
    pub unsafe fn stop_slots(&self, range: core::ops::Range<usize>) {
        for slot in &self.units[range] {
            let unit = slot.swap(0, Ordering::AcqRel);
            if unit != 0 {
                // End live children and cancel units still waiting to emit.
                unsafe { stop_unit(unit) };
            }
        }
    }

    /// # Safety
    /// Call on the game thread with a live anchor. Retry only the mask
    /// returned here so an accepted unit always keeps its tracking slot.
    pub unsafe fn emit_layers(
        &self,
        bank: &Emitter<impl Resource>,
        route: usize,
        anchor: Anchor,
        pending: u32,
        first_slot: usize,
    ) -> u32 {
        let Some(count) = bank.layer_count(route) else {
            return 0;
        };
        if !self.ready.load(Ordering::Acquire) || first_slot + usize::from(count) > N {
            return 0;
        }
        unsafe {
            bank.emit_layers(route, anchor, pending, |layer, unit| {
                self.units[first_slot + layer].store(unit, Ordering::Release);
            })
        }
    }
}

#[derive(Clone, Copy)]
pub enum Anchor {
    World([f32; 3], u16),
    RotatedWorld([f32; 3], [u16; 3]),
    /// World pose with Ry * Rx * Rz rotation and uniform scale.
    ScaledWorld {
        position: [f32; 3],
        angles: [u16; 3],
        scale: f32,
    },
    Joint {
        parent: u32,
        joint: i16,
        offset: Option<[f32; 3]>,
    },
    /// Like Joint, with a local multiplier on the particle size only.
    ScaledJoint {
        parent: u32,
        joint: i16,
        offset: Option<[f32; 3]>,
        scale: f32,
    },
    /// Follow the live joint basis even when the PEL defaults to world orientation.
    JointPose {
        parent: u32,
        joint: i16,
        offset: Option<[f32; 3]>,
    },
    /// Follow the live joint position with the supplied world yaw.
    JointYaw {
        parent: u32,
        joint: i16,
        offset: Option<[f32; 3]>,
        yaw: u16,
    },
    /// Follow the live joint position with a fixed world rotation.
    JointAngles {
        parent: u32,
        joint: i16,
        offset: Option<[f32; 3]>,
        angles: [u16; 3],
    },
}

impl Anchor {
    /// Fill GU's proof override after unit initialization, before 3267D0.
    pub(crate) fn write_proof(self, proof: Object<'_>) {
        let world = |position: [f32; 3], angles: [u16; 3]| {
            proof.set(Field::at(4), 0xau32);
            proof.set(Field::at(12), 1u32);
            proof.set(Field::at(70), 3u8);
            proof.set(Field::at(176), position);
            proof.set(
                Field::at(32),
                angles.map(|angle| f32::from(angle) * 360. / 65536.),
            );
        };
        match self {
            Anchor::World(position, yaw) => world(position, [0, yaw, 0]),
            Anchor::RotatedWorld(position, angles) => world(position, angles),
            Anchor::ScaledWorld {
                position,
                angles,
                scale,
            } => {
                world(position, angles);
                // Override the PEL Euler order for 32AA44 and 327608.
                // Property 30 makes 31C3A8 multiply the scales.
                proof.set(Field::at(4), 0xau32 | (1 << 4) | (1 << 30));
                proof.set(Field::at(71), 4u8);
                proof.set(Field::at(48), [scale; 3]);
            }
            Anchor::Joint {
                parent,
                joint,
                offset,
            }
            | Anchor::ScaledJoint {
                parent,
                joint,
                offset,
                ..
            }
            | Anchor::JointPose {
                parent,
                joint,
                offset,
            }
            | Anchor::JointYaw {
                parent,
                joint,
                offset,
                ..
            }
            | Anchor::JointAngles {
                parent,
                joint,
                offset,
                ..
            } => {
                if let Some(offset) = offset {
                    proof.set(Field::at(16), offset);
                }
                let mut properties = 0x28u32 | u32::from(offset.is_some());
                if let Anchor::ScaledJoint { scale, .. } = self {
                    // 31C3A8 multiplies the PEL scale. 31D92C still applies the
                    // parent scale once, independently of the joint-local offset.
                    properties |= 1 << 30;
                    proof.set(Field::at(48), [scale; 3]);
                }
                if matches!(self, Anchor::JointPose { .. }) {
                    // GU 31CC6C keeps explicitly supplied PEL property 7.
                    properties |= 1 << 7;
                    proof.set(Field::at(72), 0u8);
                }
                let angles = match self {
                    Anchor::JointYaw { yaw, .. } => Some([0, yaw, 0]),
                    Anchor::JointAngles { angles, .. } => Some(angles),
                    _ => None,
                };
                if let Some(angles) = angles {
                    properties |= (1 << 1) | (1 << 7);
                    proof.set(Field::at(32), angles.map(|a| f32::from(a) * 360. / 65536.));
                    proof.set(Field::at(72), 2u8);
                }
                proof.set(Field::at(4), properties);
                proof.set(Field::at(12), 2u32);
                proof.set(Field::at(66), joint);
                proof.set(Field::at(70), 0u8);
                proof.set(Field::at(192), parent);
            }
        }
    }
}

pub fn transform_offset(m: &[f32; 16], offset: [f32; 3]) -> [f32; 3] {
    core::array::from_fn(|i| {
        m[12 + i] + m[i] * offset[0] + m[4 + i] * offset[1] + m[8 + i] * offset[2]
    })
}

const DTI_PEL: u32 = 0x1889fdc;

/// A persistent PEL cache for callers that explicitly preload or borrow the resource.
pub type Bank = Emitter<CachedResource>;
/// Immutable path and routes. Each submission acquires a temporary GU reference.
pub type BankSource = Emitter<ResourcePath>;
/// A ready PEL shared across submissions on the game thread. Each clone owns one GU reference.
pub type BankRef = Emitter<ResourceRef>;

/// Route operations shared by [Bank], [BankSource] and [BankRef].
#[derive(Clone, Copy)]
pub struct Emitter<R> {
    routes: &'static [u8],
    resource: R,
}

impl BankSource {
    pub const fn new(path: &'static CStr, routes: &'static [u8]) -> Self {
        Self {
            routes,
            resource: ResourcePath::new(DTI_PEL, path),
        }
    }

    /// Share a single lookup across several routes. Each live particle retains its own PEL.
    ///
    /// # Safety
    /// Open, clone and drop all references on the game thread while the GU resource manager is live.
    pub unsafe fn open(&self) -> Option<BankRef> {
        Some(BankRef {
            routes: self.routes,
            resource: unsafe { self.resource.open() }?,
        })
    }
}

impl Bank {
    pub const fn new(path: &'static CStr, routes: &'static [u8]) -> Self {
        Self {
            routes,
            resource: CachedResource::new(DTI_PEL, path),
        }
    }

    /// Queue the PEL and its dependencies on GU's resource loader.
    ///
    /// # Safety
    /// Call on the game thread after the native resource manager is initialized.
    pub unsafe fn preload(&self) {
        unsafe { self.resource.preload() };
    }

    /// Borrow the process-lifetime PEL resource for custom particle units.
    ///
    /// # Safety
    /// Call on the game thread after the native resource manager is initialized.
    pub unsafe fn resource(&self) -> u32 {
        unsafe { self.resource.get() }.unwrap_or(0)
    }
}

/// Each valid 3268D8 handle owns a registration until its selector batch ends.
struct ManagerHandle {
    manager: u32,
    handle: u32,
    id: u32,
}

impl ManagerHandle {
    unsafe fn acquire(manager: u32, pel: u32) -> Option<Self> {
        let acquire: unsafe extern "C" fn(u32, u32, u32) -> u32 =
            unsafe { core::mem::transmute(entry(0x3268d8)) };
        let handle = unsafe { Object::at(acquire(manager, pel, 0)) }?;
        let id = handle.get(Field::<u32>::at(4));
        if id == u32::MAX {
            return None;
        }
        Some(Self {
            manager,
            handle: handle.addr(),
            id,
        })
    }
}

impl Drop for ManagerHandle {
    fn drop(&mut self) {
        let release: unsafe extern "C" fn(u32, u32, u32) =
            unsafe { core::mem::transmute(entry(0x326c78)) };
        unsafe { release(self.manager, self.handle, 0) };
    }
}

impl<R: Resource> Emitter<R> {
    /// Spawn the selectors in this route using a world or joint anchor.
    ///
    /// # Safety
    /// Call on the game thread. A joint anchor must have a live particle parent.
    pub unsafe fn emit(&self, route: usize, anchor: Anchor) {
        unsafe { self.emit_tracked(route, anchor, |_| {}) };
    }

    /// Report every accepted unit, including routes with more than 32 layers.
    ///
    /// # Safety
    /// The same game thread and attachment requirements as `emit` apply.
    pub unsafe fn emit_tracked(&self, route: usize, anchor: Anchor, mut accepted: impl FnMut(u32)) {
        let Some((first, count)) = self.route(route) else {
            return;
        };
        unsafe { self.emit_selectors(first..first + count, |_| anchor, |_, unit| accepted(unit)) };
    }

    /// Submit a route with a separate anchor for each layer, indexed from zero.
    /// Layers share the same native particle resource handle.
    ///
    /// # Safety
    /// The same game thread and attachment requirements as `emit` apply.
    pub unsafe fn emit_with_anchors(&self, route: usize, mut anchor: impl FnMut(usize) -> Anchor) {
        let Some((first, count)) = self.route(route) else {
            return;
        };
        unsafe {
            self.emit_selectors(
                first..first + count,
                |selector| anchor(usize::from(selector - first)),
                |_, _| {},
            )
        };
    }

    fn route(&self, route: usize) -> Option<(u16, u16)> {
        let &[lo, hi, count_lo, count_hi] = self.routes.as_chunks::<4>().0.get(route)?;
        Some((
            u16::from_le_bytes([lo, hi]),
            u16::from_le_bytes([count_lo, count_hi]),
        ))
    }

    pub fn layer_count(&self, route: usize) -> Option<u16> {
        self.route(route).map(|(_, count)| count)
    }

    /// Spawn pending layers for a route with at most 32 layers. The returned
    /// mask contains only layers awaiting a successful submission.
    ///
    /// # Safety
    /// Call on the game thread with a live anchor.
    pub unsafe fn emit_layers(
        &self,
        route: usize,
        anchor: Anchor,
        pending: u32,
        mut accepted: impl FnMut(usize, u32),
    ) -> u32 {
        let Some((first, count)) = self.route(route) else {
            return 0;
        };
        if count == 0 || count > 32 {
            return 0;
        }
        let mut remaining = pending & (u32::MAX >> (32 - count));
        if remaining == 0 {
            return 0;
        }
        let requested = (0..count)
            .filter(|&i| pending & (1 << i) != 0)
            .map(|i| first + i);
        unsafe {
            self.emit_selectors(
                requested,
                |_| anchor,
                |selector, unit| {
                    let layer = usize::from(selector - first);
                    remaining &= !(1 << layer);
                    accepted(layer, unit);
                },
            );
        }
        remaining
    }

    unsafe fn emit_selectors(
        &self,
        selectors: impl Iterator<Item = u16>,
        mut anchor: impl FnMut(u16) -> Anchor,
        mut accepted: impl FnMut(u16, u32),
    ) {
        unsafe {
            let Some(manager) = singleton(0x188a0d4) else {
                return;
            };
            if singleton(0x2126f48).is_none() {
                return;
            }
            // 326990 retains the PEL on first registration, before the lookup expires.
            let Some(handle) = self
                .resource
                .with_ready(|pel| ManagerHandle::acquire(manager.addr(), pel))
            else {
                return;
            };
            let id = handle.id;
            let allocate: unsafe extern "C" fn(u32, u32) -> u32 =
                core::mem::transmute(entry(0x3288c4));
            let init: unsafe extern "C" fn(u32) = core::mem::transmute(entry(0x328900));
            let spawn: unsafe extern "C" fn(u32, u32, u32, u32, u32, u32) -> u32 =
                core::mem::transmute(entry(0x3267d0));
            for selector in selectors {
                let Some(unit) = Object::at(allocate(416, 16)) else {
                    continue;
                };
                init(unit.addr());
                anchor(selector).write_proof(unit.embedded(128));
                if spawn(manager.addr(), unit.addr(), id, 1, u32::from(selector), 0) == 0 {
                    let vtable: *const usize = unit.get(Field::at(0));
                    let destroy: unsafe extern "C" fn(u32) =
                        core::mem::transmute(vtable.add(1).read());
                    destroy(unit.addr());
                } else {
                    accepted(selector, unit.addr());
                }
            }
        }
    }
}

/// Check the model resource path of a GU type-5 generator.
///
/// # Safety
/// Use the live definition supplied to the `ModelRenderer` callback.
pub unsafe fn model_path_starts_with(params: u32, prefix: &[u8]) -> bool {
    params != 0
        && prefix.len() <= 48
        && unsafe {
            core::slice::from_raw_parts((params + 80) as *const u8, prefix.len()) == prefix
        }
}

/// Draw from GU's particle RNG (`0xAECE50` / `0xB91E68`), independently of combat/scene rolls.
///
/// # Safety
/// Call only on the game's particle thread.
pub unsafe fn random_u32() -> u32 {
    unsafe {
        let Some(manager) = singleton(0x2126554) else {
            return 0;
        };
        let draw: unsafe extern "C" fn(u32, u32) -> u32 = core::mem::transmute(entry(0xb91e68));
        draw(manager.addr(), 1)
    }
}
