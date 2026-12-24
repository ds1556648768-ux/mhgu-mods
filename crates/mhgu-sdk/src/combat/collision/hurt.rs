//! Monster hurt volumes for effects that only need geometric contact.
use crate::character::Character;
use crate::combat::hit::PartPriority as Priority;
pub use crate::entity::MonsterSpawn;
use crate::entity::roster::{
    MONSTER_ID, REVISION, ROSTER, ROSTER_SLOTS, SET_ID, initialized, living, roster_actor,
};
use crate::hunter::Hunter;
use crate::memory::{Field, Object, entry, singleton};
use crate::particle::{Anchor, Bank, transform_offset};
use crate::sync::Shared;

mod ground_hold;
pub use ground_hold::{
    GroundHold, GroundHoldService, end_ground_hold_replica, initialize_ground_hold,
    prepare_ground_topple, publish_ground_hold,
};

const BACKGROUND: u32 = 0x21270e0;
const AREA: Field<u8> = Field::at(4180);
const OWNED: Field<u8> = Field::at(29728);

core::arch::global_asm!(
    ".syntax unified",
    ".arm",
    ".fpu vfpv3",
    ".text",
    ".align 2",
    ".global mhgu_monster_part_scale",
    ".hidden mhgu_monster_part_scale",
    ".type mhgu_monster_part_scale,%function",
    "mhgu_monster_part_scale:",
    "push {{r4,lr}}",
    "blx r2",
    "vmov r0,s0",
    "pop {{r4,pc}}",
    ".global mhgu_physical_hitzone",
    ".hidden mhgu_physical_hitzone",
    ".type mhgu_physical_hitzone,%function",
    "mhgu_physical_hitzone:",
    "ldr ip,[sp]",
    "push {{r4,lr}}",
    "sub sp,sp,#16",
    "str r3,[sp,#4]",
    "add r3,sp,#8",
    "mov r4,#0",
    "str r4,[sp]",
    // 16DD78 returns max(weighted cut, weighted blunt) in S0. Pass
    // (100, 0) or (0, 100) in S0/S1 to isolate one corrected channel.
    "vmov s0,r4",
    "vmov s1,r4",
    "ldr r4,[sp,#28]",
    "cmp r4,#0",
    "movw r4,#0",
    "movt r4,#0x42c8",
    "vmoveq s0,r4",
    "vmovne s1,r4",
    "blx ip",
    "vmov r0,s0",
    "add sp,sp,#16",
    "pop {{r4,pc}}",
);
unsafe extern "C" {
    fn mhgu_monster_part_scale(actor: u32, part: u32, method: usize) -> u32;
    fn mhgu_physical_hitzone(
        manager: u32,
        monster: u32,
        row: u32,
        zone: u32,
        method: usize,
        blunt: u32,
    ) -> u32;
}

impl MonsterSpawn {
    /// Capture the identity of a living target in the hunter's area.
    ///
    /// # Safety
    /// GU's damage dispatcher must have supplied the live hunter and target.
    #[doc(hidden)]
    pub unsafe fn from_damage_target(owner: u32, target: u32) -> Option<Self> {
        let owner = unsafe { Object::at(owner) }?;
        let monster = unsafe { Object::at(target) }?;
        let area = owner.get(AREA);
        let status = live_status(monster, area)?;
        Some(Self::from_live(monster, status))
    }

    /// # Safety
    /// GU's damage dispatcher must have supplied the live hunter and target.
    #[doc(hidden)]
    pub unsafe fn from_owned_damage_target(hunter: u32, target: u32) -> Option<Self> {
        let monster = unsafe { Object::at(target) }?;
        if monster.get(OWNED) == 0 {
            return None;
        }
        unsafe { Self::from_damage_target(hunter, target) }
    }
}

pub use crate::scene::QuestRank;

pub(crate) fn drop_material(actor: Object<'_>, position: [f32; 3]) -> bool {
    let drop: unsafe extern "C" fn(u32, &[f32; 3], u32, u32) -> u32 =
        unsafe { core::mem::transmute(entry(0xac0ec)) };
    unsafe { drop(actor.addr(), &position, 100, 0) != 0 }
}

/// A living monster in the local hunter's area during this collision pass.
#[repr(C)]
pub struct Monster<'a> {
    actor: Object<'a>,
    status: Object<'a>,
    spawn: MonsterSpawn,
    area: u8,
    slot: u8,
}

