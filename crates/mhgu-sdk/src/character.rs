//! Scoped game-thread handle to a live GU `uFestaChar` actor.
//!
//! `uFestaChar` (4976 B, derived from `uModel`) is GU 1.4's shared base class for hunters
//! (`uPlayerBase` / `uPlayerQuest` / `uPlayerLobby`), weapon parts (`uPlWeapon`), and monsters
//! (`uEnemyCharacter` / `uEnemyBase` / `uEnemy` / `uFestaEnemy`).
//!
//! `Character<'a>` owns no native resources and must never be retained past the active
//! game-thread callback. Subclass-specific capabilities live on [`crate::hunter::Hunter`],
//! [`crate::monster::context::MonsterContext`], and [`crate::combat::collision::hurt::Monster`].

use crate::{
    geometry::{Angle, world_offset},
    memory::{Field, Object, entry, singleton},
    motion::MotionFrame,
};

const SCENE_FRAMES: Field<f32> = Field::at(28);
const POSITION: Field<[f32; 3]> = Field::at(64);
const SCALE: Field<[f32; 3]> = Field::at(96);
const MODEL_PTR: Field<u32> = Field::at(240);
const JOINT_DATA: Field<u32> = Field::at(1172);
const JOINT_MAP: Field<u32> = Field::at(1176);
const PACKED_MOTION: Field<u16> = Field::at(1204);
const MOTION_FLAGS: Field<u8> = Field::at(1206);
const MOTION_BLEND: Field<f32> = Field::at(1268);
const MOTION_NEXT: Field<f32> = Field::at(1276);
const MOTION_FRAME: Field<f32> = Field::at(1280);
const MOTION_END: Field<f32> = Field::at(1284);
const MOTION_RESTART: Field<f32> = Field::at(1288);
const MODEL_YAW: Field<u16> = Field::at(4076);
const AREA: Field<u8> = Field::at(4180);

/// Borrowed handle to a live GU `uFestaChar` actor valid only for the current game-thread callback.
#[repr(transparent)]
#[derive(Clone, Copy)]
pub struct Character<'a>(Object<'a>);

impl<'a> Character<'a> {
    pub(crate) fn from_object(actor: Object<'a>) -> Self {
        Self(actor)
    }