impl Monster<'_> {
    #[doc(hidden)]
    pub fn actor_address(&self) -> u32 {
        self.actor.addr()
    }

    /// Borrow the underlying live `uFestaChar` character handle.
    pub fn character(&self) -> Character<'_> {
        Character::from_object(self.actor)
    }

    /// Whether effects on this collision target belong to GU's displayed area.
    pub fn in_displayed_area(&self) -> bool {
        crate::scene::Scene::active_area().is_none_or(|active| active == self.area)
    }

    pub fn spawn(&self) -> MonsterSpawn {
        self.spawn
    }

    /// Whether this console controls this monster's simulation in GU.
    pub fn locally_owned(&self) -> bool {
        self.actor.get(OWNED) != 0
    }

    /// Maximum HP in the active GU quest status record.
    pub fn max_health(&self) -> u32 {
        self.status.get::<i32>(Field::at(884)).max(0) as u32
    }

    /// Ask GU to place this monster's ordinary shiny in the current area.
    /// AC0EC uses the quest's rHagi row, monster quota, floor and native pickup pool.
    pub fn drop_material(&self, position: [f32; 3]) -> bool {
        drop_material(self.actor, position)
    }

    /// Initial stagger threshold for this part at the current quest scaling,
    /// using the same DTT row and monster multipliers as GU 99DB8.
    pub fn stagger_limit(&self, part: u8) -> u16 {
        if part >= 8 {
            return 0;
        }
        unsafe {
            let tune = self.actor.get::<u32>(Field::at(30188));
            let rows = *((tune + 104) as *const *const u16);
            let base = *rows.add(5 * usize::from(part));
            if base == 0 {
                return 0;
            }
            let actor = self.actor.addr();
            let quest: unsafe extern "C" fn(u32, u32) -> u32 = core::mem::transmute(entry(0xbaaac));
            let quest_scale = *((quest(actor, 2) + 12) as *const f32);
            let table = *(actor as *const *const usize);
            let scale = |offset: usize| {
                f32::from_bits(mhgu_monster_part_scale(
                    actor,
                    u32::from(part),
                    *table.add(offset / 4),
                ))
            };
            let limit = quest_scale * scale(844) * f32::from(base);
            if self.actor.get::<u8>(Field::at(46880)) != 0 {
                (limit * scale(380)) as u16
            } else {
                (limit as u16).max(1)
            }
        }
    }

    /// Bitmask of stagger parts whose current body hitzones accept native KO (GU 9DB54).
    pub fn stun_parts(&self) -> u8 {
        let zones = core::array::from_fn::<_, 8, _>(|i| {
            let address = self.status.get(Field::at(1048 + 4 * i));
            unsafe { Object::at(address) }.is_some_and(|zone| zone.get::<u8>(Field::at(8)) != 0)
        });
        active_rows(self.actor).fold(0, |mask, (_, row, _)| {
            let zone = usize::from(row.get::<u8>(Field::at(6)));
            let part = row.get::<u8>(Field::at(8));
            if part < 8 && zones.get(zone) == Some(&true) {
                mask | 1 << part
            } else {
                mask
            }
        })
    }

    /// The current DTT break stage accepts cutting buildup (GU 711F8, 97DDC).
    pub fn part_has_cut_break(&self, part: u8) -> bool {
        if part >= 8 {
            return false;
        }
        let Some(tune) = (unsafe { Object::at(self.actor.get(Field::at(30188))) }) else {
            return false;
        };
        let Some(rows) = (unsafe { Object::at(tune.get(Field::at(104))) }) else {
            return false;
        };
        let entry = 10 * usize::from(part);
        let stage = self.status.get::<u8>(Field::at(957 + 12 * usize::from(part)));
        rows.get::<u16>(Field::at(entry)) != 0
            && rows.get::<u16>(Field::at(entry + 2)) > u16::from(stage)
            && (rows.get::<u8>(Field::at(entry + 4)) == 1
                || rows.get::<u8>(Field::at(entry + 5)) == 1)
    }

    /// Add native cutting buildup to the part's break counter (GU 176AD0).
    pub fn queue_cut_buildup(&self, part: u8, amount: u16) {
        if part < 8 && amount != 0 && self.locally_owned() {
            unsafe {
                let actor = self.actor.addr();
                let table = *(actor as *const *const usize);
                let add: unsafe extern "C" fn(u32, u32, u32, u32, u32, u32) =
                    core::mem::transmute(*table.add(1036 / 4));
                add(
                    actor,
                    u32::from(part),
                    1,
                    u32::from(amount.min(i16::MAX as u16)),
                    0,
                    0,
                );
            }
        }
    }

    /// Current GU defense multiplier (`status + 904`) applied to incoming damage.
    pub fn defense_rate(&self) -> f32 {
        let rate = self.status.get::<f32>(Field::at(904));
        if rate.is_finite() && rate > 0. {
            rate
        } else {
            1.
        }
    }

    /// Queue damage on a GU stagger part without marking a new hit.
    /// Returns GU `9D6F8`'s accepted positive damage, or `0` when skipped.
    pub fn queue_part_damage(&self, part: u8, amount: u16) -> u32 {
        self.queue_damage(part, amount, false)
    }

    /// Queue a hit on a GU stagger part. GU 97DDC evaluates the resulting
    /// part threshold and chooses the reaction using the monster's native rules.
    /// Returns GU `9D6F8`'s accepted positive damage, or `0` when skipped.
    pub fn queue_part_hit(&self, part: u8, amount: u16) -> u32 {
        self.queue_damage(part, amount, true)
    }

    /// Add KO buildup directly to the monster's native stun accumulator (`status + 1234`).
    pub fn add_stun(&self, amount: u16) {
        if amount == 0 || !self.locally_owned() {
            return;
        }
        let field = Field::<u16>::at(1234);
        self.status
            .set(field, self.status.get(field).saturating_add(amount));
    }

    fn queue_damage(&self, part: u8, amount: u16, hit: bool) -> u32 {
        if amount == 0 || part >= 8 || !self.locally_owned() {
            return 0;
        }
        if hit {
            // 176AD0 marks the hit separately from its 9D6F8 damage submission.
            self.status.set(Field::at(1092), 1u8);
        }
        unsafe {
            let queue: unsafe extern "C" fn(u32, u32, u32, u32) -> i32 =
                core::mem::transmute(entry(0x9d6f8));
            queue(
                self.actor.addr(),
                u32::from(part),
                u32::from(amount.min(i16::MAX as u16)),
                0,
            )
            .max(0) as u32
        }
    }

    /// GU room member currently controlling a replicated monster.
    pub fn network_controller(&self) -> Option<u8> {
        self.spawn.controller(self.actor, self.status)
    }

    /// This client's roster slot for the current spawn.
    pub fn local_slot(&self) -> u8 {
        self.slot
    }

    /// Stagger part and joint of each enabled GU body volume, in native row order.
    pub fn hurt_part_joints(&self) -> impl Iterator<Item = (u8, u16)> + '_ {
        active_rows(self.actor).filter_map(|(_, row, _)| {
            let joint = row.get::<u16>(Field::at(0));
            (joint < 1000).then(|| (row.get(Field::at(8)), joint))
        })
    }

    /// Joints used by current, enabled body hurt volumes in native row order.
    pub fn hurt_joints(&self) -> impl Iterator<Item = u16> + '_ {
        self.hurt_part_joints().map(|(_, joint)| joint)
    }

    /// Test a sphere against enabled body volumes without submitting damage.
    pub fn overlaps(&self, center: [f32; 3], radius: f32) -> bool {
        if radius <= 0. || !radius.is_finite() || !center.into_iter().all(f32::is_finite) {
            return false;
        }
        let [x, y, z] = center;
        let sphere = [x, y, z, radius];
        active_rows(self.actor).any(|(_, row, flags)| {
            let (kind, shape) = expand_shape(self.actor, row, flags);
            match kind {
                1 => {
                    let delta = core::array::from_fn(|i| center[i] - shape.start[i]);
                    let reach = radius + shape.radius;
                    dot(delta, delta) <= reach * reach
                }
                2 | 3 => {
                    let offset = if kind == 2 { 0x168198 } else { 0x168280 };
                    let query: unsafe extern "C" fn(*const f32, *const Capsule, *mut f32) -> u32 =
                        unsafe { core::mem::transmute(entry(offset)) };
                    let mut point = [0.; 4];
                    unsafe { query(sphere.as_ptr(), &shape, point.as_mut_ptr()) != 0 }
                }
                _ => false,
            }
        })
    }

    /// World translation of a bone in the monster's current skeleton.
    pub fn joint_position(&self, joint: u16) -> Option<[f32; 3]> {
        let matrix = live_joint_matrix(self.actor, joint)?;
        let position = [matrix[12], matrix[13], matrix[14]];
        position
            .iter()
            .all(|axis| axis.is_finite())
            .then_some(position)
    }

    /// Emit at a live bone with fixed world yaw. GU tracks the particle's
    /// model parent through the same attachment used by its monster effects.
    pub fn emit_joint_particle(
        &self,
        bank: &Bank,
        route: usize,
        joint: u16,
        accepted: impl FnMut(u32),
    ) {
        if self.in_displayed_area()
            && self.joint_position(joint).is_some()
            && let Some(parent) = self.character().particle_parent()
        {
            unsafe {
                bank.emit_tracked(
                    route,
                    Anchor::JointYaw {
                        parent,
                        joint: joint as i16,
                        offset: None,
                        yaw: 0,
                    },
                    accepted,
                )
            };
        }
    }
}

/// GU monster identity and contact relative to a hurt volume's joint.
#[derive(Clone, Copy)]
#[repr(C)]
pub struct Contact {
    pub set_id: u16,
    pub revision: u8,
    pub row: u8,
    pub part: u16,
    pub offset: [f32; 3],
}

/// A monster part and an impact point in its joint's local coordinates.
/// This value can be kept across passes. Its position is resolved against the
/// current roster before any native object is accessed.
#[derive(Clone, Copy)]
#[repr(C)]
pub struct Target {
    slot: u8,
    monster: u32,
    status: u32,
    id: u16,
    area: u8,
    joint: u16,
    contact: Contact,
}

impl Target {
    /// The GU roster slot on this console, which can differ between peers.
    pub fn local_slot(&self) -> u8 {
        self.slot
    }

    pub fn spawn(&self) -> MonsterSpawn {
        MonsterSpawn {
            kind: self.id,
            set_id: self.contact.set_id,
            revision: self.contact.revision,
        }
    }

    pub fn contact(&self) -> Contact {
        self.contact
    }

    /// Resolve this contact while the owner's action is being updated.
    ///
    /// # Safety
    /// The owner must be a live controlled quest hunter on the game thread.
    pub unsafe fn position_for(&self, owner: u32) -> Option<[f32; 3]> {
        HurtScene(unsafe { Object::at(owner) }?).position(self)
    }
}

#[derive(Debug)]
pub struct LostTarget;

/// A point on a resolved GU body volume. Unlike a joint attachment, a
/// two-joint capsule can bend and stretch between collision passes.
#[derive(Clone, Copy)]
pub struct VolumeAnchor {
    spawn: MonsterSpawn,
    actor: u32,
    area: u8,
    slot: u8,
    row: u8,
    part: u16,
    joints_and_kind: [u16; 3],
    along: f32,
    offset: [f32; 3],
}

impl VolumeAnchor {
    /// Capture GU 16C0C0's hurt row and return the point on its current volume.
    ///
    /// # Safety
    /// Call from a live hunter's resolved monster contact callback with
    /// that callback's hunter, contact and monster, on the game thread.
    pub unsafe fn from_hit(owner: u32, hit: u32, target: u32) -> Option<(Self, [f32; 3])> {
        let scene = HurtScene(unsafe { Object::at(owner) }?);
        let hit = unsafe { Object::at(hit) }?;
        let actor = unsafe { Object::at(target) }?;
        let status = unsafe { Object::at(actor.get(Field::at(5160))) }?;
        let slot = status.get(Field::at(437));
        let monster = scene.monster_at(slot)?;
        if monster.actor.addr() != target {
            return None;
        }
        let address = hit.get::<u32>(Field::at(172));
        let (index, row) = rows(actor).find(|(_, row)| row.addr() == address)?;
        let point = hit.get::<[f32; 3]>(Field::at(32));
        if !point.into_iter().all(f32::is_finite) {
            return None;
        }
        let (kind, shape) = Self::volume(actor, row)?;
        let axis = shape.axis();
        let delta = core::array::from_fn(|i| point[i] - shape.start[i]);
        // Keep the fraction along the segment separately. Transforming the
        // whole impact through the first joint loses the second joint's motion.
        let length_sq = dot(axis, axis);
        let along = if kind != 1 && length_sq > 0. {
            (dot(delta, axis) / length_sq).clamp(0., 1.)
        } else {
            0.
        };
        let radial = core::array::from_fn(|i| delta[i] - along * axis[i]);
        let joints_and_kind: [u16; 3] = row.get(Field::at(0));
        let basis = joint_matrix(actor, joints_and_kind[0]);
        let anchor = Self {
            spawn: monster.spawn(),
            actor: target,
            area: scene.area(),
            slot,
            row: index,
            part: row.get(Field::at(12)),
            joints_and_kind,
            along,
            offset: local_vector(&basis, radial),
        };
        let position = anchor.point(basis, kind, &shape)?;
        Some((anchor, position))
    }

    fn volume(actor: Object<'_>, row: Object<'_>) -> Option<(u32, Capsule)> {
        let flags = row.get::<u16>(Field::at(10));
        if flags & 0x8152 != 0 || part_disabled(actor, row.get(Field::at(12))) {
            return None;
        }
        let (kind, shape) = expand_shape(actor, row, flags);
        (matches!(kind, 1..=3) && shape.radius.is_finite() && shape.radius >= 0.)
            .then_some((kind, shape))
    }