    pub(crate) fn object(self) -> Object<'a> {
        self.0
    }

    /// Wrap a raw GU `uFestaChar` pointer on the game thread.
    ///
    /// # Safety
    /// `actor` must point to a live GU `uFestaChar` (or derived class) for the duration of `'a`.
    pub unsafe fn from_raw(actor: u32) -> Option<Self> {
        unsafe { Object::at(actor) }.map(Self)
    }

    pub fn actor_address(self) -> u32 {
        self.0.addr()
    }

    /// Runtime MT Framework DTI class name from `vtable[5]` (`getDTI()->mName`), e.g. `"uEm001_00"`.
    pub fn class_name(self) -> Option<&'static str> {
        let vtable = unsafe { *(self.0.addr() as *const *const u32) };
        if vtable.is_null() {
            return None;
        }
        let fn_addr = unsafe { *vtable.add(5) };
        if fn_addr == 0 {
            return None;
        }
        let get_dti: unsafe extern "C" fn(u32) -> *const *const core::ffi::c_char =
            unsafe { core::mem::transmute(fn_addr) };
        let dti = unsafe { get_dti(self.0.addr()) };
        if dti.is_null() {
            return None;
        }
        let name_ptr = unsafe { *dti.add(1) };
        if name_ptr.is_null() {
            return None;
        }
        unsafe { core::ffi::CStr::from_ptr(name_ptr) }.to_str().ok()
    }

    /// Model root coordinates in world space (`actor + 64`).
    ///
    /// For monsters this includes GU `A8138` visual offsets; use
    /// `MonsterContext::simulation_position()` when simulation coordinates are required.
    pub fn position(self) -> [f32; 3] {
        self.0.get(POSITION)
    }

    /// Three-axis model scale (`actor + 96`).
    pub fn scale(self) -> [f32; 3] {
        self.0.get(SCALE)
    }

    /// Whether GU has bound an `rModel` to this actor (`actor + 240`, set by `939DA4`).
    pub fn has_model(self) -> bool {
        self.0.get(MODEL_PTR) != 0
    }

    /// Area index recorded on this character (`actor + 4180`).
    pub fn area(self) -> u8 {
        self.0.get(AREA)
    }

    /// Model heading (`actor + 4076`, low 16 bits, 65536 units per turn).
    ///
    /// Note that monster simulation yaw lives on `status + 84` (`MonsterContext::yaw()`) and
    /// hunter target yaw lives on `actor + 5280` (`Hunter::target_yaw()`).
    pub fn model_yaw(self) -> u16 {
        self.0.get(MODEL_YAW)
    }

    /// Transform a local offset by this character's model root position and `model_yaw()`.
    pub fn model_world_offset(self, offset: [f32; 3]) -> ([f32; 3], u16) {
        let yaw = self.model_yaw();
        (world_offset(self.position(), Angle::from_units(yaw), offset), yaw)
    }

    /// Unscaled scene frame delta recorded on this actor (`actor + 28`).
    pub fn scene_frames(self) -> f32 {
        self.0.get(SCENE_FRAMES)
    }

    /// Snapshot of the primary GU motion layer (`actor + 1200`).
    pub fn motion_frame(self) -> MotionFrame {
        MotionFrame {
            frame: self.0.get(MOTION_FRAME),
            next: self.0.get(MOTION_NEXT),
            end: self.0.get(MOTION_END),
            restart: self.0.get(MOTION_RESTART),
            blend: self.0.get(MOTION_BLEND),
            ended: self.motion_ended(),
        }
    }

    /// Current sample on the active primary GU animation track (`actor + 1280`).
    pub fn motion_sample(self) -> f32 {
        self.0.get(MOTION_FRAME)
    }

    /// GU's packed primary motion slot including its bound bank (`actor + 1204`).
    pub fn packed_motion(self) -> u16 {
        self.0.get(PACKED_MOTION)
    }

    /// Whether GU has set the native terminal flag on the primary motion layer
    /// (`actor + 1206 & 4 != 0`, matching GU `950BCC` / `B0A84`).
    pub fn motion_ended(self) -> bool {
        self.0.get(MOTION_FLAGS) & 4 != 0
    }

    /// Select a named animation on slot zero of each matching GU material.
    /// A missing model, animation set, or clip is a no-op. Selecting an
    /// already playing clip leaves its frame alone. No model pointers escape.
    pub fn select_material_animation(self, group: u8, name: &core::ffi::CStr) -> bool {
        let count = self.0.get::<u32>(Field::at(252));
        if count == 0 || self.0.get::<u32>(Field::at(248)) == 0 {
            return false;
        }
        unsafe {
            let get: unsafe extern "C" fn(u32, u32) -> u32 = core::mem::transmute(entry(0x890adc));
            let find: unsafe extern "C" fn(u32, *const core::ffi::c_char) -> i32 =
                core::mem::transmute(entry(0xb0bb0c));
            let play: unsafe extern "C" fn(u32, u32, u16) -> u32 =
                core::mem::transmute(entry(0xb0cab0));
            let mut found = false;
            for i in 0..count {
                let Some(mat) = Object::at(get(self.0.addr(), i)) else {
                    continue;
                };
                if (mat.get::<u32>(Field::at(24)) >> 22) as u8 != group {
                    continue;
                }
                let Some(set) = Object::at(mat.get(Field::at(116))) else {
                    continue;
                };
                if set.get::<u32>(Field::at(16)) == 0 {
                    continue;
                }
                let Ok(index) = u16::try_from(find(set.addr(), name.as_ptr())) else {
                    continue;
                };
                if index == u16::MAX {
                    continue;
                }
                if mat.get::<u16>(Field::at(80)) != index {
                    play(mat.addr(), 0, index);
                }
                found = true;
            }
            found
        }
    }

    /// Read one bit from GU's 512-bit model draw-group visibility mask (`actor + 272`, GU `890770`).
    pub fn draw_group_visible(self, group: u16) -> bool {
        if group >= 512 {
            return false;
        }
        let word = self
            .0
            .get::<u32>(Field::at(272 + 4 * usize::from(group >> 5)));
        (word & (1u32 << (group & 31))) != 0
    }

    /// Update one bit in GU's 512-bit model draw-group visibility mask (GU `8907C0`).
    ///
    /// # Safety
    /// The caller must hold exclusive/valid write permission on this live model on the game thread.
    pub unsafe fn set_draw_group_visible(self, group: u16, visible: bool) {
        if group < 512 {
            let set: unsafe extern "C" fn(u32, u32, u32) =
                unsafe { core::mem::transmute(entry(0x8907c0)) };
            unsafe { set(self.0.addr(), u32::from(visible), group.into()) };
        }
    }

    /// Native particle attachment parent (`vtable + 304`, GU `6BE88`), once the skeleton is ready.
    pub fn particle_parent(self) -> Option<u32> {
        if self.0.get(JOINT_DATA) == 0 || self.0.get(JOINT_MAP) == 0 {
            return None;
        }
        unsafe {
            let vtable: *const usize = self.0.get(Field::at(0));
            let get: unsafe extern "C" fn(u32) -> u32 =
                core::mem::transmute(vtable.add(304 / 4).read());
            let parent = get(self.0.addr());
            (parent != 0).then_some(parent)
        }
    }

    /// World translation of a mapped joint (`0..=254`) via `vtable + 208` (`53AAD8`).
    pub fn joint_position(self, joint: u16) -> Option<[f32; 3]> {
        Some(self.mapped_joint(joint)?.get(Field::at(48)))
    }

    /// Column-major world transform of a mapped joint (`0..=254`) via `vtable + 208` (`53AAD8`).
    pub fn joint_transform(self, joint: u16) -> Option<[f32; 16]> {
        Some(self.mapped_joint(joint)?.get(Field::at(0)))
    }

    /// World translation of a joint resolved directly via GU `0xC1628` (bypassing `53AAD8`).
    ///
    /// Returns `None` when the joint is unmapped (filtering GU's `actor + 176` root fallback).
    pub fn direct_joint_position(self, joint: u32) -> Option<[f32; 3]> {
        Some(self.direct_joint(joint)?.get(Field::at(48)))
    }

    /// Column-major world transform of a joint resolved directly via GU `0xC1628`.
    pub fn direct_joint_transform(self, joint: u32) -> Option<[f32; 16]> {
        Some(self.direct_joint(joint)?.get(Field::at(0)))
    }

    /// Raw address of a joint matrix resolved directly via GU `0xC1628` (borrowed for this call).
    ///
    /// Used by runtime hooks on `53AAD8` (such as extended weapon joints) that must avoid
    /// re-entering `vtable + 208`.
    pub fn direct_joint_matrix_addr(self, joint: u32) -> Option<u32> {
        self.direct_joint(joint).map(Object::addr)
    }

    fn mapped_joint(self, joint: u16) -> Option<Object<'a>> {
        let map = unsafe { Object::at(self.0.get(JOINT_MAP)) }?;
        if joint > 254
            || self.0.get(JOINT_DATA) == 0
            || map.get::<u8>(Field::at(usize::from(joint))) == 255
        {
            return None;
        }
        let vt = unsafe { Object::at(self.0.get(Field::at(0))) }?;
        let get: unsafe extern "C" fn(u32, u32) -> u32 =
            unsafe { core::mem::transmute(vt.get::<u32>(Field::at(208))) };
        unsafe { Object::at(get(self.0.addr(), u32::from(joint))) }
    }

    fn direct_joint(self, joint: u32) -> Option<Object<'a>> {
        if self.0.get(JOINT_DATA) == 0 || self.0.get(JOINT_MAP) == 0 {
            return None;
        }
        let get: unsafe extern "C" fn(u32, u32) -> u32 =
            unsafe { core::mem::transmute(entry(0xc1628)) };
        let matrix = unsafe { get(self.0.addr(), joint) };
        // GU returns the actor root matrix for unmapped or negative indices.
        if matrix == 0 || matrix == self.0.addr() + 176 {
            return None;
        }
        unsafe { Object::at(matrix) }
    }

    /// Collision-pass joint lookup (`joint < 1000`, `vtable + 208`) used by `combat::collision::hurt`.
    pub(crate) fn virtual_joint_transform(self, joint: u16) -> Option<[f32; 16]> {
        if joint >= 1000 {
            return None;
        }
        let vtable = self.0.get::<*const usize>(Field::at(0));
        let get: unsafe extern "C" fn(u32, i32) -> u32 =
            unsafe { core::mem::transmute(vtable.add(208 / 4).read()) };
        let matrix = unsafe { Object::at(get(self.0.addr(), i32::from(joint))) }?;
        Some(matrix.get(Field::at(0)))
    }

    /// Region of the current floor triangle. GU 1815A4 decodes the
    /// high byte of the SBC attribute into the contact at actor +4192.
    pub fn floor_zone(self) -> u8 {
        self.0.get(Field::at(4197))
    }

    /// GU 1819B8 records a second candidate at +4256 only when its
    /// validity byte is set. Its contact starts at +4272.
    pub fn secondary_floor_zone(self) -> Option<u8> {
        (self.0.get::<u8>(Field::at(4260)) != 0).then(|| self.0.get(Field::at(4277)))
    }

    /// Query the floor and highest special surface at `position` using this character's native
    /// collision masks (`vtable + 168/+172`, GU `18192C`) with default tolerance `1.0`.
    pub fn ground_heights(self, position: [f32; 3]) -> Option<(f32, Option<f32>)> {
        self.ground_heights_with_tolerance(position, 1.)
    }

    /// Sample the floor and a shallow special surface within `depth` below the local floor.
    pub fn ground_heights_with_tolerance(
        self,
        position: [f32; 3],
        depth: f32,
    ) -> Option<(f32, Option<f32>)> {
        unsafe {
            let manager = singleton(0x21270e0)?;
            let mut hit = [0u32; 12];
            let pos = [position[0], position[1], position[2], 0.];
            let mut floor = 0f32;
            let query: unsafe extern "C" fn(
                u32,
                u32,
                *const f32,
                *const f32,
                u32,
                *mut f32,
                *mut u32,
                u32,
                u32,
                u32,
            ) -> u32 = core::mem::transmute(entry(0x18192c));
            if query(
                manager.addr(),
                self.0.addr(),
                pos.as_ptr(),
                pos.as_ptr(),
                u32::from(self.area()),
                &mut floor,
                hit.as_mut_ptr(),
                0,
                0,
                0,
            ) != 1
            {
                return None;
            }
            let surface = f32::from_bits(hit[5]);
            Some((
                floor,
                (surface > -100000. && surface >= floor - depth).then_some(surface),
            ))
        }
    }

    /// Probe the active area's floor height at `position` using this character's collision mask.
    pub fn floor_at(self, position: [f32; 3]) -> Option<f32> {
        self.ground_heights(position).map(|(floor, _)| floor)
    }
}