    /// Restrict a prepared attack to this monster via GU 169188 / 169878.
    /// Resolve the anchor again before enqueueing the attack each pass.
    pub fn restrict_contact(&self, contact: super::Contact<'_>) {
        let restrict: unsafe extern "C" fn(u32, u32) -> u32 =
            unsafe { core::mem::transmute(entry(0x169188)) };
        unsafe { restrict(contact.as_raw(), self.actor) };
    }

    /// Re-expand the same active row with the current pose and body scale.
    ///
    /// # Safety
    /// The owner must be a live local or peer quest hunter on the game thread.
    pub unsafe fn position_for(&self, owner: u32) -> Option<[f32; 3]> {
        let scene = HurtScene(unsafe { Object::at(owner) }?);
        let monster = scene.monster_at(self.slot)?;
        let actor = monster.actor;
        if scene.area() != self.area || actor.addr() != self.actor || monster.spawn() != self.spawn
        {
            return None;
        }
        let (_, row) = rows(actor).nth(usize::from(self.row))?;
        if row.get::<[u16; 3]>(Field::at(0)) != self.joints_and_kind
            || row.get::<u16>(Field::at(12)) != self.part
        {
            return None;
        }
        let (kind, shape) = Self::volume(actor, row)?;
        self.point(joint_matrix(actor, self.joints_and_kind[0]), kind, &shape)
    }

    fn point(&self, mut basis: [f32; 16], kind: u32, shape: &Capsule) -> Option<[f32; 3]> {
        basis[12..15].fill(0.);
        let mut radial = transform_offset(&basis, self.offset);
        let axis = shape.axis();
        // Cylinders have flat ends. Keep the offset in the cross section.
        if kind == 3 && dot(axis, axis) > 0. {
            let axial = dot(radial, axis) / dot(axis, axis);
            radial = core::array::from_fn(|i| radial[i] - axial * axis[i]);
        }
        let length_sq = dot(radial, radial);
        let scale = if length_sq > shape.radius * shape.radius {
            shape.radius / libm::sqrtf(length_sq)
        } else {
            1.
        };
        let point =
            core::array::from_fn(|i| shape.start[i] + self.along * axis[i] + scale * radial[i]);
        point.into_iter().all(f32::is_finite).then_some(point)
    }
}

/// Borrowed during a registered style's local-hunter collision pass.
#[repr(transparent)]
pub struct HurtScene<'a>(Object<'a>);

#[repr(C, align(16))]
#[derive(Default)]
struct Capsule {
    start: [f32; 4],
    end: [f32; 4],
    radius: f32,
}

impl Capsule {
    fn axis(&self) -> [f32; 3] {
        core::array::from_fn(|i| self.end[i] - self.start[i])
    }
}

#[repr(C, align(16))]
struct NativeShape {
    bone: u16,
    secondary: u16,
    kind: u16,
    scale_with_joint: u16,
    radius: f32,
    _pad: f32,
    start: [f32; 4],
    end: [f32; 4],
    owner_kind: u32,
    scale: f32,
}

fn vector([x, y, z]: [f32; 3]) -> [f32; 4] {
    [x, y, z, 0.]
}

fn xyz([x, y, z, _]: [f32; 4]) -> [f32; 3] {
    [x, y, z]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a.into_iter().zip(b).map(|(x, y)| x * y).sum()
}

fn local_vector(matrix: &[f32; 16], delta: [f32; 3]) -> [f32; 3] {
    core::array::from_fn(|axis| {
        let i = 4 * axis;
        let basis = [matrix[i], matrix[i + 1], matrix[i + 2]];
        let scale = dot(basis, basis);
        if scale > 0. {
            dot(basis, delta) / scale
        } else {
            0.
        }
    })
}

fn live_status(monster: Object<'_>, area: u8) -> Option<Object<'_>> {
    let excluded: unsafe extern "C" fn(u32) -> u32 =
        unsafe { core::mem::transmute(entry(0x7e11c)) };
    if !initialized(monster)
        || monster.get(AREA) != area
        || unsafe { excluded(monster.addr()) } != 0
    {
        return None;
    }
    let status = unsafe { Object::at(monster.get(Field::at(5160))) }?;
    living(status).then_some(status)
}

impl<'a> HurtScene<'a> {
    /// # Safety
    /// The registry must supply the live controlled quest hunter on the game
    /// thread. The scene may be used only during the current GU callback.
    #[doc(hidden)]
    pub unsafe fn from_raw(owner: u32) -> Option<Self> {
        unsafe { Object::at(owner) }.map(Self)
    }

    pub fn owner(&self) -> u32 {
        self.0.addr()
    }

    /// Borrow the quest hunter owning this collision scene.
    pub fn hunter(&self) -> Hunter<'_> {
        Hunter::from_object(self.0)
    }

    pub fn area(&self) -> u8 {
        self.hunter().area()
    }

    /// Delta of GU's unscaled scene clock, in 60 Hz frames.
    pub fn frames(&self) -> f32 {
        super::scene_frames()
    }

    /// Whether GU currently has quest data loaded.
    #[deprecated(note = "use mhgu_sdk::scene::Scene::has_quest_data()")]
    pub fn has_active_quest(&self) -> bool {
        crate::scene::Scene::has_quest_data()
    }

    /// Difficulty of the active GU quest, if quest data is loaded.
    #[deprecated(note = "use mhgu_sdk::scene::Scene::quest_rank()")]
    pub fn quest_rank(&self) -> Option<QuestRank> {
        crate::scene::Scene::quest_rank()
    }

    /// Resolve an occupant from a previously observed local roster slot.
    pub fn monster_at(&self, slot: u8) -> Option<Monster<'_>> {
        if slot >= ROSTER_SLOTS { return None; }
        monster_in_area(unsafe { singleton(ROSTER) }?, slot, self.area())
    }

    /// Same-area living monsters in GU's roster order.
    pub fn monsters(&self) -> impl Iterator<Item = Monster<'_>> + '_ {
        let roster = unsafe { singleton(ROSTER) };
        let area = self.area();
        (0..ROSTER_SLOTS).filter_map(move |slot| monster_in_area(roster?, slot, area))
    }

    /// Capture the living same-area occupants once for several consumers in this pass.
    /// The borrowed monsters are valid only within the current scene callback.
    pub fn snapshot_monsters(&self) -> [Option<Monster<'_>>; ROSTER_SLOTS as usize] {
        let roster = unsafe { singleton(ROSTER) };
        let area = self.area();
        core::array::from_fn(|slot| monster_in_area(roster?, slot as u8, area))
    }

    /// Resolve a living spawn in this area by identity, independent of its slot.
    pub fn find_spawn(&self, spawn: MonsterSpawn) -> Option<Monster<'_>> {
        self.monsters().find(|monster| monster.spawn() == spawn)
    }

    /// Test the moving point against the same background geometry query GU
    /// uses for stage collision. Returns the first obstruction, if any.
    pub fn terrain(&self, start: [f32; 3], end: [f32; 3]) -> Option<[f32; 3]> {
        terrain_between(self.0, start, end)
    }

    /// Highest floor or special surface at this point in the owner's area.
    pub fn surface_height(&self, position: [f32; 3]) -> Option<f32> {
        let (floor, surface) = self.hunter().character().ground_heights(position)?;
        Some(surface.map_or(floor, |surface| surface.max(floor)))
    }

    fn monster(&self, roster: Object<'a>, slot: u8) -> Option<(Object<'a>, Object<'a>)> {
        let monster = monster_in_area(roster, slot, self.area())?;
        Some((monster.actor, monster.status))
    }

    /// Resolve the impact point on the moving monster, including joint rotation.
    pub fn position(&self, target: &Target) -> Option<[f32; 3]> {
        if target.area != self.area() {
            return None;
        }
        let (monster, status) = self.monster(unsafe { singleton(ROSTER) }?, target.slot)?;
        let contact = target.contact;
        if (monster.addr(), status.addr()) != (target.monster, target.status)
            || monster.get(MONSTER_ID) != target.id
            || status.get(SET_ID) != contact.set_id
            || status.get(REVISION) != contact.revision
            || part_disabled(monster, contact.part)
        {
            return None;
        }
        let point = transform_offset(&joint_matrix(monster, target.joint), contact.offset);
        point.iter().all(|axis| axis.is_finite()).then_some(point)
    }

    /// Refresh a persistent part mark. An unloaded or off-area spawn has no
    /// drawable point yet. A dead or replaced spawn permanently loses its mark.
    pub fn refresh_mark(&self, target: &mut Target) -> Result<Option<[f32; 3]>, LostTarget> {
        if let Some(point) = self.position(target) {
            return Ok(Some(point));
        }
        let Some(roster) = (unsafe { singleton(ROSTER) }) else {
            return Ok(None);
        };
        for slot in 0..ROSTER_SLOTS {
            let Some(monster) = roster_actor(roster, slot) else {
                continue;
            };
            let Some(status) = (unsafe { Object::at(monster.get(Field::at(5160))) }) else {
                continue;
            };
            if target.contact.set_id == u16::MAX {
                if monster.addr() != target.monster || status.addr() != target.status {
                    continue;
                }
            } else if status.get(SET_ID) != target.contact.set_id {
                continue;
            }
            if (monster.get(MONSTER_ID), status.get(REVISION))
                != (target.id, target.contact.revision)
                || status.get::<i32>(Field::at(880)) <= 0
            {
                return Err(LostTarget);
            }
            if live_status(monster, self.area()).is_none() {
                return Ok(None);
            }
            if part_disabled(monster, target.contact.part) {
                return Err(LostTarget);
            }
            let Some(rows) = hurt_rows(monster) else {
                return Ok(None);
            };
            let row = (0..=target.contact.row)
                .map(|i| unsafe { rows.embedded(44 * usize::from(i)) })
                .take_while(|row| row.get::<u16>(Field::at(0)) != u16::MAX)
                .nth(usize::from(target.contact.row))
                .ok_or(LostTarget)?;
            if row.get::<u16>(Field::at(12)) != target.contact.part
                || row.get::<u16>(Field::at(0)) != target.joint
            {
                return Err(LostTarget);
            }
            target.slot = slot;
            target.area = self.area();
            target.monster = monster.addr();
            target.status = status.addr();
            return Ok(self.position(target));
        }
        Ok(None)
    }

    /// Resolve a synchronized contact in the current area. The original
    /// hurt volume must still exist on the same spawn of the monster.
    pub fn resolve_contact(&self, contact: Contact) -> Option<Target> {
        if contact.row == u8::MAX || !contact.offset.iter().all(|axis| axis.is_finite()) {
            return None;
        }
        let roster = unsafe { singleton(ROSTER) }?;
        let (slot, monster, status) = (0..ROSTER_SLOTS).find_map(|slot| {
            let (monster, status) = self.monster(roster, slot)?;
            (status.get(SET_ID) == contact.set_id && status.get(REVISION) == contact.revision)
                .then_some((slot, monster, status))
        })?;
        let rows = hurt_rows(monster)?;
        let row = (0..=contact.row)
            .map(|index| unsafe { rows.embedded(usize::from(index) * 44) })
            .take_while(|row| row.get::<u16>(Field::at(0)) != u16::MAX)
            .nth(usize::from(contact.row))?;
        if row.get::<u16>(Field::at(12)) != contact.part
            || row.get::<u16>(Field::at(10)) & 0x8152 != 0
            || part_disabled(monster, contact.part)
        {
            return None;
        }
        Some(Target {
            slot,
            monster: monster.addr(),
            status: status.addr(),
            area: self.area(),
            id: monster.get(MONSTER_ID),
            joint: row.get(Field::at(0)),
            contact,
        })
    }

    /// Sweep a sphere against active monster body parts, without submitting an
    /// attack or writing to GU's attack lists. Returns the closest contact.
    pub fn sweep(&self, start: [f32; 3], end: [f32; 3], radius: f32) -> Option<Target> {
        let roster = unsafe { singleton(ROSTER) }?;
        let ray = core::array::from_fn(|i| end[i] - start[i]);
        let length_squared = dot(ray, ray);
        if !(length_squared.is_finite() && length_squared > 0. && radius.is_finite() && radius > 0.)
        {
            return None;
        }
        let sweep = Capsule {
            start: vector(start),
            end: vector(end),
            radius,
        };
        let mut nearest = None;
        let mut distance = f32::INFINITY;
        for slot in 0..ROSTER_SLOTS {
            let Some((monster, status)) = self.monster(roster, slot) else {
                continue;
            };
            for (index, row, flags) in active_rows(monster) {
                let bone = row.get::<u16>(Field::at(0));
                let part = row.get::<u16>(Field::at(12));
                let Some(point) = intersect(monster, row, flags, &sweep) else {
                    continue;
                };
                let delta = core::array::from_fn(|i| point[i] - start[i]);
                let along = dot(delta, ray).clamp(0., length_squared);
                if !along.is_finite() || along >= distance {
                    continue;
                }
                distance = along;
                let matrix = joint_matrix(monster, bone);
                let delta = core::array::from_fn(|i| point[i] - matrix[12 + i]);
                let offset = local_vector(&matrix, delta);
                nearest = Some(Target {
                    slot,
                    monster: monster.addr(),
                    status: status.addr(),
                    area: self.area(),
                    id: monster.get(MONSTER_ID),
                    joint: bone,
                    contact: Contact {
                        set_id: status.get(SET_ID),
                        revision: status.get(REVISION),
                        row: index,
                        part,
                        offset,
                    },
                });
            }
        }
        nearest
    }
}

fn monster_in_area(roster: Object<'_>, slot: u8, area: u8) -> Option<Monster<'_>> {
    let actor = roster_actor(roster, slot)?;
    let status = live_status(actor, area)?;
    Some(Monster {
        actor,
        status,
        spawn: MonsterSpawn::from_live(actor, status),
        area,
        slot,
    })
}

fn hurt_rows(monster: Object<'_>) -> Option<Object<'_>> {
    let rows: unsafe extern "C" fn(u32) -> u32 = unsafe { core::mem::transmute(entry(0x710b0)) };
    unsafe { Object::at(rows(monster.addr())) }
}

fn rows(monster: Object<'_>) -> impl Iterator<Item = (u8, Object<'_>)> {
    hurt_rows(monster).into_iter().flat_map(move |rows| {
        // Preserve raw row numbers when native expansion skips a disabled part.
        (0..u8::MAX)
            .map(move |index| (index, unsafe { rows.embedded(usize::from(index) * 44) }))
            .take_while(|(_, row)| row.get::<u16>(Field::at(0)) != u16::MAX)
    })
}

fn active_rows(monster: Object<'_>) -> impl Iterator<Item = (u8, Object<'_>, u16)> {
    rows(monster).filter_map(move |(index, row)| {
        let flags = row.get::<u16>(Field::at(10));
        (flags & 0x8152 == 0 && !part_disabled(monster, row.get(Field::at(12))))
            .then_some((index, row, flags))
    })
}

#[doc(hidden)]
#[derive(Clone, Copy)]
pub enum PartSelection {
    Prefer(Priority),
    // The old callbacks only applied to a capsule and sphere, respectively.
    BestCut,
    SphereZone(u8),
}

#[doc(hidden)]
#[deprecated(note = "use combat::hit::PartPriority with HitPolicy::prioritize")]
pub type PartPriority = PartSelection;

/// # Safety
/// Same native arguments and settlement lifetime as [with_preferred_part].
#[doc(hidden)]
#[deprecated(note = "submit a HitPolicy with PartPriority::BestCut")]
pub unsafe fn with_best_cut_part(
    manager: u32,
    hit: u32,
    target: u32,
    settle: impl FnOnce() -> u32,
) -> Option<u32> {
    unsafe { with_preferred_part(manager, hit, target, PartSelection::BestCut, settle) }
}

/// Select one overlapping hurt volume. Ties follow native row order.
/// Settlement sees the original attack shape and hurt row and runs once.
///
/// # Safety
/// All arguments must be the current native arguments to GU 16C0C0. The
/// callback must perform settlement on this thread before returning.
#[doc(hidden)]
pub unsafe fn with_preferred_part(
    manager: u32,
    hit: u32,
    target: u32,
    priority: PartSelection,
    settle: impl FnOnce() -> u32,
) -> Option<u32> {
    let scene = unsafe { Object::at(manager) }?;
    let monster = unsafe { Object::at(target) }?;
    let hit = unsafe { Object::at(hit) }?;
    // Special attack classes in 16C0C0 select a different set of hurt rows.
    if matches!(hit.get::<u8>(Field::at(58)), 8 | 9 | 0x25..=0x2f | 0x45) {
        return None;
    }
    let index = hit.get::<u32>(Field::at(28));
    if index >= 64 {
        return None;
    }
    let attack = unsafe { scene.embedded(8240 + 32 * index as usize) };
    let attack_kind = attack.get::<u8>(Field::at(0));
    if !matches!(attack_kind, 1 | 2)
        || matches!(priority, PartSelection::BestCut) && attack_kind != 2
        || matches!(priority, PartSelection::SphereZone(_)) && attack_kind != 1
    {
        return None;
    }
    // A single preference cannot rank all shapes in a compound group.
    // Leave the entire group to GU in that case.
    let resource = unsafe { Object::at(hit.get(Field::at(132))) }?;
    let group = super::shapes::live_group(resource, hit.get(Field::at(136)))?;
    if group.get::<u32>(Field::at(4)) != 1 {
        return None;
    }
    let preference = match priority {
        PartSelection::Prefer(Priority::Native) => return None,
        PartSelection::Prefer(rule) => Some(rule),
        PartSelection::BestCut => Some(Priority::BestCut),
        PartSelection::SphereZone(_) => None,
    };
    let source = expanded_capsule(attack);
    let status = unsafe { Object::at(monster.get(Field::at(5160))) }?;
    let base = status.get::<u32>(Field::at(1280));
    let capacity = 256u32.checked_sub(base)?;
    let volume = |index: u8| unsafe { scene.embedded(28 + 32 * (base + u32::from(index)) as usize) };
    let lookup: unsafe extern "C" fn(u32, u32) -> u32 =
        unsafe { core::mem::transmute(entry(0xbab60)) };
    let special_allowed = || {
        let enabled: unsafe extern "C" fn(u32) -> u32 =
            unsafe { core::mem::transmute(entry(0xc03b8)) };
        hit.get::<u8>(Field::at(48)) & 4 != 0 && unsafe { enabled(target) } != 0
    };
    let mut best = None;
    for (index, row) in rows(monster).take_while(|(i, _)| u32::from(*i) < capacity) {
        let zone = row.get::<u8>(Field::at(6));
        if matches!(priority, PartSelection::SphereZone(preferred) if zone != preferred) {
            continue;
        }
        let flags = row.get::<u16>(Field::at(10));
        if flags & 0x152 != 0
            || flags & 0x8000 != 0 && !special_allowed()
            || part_disabled(monster, row.get(Field::at(12)))
        {
            continue;
        }
        let shape = volume(index);
        let kind = u32::from(shape.get::<u8>(Field::at(0)));
        let body = expanded_capsule(shape);
        let overlaps = if attack_kind == 1 {
            sphere_contact(&source, kind, &body)
        } else {
            capsule_contact(&source, kind, &body).is_some()
        };
        if !overlaps {
            continue;
        }
        let Some(preference) = preference else {
            return Some(with_first_row(
                manager,
                hit.addr(),
                target,
                index,
                None,
                settle,
            ));
        };
        let zone = u32::from(zone);
        let zone_row = unsafe { lookup(target, zone) };
        if zone_row == 0 {
            // GU may still use this native contact. Keep its normal ordering.
            return None;
        }
        let score = if preference == Priority::BestStun {
            // 9DB54 uses the current BAB60 row's unsigned KO coefficient.
            let stun = unsafe { *((zone_row + 8) as *const u8) };
            if stun == 0 {
                continue;
            }
            f32::from(stun)
        } else {
            f32::from_bits(unsafe {
                mhgu_physical_hitzone(
                    manager,
                    target,
                    zone_row,
                    zone,
                    entry(0x16dc6c),
                    u32::from(preference == Priority::BestBlunt),
                )
            })
        };
        if best.is_none_or(|(_, previous)| score > previous) {
            best = Some((index, score));
        }
    }
    let (index, _) = best?;
    Some(with_first_row(
        manager,
        hit.addr(),
        target,
        index,
        None,
        settle,
    ))
}

fn expanded_capsule(shape: Object<'_>) -> Capsule {
    Capsule {
        radius: shape.get(Field::at(4)),
        start: vector(shape.get(Field::at(8))),
        end: vector(shape.get(Field::at(20))),
    }
}

// Match 16C0C0's sphere tests against the already expanded world volumes.
fn sphere_contact(source: &Capsule, kind: u32, body: &Capsule) -> bool {
    let sphere = |v: &Capsule| [v.start[0], v.start[1], v.start[2], v.radius];
    let target = sphere(body);
    let (offset, native) = match kind {
        1 => (0x167118, target.as_ptr()),
        2 => (0x168198, body.start.as_ptr()),
        3 => (0x168280, body.start.as_ptr()),
        _ => return false,
    };
    let test: unsafe extern "C" fn(*const f32, *const f32, *mut f32) -> u32 =
        unsafe { core::mem::transmute(entry(offset)) };
    let mut point = [0.; 4];
    unsafe { test(sphere(source).as_ptr(), native, point.as_mut_ptr()) == 1 }
}

/// Start GU's intersection on an eligible hurt row. A selected row must win
/// even when an earlier body volume overlaps the same world position.
///
/// # Safety
/// The manager and monster must be GU's live arguments to 16C0C0.
#[doc(hidden)]
#[deprecated(note = "use HitPolicy::targeted with HitHooks::target")]
pub unsafe fn with_target_row(
    manager: u32,
    target: u32,
    selected: Option<u8>,
    intersect: impl FnOnce([f32; 3]) -> u32,
) -> Option<u32> {
    unsafe { with_targeted_hit(manager, 0, target, selected, intersect) }
}

/// # Safety
/// Supply the live arguments of 16C0C0 and a single targeting sphere.
#[doc(hidden)]
pub unsafe fn with_targeted_hit(
    manager: u32,
    hit: u32,
    target: u32,
    selected: Option<u8>,
    intersect: impl FnOnce([f32; 3]) -> u32,
) -> Option<u32> {
    let monster = unsafe { Object::at(target) }?;
    let status = unsafe { Object::at(monster.get(Field::at(5160))) }?;
    let manager = unsafe { Object::at(manager) }?;
    let base: u32 = status.get(Field::at(1280));
    let capacity = 256u32.checked_sub(base)?;
    let volumes =
        |index: u8| unsafe { manager.embedded(28 + 32 * (base + u32::from(index)) as usize) };
    let (index, point) = active_rows(monster)
        .take_while(|(i, _, _)| u32::from(*i) < capacity)
        .filter(|(i, _, _)| selected.is_none_or(|row| row == *i))
        .find_map(|(i, _, _)| {
            let shape = volumes(i);
            let point = shape.get::<[f32; 3]>(Field::at(8));
            (matches!(shape.get::<u8>(Field::at(0)), 1..=3)
                && point.into_iter().all(f32::is_finite))
            .then_some((i, point))
        })?;
    let first = if selected.is_some() { index } else { 0 };
    Some(with_first_row(
        manager.addr(),
        hit,
        target,
        first,
        Some(point),
        || intersect(point),
    ))
}

// The next traversal reads this request once, after GU has validated the
// shape group. Only GU's row cursor and local sphere copy will change.
struct FirstRow {
    manager: u32,
    hit: u32,
    target: u32,
    index: u8,
    point: Option<[f32; 3]>,
}
static FIRST_ROW: Shared<Option<FirstRow>> = Shared::new(None);

fn with_first_row(
    manager: u32,
    hit: u32,
    target: u32,
    index: u8,
    point: Option<[f32; 3]>,
    settle: impl FnOnce() -> u32,
) -> u32 {
    let previous = FIRST_ROW.with(|request| {
        request.replace(FirstRow {
            manager,
            hit,
            target,
            index,
            point,
        })
    });
    let result = settle();
    // Early rejection before the first row must not leak to the next hit.
    FIRST_ROW.with(|request| *request = previous);
    result
}

#[doc(hidden)]
pub fn first_hurt_row(manager: u32, hit: u32, target: u32) -> Option<(u8, Option<[f32; 3]>)> {
    FIRST_ROW.with(|request| {
        request
            .take_if(|r| r.manager == manager && (r.hit == 0 || r.hit == hit) && r.target == target)
            .map(|r| (r.index, r.point))
    })
}

pub(crate) fn terrain_between(
    owner: Object<'_>,
    start: [f32; 3],
    end: [f32; 3],
) -> Option<[f32; 3]> {
    unsafe { singleton(BACKGROUND) }?;
    let start = vector(start);
    let end = vector(end);
    let mut point = [0.; 4];
    let query: unsafe extern "C" fn(
        u32,
        *const f32,
        *const f32,
        u32,
        *mut f32,
        u32,
        u32,
        u32,
    ) -> u32 = unsafe { core::mem::transmute(entry(0x49c0c)) };
    let hit = unsafe {
        query(
            owner.addr(),
            start.as_ptr(),
            end.as_ptr(),
            u32::from(owner.get(AREA)),
            point.as_mut_ptr(),
            0,
            0,
            0,
        )
    };
    (hit == 1).then(|| xyz(point))
}

fn part_disabled(monster: Object<'_>, part: u16) -> bool {
    let vtable = monster.get::<*const usize>(Field::at(0));
    let check: unsafe extern "C" fn(u32, u32) -> u32 =
        unsafe { core::mem::transmute(vtable.add(880 / 4).read()) };
    unsafe { check(monster.addr(), u32::from(part)) != 0 }
}

fn joint_matrix(monster: Object<'_>, joint: u16) -> [f32; 16] {
    live_joint_matrix(monster, joint).unwrap_or_else(|| {
        let [x, y, z] = Character::from_object(monster).position();
        [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., x, y, z, 1.]
    })
}

fn live_joint_matrix(monster: Object<'_>, joint: u16) -> Option<[f32; 16]> {
    Character::from_object(monster).virtual_joint_transform(joint)
}

fn expand_shape(monster: Object<'_>, row: Object<'_>, flags: u16) -> (u32, Capsule) {
    let input = NativeShape {
        bone: row.get(Field::at(0)),
        secondary: row.get(Field::at(2)),
        kind: row.get(Field::at(4)),
        scale_with_joint: (flags >> 12) & 1,
        radius: row.get(Field::at(16)),
        _pad: 0.,
        start: vector(row.get(Field::at(20))),
        end: vector(row.get(Field::at(32))),
        owner_kind: 1,
        scale: 1.,
    };
    let expand: unsafe extern "C" fn(u32, u32, *const NativeShape, *mut Capsule) -> u32 =
        unsafe { core::mem::transmute(entry(0x16de70)) };
    let mut volume = Capsule::default();
    let kind = unsafe {
        expand(
            u32::from(input.scale_with_joint),
            monster.addr(),
            &input,
            &mut volume,
        )
    };
    (kind, volume)
}

fn intersect(
    monster: Object<'_>,
    row: Object<'_>,
    flags: u16,
    sweep: &Capsule,
) -> Option<[f32; 3]> {
    let (kind, volume) = expand_shape(monster, row, flags);
    capsule_contact(sweep, kind, &volume)
}

fn capsule_contact(sweep: &Capsule, kind: u32, volume: &Capsule) -> Option<[f32; 3]> {
    let sphere = [
        volume.start[0],
        volume.start[1],
        volume.start[2],
        volume.radius,
    ];
    let (offset, native) = match kind {
        1 => (0x167f64, sphere.as_ptr()),
        2 => (0x167b5c, volume.start.as_ptr()),
        3 => (0x1682f8, volume.start.as_ptr()),
        _ => return None,
    };
    let test: unsafe extern "C" fn(*const Capsule, *const f32, *mut f32) -> u32 =
        unsafe { core::mem::transmute(entry(offset)) };
    let mut point = [0.; 4];
    (unsafe { test(sweep, native, point.as_mut_ptr()) } != 0).then(|| xyz(point))
}

/// A temporary, target-specific KO contribution for hunter hits whose GU
/// stun buildup is zero. Applied only by the monster simulation owner.
#[doc(hidden)]
#[repr(C)]
#[derive(Clone, Copy)]
pub struct HitStun {
    pub target: u32,
    pub spawn: MonsterSpawn,
    pub style: u32,
    pub amount: u8,
    pub frames: f32,
}

const HIT_STUN_SERVICE: crate::service::Endpoint<HitStunService> =
    crate::service::Endpoint::new(c"mhgu::MonsterHitStun", *b"MHS1");

#[doc(hidden)]
#[repr(C)]
pub struct HitStunService(pub extern "C" fn(&HitStun));

/// # Safety
/// Called by the registry at initialization.
#[doc(hidden)]
pub unsafe fn publish_hit_stun(service: &'static HitStunService) -> bool {
    unsafe { HIT_STUN_SERVICE.publish(service) }
}

impl Monster<'_> {
    /// Apply or refresh the style's temporary stun effect on this live target.
    pub fn grant_hit_stun(&self, style: u32, amount: u8, frames: f32) {
        if let Some(service) = unsafe { HIT_STUN_SERVICE.find() } {
            (service.0)(&HitStun {
                target: self.actor.addr(),
                spawn: self.spawn,
                style,
                amount,
                frames,
            });
        }
    }
}
