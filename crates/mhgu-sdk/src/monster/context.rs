//! Scoped game-thread context for inspecting and driving a live GU monster actor.

use super::{ActionId, MonsterKind, TransitionMode, policy::RuleEvalState};
use crate::{
    character::Character,
    entity::{MonsterSpawn, roster::MONSTER_ID},
    geometry::{Angle, world_offset as apply_world_offset},
    hunter::Hunter,
    memory::{Field, Object, entry},
    scene::Scene,
};

const ACTOR_FLAGS: Field<u32> = Field::at(4200);
const TARGET_DISTANCE: Field<f32> = Field::at(5132);
const STATUS_PTR: Field<u32> = Field::at(5160);
const EMC_TABLE: Field<u8> = Field::at(29436);
const EMC_STATE: Field<u8> = Field::at(29437);
const ACTION_GROUP: Field<u8> = Field::at(29664);
const ACTION_SLOT: Field<u8> = Field::at(29665);
const PREV_GROUP: Field<u8> = Field::at(29666);
const PREV_SLOT: Field<u8> = Field::at(29667);
const ACTION_SEED: Field<u16> = Field::at(29672);
const OWNED: Field<u8> = Field::at(29728);
const BASE_KIND: Field<u8> = Field::at(46580);
const SUB_KIND: Field<u8> = Field::at(46581);

const STATUS_POS_X: Field<f32> = Field::at(64);
const STATUS_POS_Y: Field<f32> = Field::at(68);
const STATUS_POS_Z: Field<f32> = Field::at(72);
const STATUS_YAW_U16: Field<u32> = Field::at(84);
const MOVE_MODE: Field<u8> = Field::at(442);
const TARGET0_X: Field<f32> = Field::at(464);
const TARGET0_Y: Field<f32> = Field::at(468);
const TARGET0_Z: Field<f32> = Field::at(472);
const TARGET_KIND: Field<u8> = Field::at(560);
const TARGET_MODE: Field<u8> = Field::at(562);
const TARGET_SLOTS_BASE: usize = 564;
const HEALTH: Field<i32> = Field::at(880);
const MAX_HEALTH: Field<i32> = Field::at(884);
const ENRAGED_STATE: Field<u8> = Field::at(1285);
const ENRAGED_FRAMES: Field<f32> = Field::at(1292);
const FATIGUED_STATE: Field<u8> = Field::at(1304);
const SKIP_MONSTER_PUSH: Field<u8> = Field::at(1321);
const SKIP_TERRAIN_PROBE: Field<u8> = Field::at(23765);
const GROUND_Y: Field<f32> = Field::at(1460);
const STATUS_FLAGS: Field<u32> = Field::at(2392);
const QUEST_MAP: Field<u8> = Field::at(23734);
const FEROCIOUS_STATE: Field<u8> = Field::at(24051);

/// One LMT clip in a registered action. Markers are ascending GU samples.
pub struct MotionSegment<'a> {
    pub clip: u16,
    pub markers: &'a [u32],
    /// Transition sample when a subsequent segment exists.
    pub transition: u32,
}

impl MotionSegment<'_> {
    /// Advance when GU signals the current motion has ended (B0A84).
    pub const ON_END: u32 = u32::MAX;
}

/// One of the two embedded HDE contacts on a GU enemy.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum AttackChannel {
    Primary = 0,
    Secondary = 1,
}

/// Actor-relative limits from a GU rEnemyDtTune perception row.
pub struct HunterSight {
    pub distance: f32,
    pub above: f32,
    pub below: f32,
    pub half_angle: u16,
}

/// Borrowed handle to a live `uEnemy` actor valid only for the current game-thread callback.
pub struct MonsterContext<'a> {
    actor: Object<'a>,
    status: Object<'a>,
}

// GU EF3C10 passes the blend length and first frame to AFF40 in s0/s1.
#[unsafe(naked)]
unsafe extern "C" fn play_motion(
    _actor: u32,
    _clip: u32,
    _frames: u32,
    _entry: usize,
    _blend: u32,
) {
    core::arch::naked_asm!("vldr s0,[sp]", "vmov s1,r2", "bx r3");
}

// B0170 takes both layer IDs and flags in r1..r3, with shared timing in s0/s1.
#[unsafe(naked)]
unsafe extern "C" fn play_motion_pair(
    _actor: u32,
    _primary: u32,
    _secondary: u32,
    _flags: u32,
    _blend: u32,
    _first_frame: u32,
    _entry: usize,
) {
    core::arch::naked_asm!(
        "vldr s0,[sp]",
        "vldr s1,[sp,#4]",
        "ldr r12,[sp,#8]",
        "bx r12"
    );
}

// B0870 (motion speed) and 726DC (layer weight) both take one hard-float argument.
#[unsafe(naked)]
unsafe extern "C" fn set_motion_float(_actor: u32, _bits: u32, _entry: usize) {
    core::arch::naked_asm!("vmov s0, r1", "bx r2");
}

// BF178 takes the contact height in s0 and reports contact in r0.
#[unsafe(naked)]
unsafe extern "C" fn landing_contact(_actor: u32, _bits: u32, _entry: usize) -> u32 {
    core::arch::naked_asm!("vmov s0, r1", "bx r2");
}

// GU 49C68 -> 1835B8 adds hard-float s0 to the segment Y height.
// GU EMC 0x71 (8959C -> 89624) loads 30.0f into s0 before calling 49C68.
#[unsafe(naked)]
unsafe extern "C" fn query_terrain_segment(
    _actor: u32,
    _from: *const f32,
    _to: *const f32,
    _area: u32,
    _point: *mut f32,
    _normal: *mut f32,
    _hit: *mut u32,
    _flags: u32,
    _height_bits: u32,
    _entry: usize,
) -> u32 {
    core::arch::naked_asm!("vldr s0, [sp, #16]", "ldr r12, [sp, #20]", "bx r12");
}

// C2100 consumes the offset multiplier in s0 and the attachment mode on the stack.
#[unsafe(naked)]
unsafe extern "C" fn bind_external_pose(
    _actor: u32,
    _parent: u32,
    _joint: u32,
    _offset: *const [f32; 3],
    _mode: u32,
    _entry: usize,
) {
    core::arch::naked_asm!("vmov.f32 s0, #1.0", "ldr r12, [sp, #4]", "bx r12");
}

const LINK_MODE: Field<u8> = Field::at(23599);
const LINK_PARENT: Field<u32> = Field::at(23600);
const LINK_JOINT: Field<u32> = Field::at(23604);

impl<'a> MonsterContext<'a> {
    /// Wrap a raw GU `uEnemy` pointer on the game thread.
    ///
    /// # Safety
    /// `actor` must point to a live `uEnemy` with a valid status record for the callback duration.
    #[doc(hidden)]
    pub unsafe fn from_raw(actor: u32) -> Option<Self> {
        let actor = unsafe { Object::at(actor) }?;
        let status_addr = actor.get(STATUS_PTR);
        let status = unsafe { Object::at(status_addr) }?;
        Some(Self { actor, status })
    }

    pub fn actor_address(&self) -> u32 {
        self.actor.addr()
    }

    /// Borrow the underlying live `uFestaChar` character handle.
    pub fn character(&self) -> Character<'_> {
        Character::from_object(self.actor)
    }

    pub fn kind(&self) -> MonsterKind {
        MonsterKind(self.actor.get(MONSTER_ID))
    }

    /// Runtime MT Framework class name from `vtable[5]` (`getDTI()->mName`), e.g. `"uEm001_00"`.
    #[deprecated(note = "use ctx.character().class_name()")]
    pub fn class_name(&self) -> Option<&'static str> {
        self.character().class_name()
    }

    pub fn is_small(&self) -> bool {
        self.character()
            .class_name()
            .is_some_and(|n| n.starts_with("uEms"))
    }

    pub fn base_kind(&self) -> u8 {
        self.actor.get(BASE_KIND)
    }

    pub fn sub_kind(&self) -> u8 {
        self.actor.get(SUB_KIND)
    }

    pub fn spawn(&self) -> MonsterSpawn {
        MonsterSpawn::from_live(self.actor, self.status)
    }

    #[deprecated(note = "use ctx.character().area()")]
    pub fn area(&self) -> u8 {
        self.character().area()
    }

    /// Current active area index on GU's `sScene` singleton (`0x188CA48`), matching `sub_4DF890`.
    #[deprecated(note = "use mhgu_sdk::scene::Scene::active_area()")]
    pub fn active_area() -> Option<u8> {
        Scene::active_area()
    }

    /// Whether this actor belongs to GU's active scene area (`255` matches any area).
    pub fn in_active_area(&self) -> bool {
        let area = self.character().area();
        area == 255 || Scene::active_area().is_none_or(|active| active == area)
    }

    /// Shake the active quest camera without distance falloff. GU
    /// 1CE9C sets 0x800 when neither an actor nor a point is supplied.
    /// The caller still needs to be in the displayed area.
    pub fn shake_camera_in_area(&self, preset: u8, horizontal: bool) {
        let Some(area) = Scene::active_area() else {
            return;
        };
        let owner_area = self.character().area();
        if preset > 29
            || (1u32 << preset) & 0x21c0_0fff == 0
            || (owner_area != 255 && owner_area != area)
        {
            return;
        }
        let Some(manager) = (unsafe { crate::memory::singleton(0x184d750) }) else {
            return;
        };
        let request: unsafe extern "C" fn(u32, u32, u32, u32, u32) -> u32 =
            unsafe { core::mem::transmute(entry(0x19148)) };
        // 1D1AC adds the horizontal component for flag 0x400.
        unsafe {
            request(
                manager.addr(),
                preset.into(),
                if horizontal { 0x400 } else { 0 },
                0,
                0,
            );
        }
    }

    /// Request a native quest-camera shake centered on a world position.
    /// GU 49EAC checks the monster's area and forwards the request to the
    /// active quest camera. GU selects duration, falloff and priority.
    pub fn shake_camera_at(&self, preset: u8, position: [f32; 3]) {
        if preset > 29
            || !position.into_iter().all(f32::is_finite)
            || Scene::active_area().is_none()
            || unsafe { crate::memory::singleton(0x184d750) }.is_none()
        {
            return;
        }
        let request: unsafe extern "C" fn(u32, u32, *const f32, u32) -> u32 =
            unsafe { core::mem::transmute(entry(0x49eac)) };
        unsafe {
            request(self.actor_address(), preset.into(), position.as_ptr(), 0);
        }
    }

    /// Skip GU's monster push pass (17CBF0) for this tick. A5198 resets
    /// this byte independently of the hunter contact flag at status +1320.
    pub fn suppress_monster_push(&mut self) {
        self.status.set(SKIP_MONSTER_PUSH, 1);
    }

    /// Runtime only. Set before A6298 on an opted-in common actor, on every peer.
    #[doc(hidden)]
    pub fn suppress_terrain_correction(&mut self) {
        self.status.set(SKIP_TERRAIN_PROBE, 1); // BDF1C, BF340 and BE010
        self.status.set(Field::at(1468), 1u8); // BF340 floor clamp
        self.status.set(Field::at(2328), 1u8); // A62D4 wall correction
    }

    /// Whether this console owns the monster's AI simulation (`[actor + 29728] != 0`).
    pub fn locally_owned(&self) -> bool {
        self.actor.get(OWNED) != 0
    }

    /// GU network member controlling this spawn, when linked to a quest set.
    pub fn network_controller(&self) -> Option<u8> {
        self.spawn().controller(self.actor, self.status)
    }

    /// GU tracks completed cut/break stages independently of stagger counts (97DDC).
    pub fn part_break_stage(&self, part: u8) -> Option<u8> {
        (part < 8).then(|| self.status.get(Field::at(957 + 12 * usize::from(part))))
    }

    /// Part selected by GU for its current group-10 break reaction (9A828).
    pub fn break_reaction_part(&self) -> u8 {
        (self.status.get::<u8>(Field::at(23755)) >> 3) & 7
    }

    /// Persistent broken-parts bitmask stored at `status + 948` (set by GU `0xA3C94`).
    pub fn broken_parts_mask(&self) -> u16 {
        self.status.get(Field::at(948))
    }

    /// Set species-defined bits in GU's persistent broken-parts mask (A3C94).
    pub fn mark_broken_parts(&mut self, mask: u16) {
        if self.status.get::<u16>(Field::at(948)) & mask != mask {
            let mark: unsafe extern "C" fn(u32, u16) =
                unsafe { core::mem::transmute(entry(0xa3c94)) };
            unsafe { mark(self.actor.addr(), mask) };
        }
    }

    /// Replace only the requested BDD collision gates in the native status mask.
    /// Leave unrelated part-break bits intact (A3CB0).
    pub fn set_collision_gates(&mut self, mask: u16, enabled: u16) {
        let field = Field::<u16>::at(948);
        self.status
            .set(field, (self.broken_parts_mask() & !mask) | (enabled & mask));
    }

    /// Synchronize a part stagger/break count byte (`status + 956 + 12 * part`) on the simulation owner.
    pub fn set_part_break_state(&mut self, part: u8, count: u8) {
        if self.locally_owned() && part < 8 {
            self.status.set(Field::at(956 + 12 * usize::from(part)), count);
        }
    }

    /// Reward slots already credited by GU (99F98/9D458). Bit zero is
    /// a non-reward condition and is independent of the detached-tail flag.
    pub fn part_break_reward_mask(&self) -> u8 {
        self.status.get::<u8>(Field::at(23742)) & 0x3e
    }

    /// Whether GU has already recorded a part-break reward report for `slot`
    /// (`1..=5`, bit `1 << slot` in `status + 23742`).
    pub fn part_break_reward_reported(&self, slot: u8) -> bool {
        (1..=5).contains(&slot) && self.part_break_reward_mask() & (1 << slot) != 0
    }

    /// Report a completed part-break reward slot (`1..=5`) through GU's native
    /// `0x9D458(actor, slot, 0)` path.
    ///
    /// Only executes on the console currently owning this monster's simulation
    /// (`locally_owned()`). GU deduplicates per actor via `status + 23742`,
    /// enqueues the matching `rBui` condition (`20/30/40/50/60`, plus deviant
    /// level `% 3` for `sub_id == 4` at ranks 2 and 4) into `sQuest + 1382`,
    /// updates break objectives, and notifies networked peers via `0xCAFE8`.
    /// Returns `true` when this call newly set the actor's report bit in
    /// `status + 23742` (`0 -> 1`). Note that GU still requires `sQuest + 85 == 0`
    /// to append an entry to `sQuest + 1382`.
    pub fn report_part_break_reward(&mut self, slot: u8) -> bool {
        if !(1..=5).contains(&slot) || !self.locally_owned() {
            return false;
        }
        if self.part_break_reward_reported(slot) {
            return false;
        }
        let report: unsafe extern "C" fn(u32, u32, u32) =
            unsafe { core::mem::transmute(entry(0x9d458)) };
        unsafe { report(self.actor.addr(), u32::from(slot), 0) };
        self.part_break_reward_reported(slot)
    }

    /// Request a regular GU material pickup using the active quest's rHagi
    /// row. GU owns the actor quota, floor projection and pickup pool.
    pub fn drop_material(&self, position: [f32; 3]) -> bool {
        self.locally_owned()
            && position.into_iter().all(f32::is_finite)
            && self.actor.get::<u32>(Field::at(30184)) != 0
            && (0..5).all(|i| self.actor.get::<u32>(Field::at(30260 + 4 * i)) != 0)
            && crate::combat::collision::hurt::drop_material(self.actor, position)
    }

    pub fn tail_detached(&self) -> bool {
        self.status.get::<u16>(Field::at(948)) & 1 != 0
    }

    /// Release GU's first detachable child at a joint, projecting the supplied
    /// landing point onto terrain. The child owns its animation and carve point.
    pub fn detach_tail(&mut self, joint: u8, landing: [f32; 3]) -> bool {
        if !self.locally_owned()
            || self.tail_detached()
            || self.actor.get::<u8>(Field::at(35732)) != 1
            || self.actor.get::<u32>(Field::at(30192)) == 0
            || (0..5).any(|i| self.actor.get::<u32>(Field::at(30260 + i * 4)) == 0)
            || !landing.into_iter().all(f32::is_finite)
            || self.character().joint_position(joint.into()).is_none()
        {
            return false;
        }
        unsafe {
            let detach: unsafe extern "C" fn(u32, u32, u32, u32, *const f32) =
                core::mem::transmute(entry(0xc2330));
            detach(self.actor.addr(), 0, 0, joint.into(), landing.as_ptr());
        }
        self.tail_detached()
    }

    /// GU models expose a 512-bit draw-group mask (890770, 8907C0).
    pub fn set_draw_group_visible(&mut self, group: u16, visible: bool) {
        unsafe { self.character().set_draw_group_visible(group, visible) };
    }

    /// Slot occupied by this exact actor in the current large monster roster.
    pub fn roster_slot(&self) -> Option<usize> {
        crate::entity::roster::slot_of(self.actor_address())
    }
    /// World translation of a joint on the active monster model (uEnemy virtual +208).
    #[deprecated(note = "use ctx.character().joint_position(joint)")]
    pub fn joint_position(&self, joint: u16) -> Option<[f32; 3]> {
        self.character().joint_position(joint)
    }

    /// Column-major world transform of a mapped joint on the current pose.
    #[deprecated(note = "use ctx.character().joint_transform(joint)")]
    pub fn joint_transform(&self, joint: u16) -> Option<[f32; 16]> {
        self.character().joint_transform(joint)
    }

    /// Probe the active area's floor at an arbitrary world position using the actor's native collision mask.
    #[deprecated(note = "use ctx.character().floor_at(position)")]
    pub fn floor_at(&self, position: [f32; 3]) -> Option<f32> {
        self.character().floor_at(position)
    }
    /// Eligible airborne hunters in this actor's area. GU 16ABAC uses the same roster and activity predicates.
    pub fn airborne_hunters(&self) -> [Option<[f32; 3]>; 4] {
        self.hunter_positions(true)
    }
    /// Active hunters in this area in quest roster order.
    pub fn hunters_in_area(&self) -> [Option<[f32; 3]>; 4] {
        self.hunter_positions(false)
    }

    fn hunter_positions(&self, airborne: bool) -> [Option<[f32; 3]>; 4] {
        let mut points = [None; 4];
        let Some(manager) = (unsafe { crate::memory::singleton(0x1885b58) }) else {
            return points;
        };
        unsafe {
            let at: unsafe extern "C" fn(u32, u32) -> u32 = core::mem::transmute(entry(0x276748));
            let excluded: unsafe extern "C" fn(u32) -> u32 = core::mem::transmute(entry(0x2a67f4));
            for (i, point) in points.iter_mut().enumerate() {
                let Some(h) = Object::at(at(manager.addr(), i as u32)) else {
                    continue;
                };
                let Some(vt) = Object::at(h.get(Field::at(0))) else {
                    continue;
                };
                let active: unsafe extern "C" fn(u32) -> u32 =
                    core::mem::transmute(vt.get::<u32>(Field::at(136)));
                let hunter = Hunter::from_object(h);
                if active(h.addr()) == 1
                    && excluded(h.addr()) == 0
                    && hunter.area() == self.character().area()
                    && (!airborne
                        || (hunter.airborne() && hunter.evade_invulnerability_remaining() <= 0.))
                {
                    *point = Some(hunter.character().position());
                }
            }
        }
        points
    }

    pub fn entering_action(&self) -> bool {
        self.status.get::<u8>(Field::at(417)) == 0
    }

    /// Consume GU's entry phase once for a custom action with its own cursor.
    /// Motion sequence helpers already consume this phase themselves.
    pub fn take_action_entry(&mut self) -> bool {
        if !self.entering_action() {
            return false;
        }
        self.status.set(Field::at(417), 1u8);
        true
    }

    /// Current position in GU's simulation status before visual offsets.
    pub fn simulation_position(&self) -> [f32; 3] {
        self.status.get(Field::at(64))
    }

    /// Switch a normal ground (0) or flying (1) actor with GU BC8B0. This
    /// updates the wall probe as well as the movement mode used by BF340,
    /// damage reactions and ground restraints. Landing snaps to GU's floor.
    /// Call on each peer for a locally played motion, never to move a peer.
    pub fn set_flying(&mut self, flying: bool) -> bool {
        let mode = self.status.get(MOVE_MODE);
        if mode == u8::from(flying) {
            return true;
        }
        if mode > 1 || !self.has_movement_collision() {
            return false;
        }
        let switch: unsafe extern "C" fn(u32, u32) -> u32 =
            unsafe { core::mem::transmute(entry(0xbc8b0)) };
        unsafe { switch(self.actor_address(), u32::from(flying)) };
        true
    }

    fn has_movement_collision(&self) -> bool {
        // BC8B0 and BCA40 dereference the DTB collision row returned by 712A4.
        let Some(base) = (unsafe { Object::at(self.actor.get(Field::at(30184))) }) else {
            return false;
        };
        let row = usize::from(self.status.get::<u8>(Field::at(23734)) == 103);
        usize::from(base.get::<u8>(Field::at(197))) > row && base.get::<u32>(Field::at(132)) != 0
    }

    /// GU BCA40 raises a grounded actor by a size-scaled height and switches
    /// to its flying collision row. Re-entering flight never adds height twice.
    pub fn take_off(&mut self, height: f32) -> bool {
        let mode = self.status.get(MOVE_MODE);
        if mode == 1 {
            return true;
        }
        if mode != 0 || !height.is_finite() || !self.has_movement_collision() {
            return false;
        }
        unsafe { set_motion_float(self.actor.addr(), height.to_bits(), entry(0xbca40)) };
        true
    }

    /// GU BF178 checks the current position against the terrain, including
    /// the scaled contact offset. On contact it refreshes the floor used by
    /// set_flying(false). The action decides when to switch movement modes.
    pub fn check_landing(&mut self, height: f32) -> bool {
        self.status.get(MOVE_MODE) == 1
            && height.is_finite()
            && unsafe { crate::memory::singleton(0x21270e0) }.is_some()
            && unsafe { landing_contact(self.actor.addr(), height.to_bits(), entry(0xbf178)) == 1 }
    }

    /// Set the actor-local velocity and acceleration consumed by GU 7A8DC.
    pub fn set_local_motion(&mut self, velocity: [f32; 3], acceleration: [f32; 3]) {
        if velocity.into_iter().chain(acceleration).all(f32::is_finite) {
            self.status.set(Field::at(16), velocity);
            self.status.set(Field::at(32), acceleration);
        }
    }

    /// Integrate one scene tick in GU's current pitch, yaw and roll. Call
    /// once per moving tick, independently of the animation playback speed.
    pub fn step_local_motion(&mut self) {
        let step: unsafe extern "C" fn(u32, u32, u32) =
            unsafe { core::mem::transmute(entry(0x7a8dc)) };
        unsafe { step(self.actor.addr(), self.status.addr() + 80, 0) };
    }

    /// Add the root delta of a separate LMT track over the primary layer's
    /// current-to-next interval. GU B0EB0 applies actor size and heading.
    pub fn apply_motion_track(&mut self, clip: u16, heading: Angle) {
        if clip >> 8 >= 16 {
            return;
        }
        let apply: unsafe extern "C" fn(u32, u32, u32, *const f32) =
            unsafe { core::mem::transmute(entry(0xb0eb0)) };
        let axes = [1., 1., 1., 0.];
        unsafe {
            apply(
                self.actor.addr(),
                clip.into(),
                heading.units().into(),
                axes.as_ptr(),
            )
        };
    }

    pub fn primary_target_position(&self) -> Option<[f32; 3]> {
        (self.status.get::<u8>(Field::at(TARGET_SLOTS_BASE)) != 255)
            .then(|| self.status.get(Field::at(464)))
    }

    /// Resolve the primary target's native floor zone (GU 979CC).
    /// An absent target, unloaded actor or missing surface has no zone.
    pub fn primary_target_zone(&self) -> Option<u8> {
        let slot = self.status.get::<u8>(Field::at(TARGET_SLOTS_BASE));
        if slot == 255 {
            return None;
        }
        let kind = self.status.get(TARGET_KIND);
        // 979CC delegates to the target manager for actors, or queries
        // the collision manager at the cached target position.
        let manager = match kind {
            1 => 0x1885b58,
            2 => 0x1885468,
            3 => 0x1851fe0,
            7 if self.actor.get::<u8>(Field::at(29436)) == 10 => 0x1892550,
            _ => 0x21270e0,
        };
        unsafe { crate::memory::singleton(manager) }?;
        let mode = self.status.get(TARGET_MODE);
        let zone: unsafe extern "C" fn(u32, u32, u32, u32, u32, u32) -> u32 =
            unsafe { core::mem::transmute(entry(0x979cc)) };
        let id = unsafe {
            zone(
                self.actor_address(),
                0,
                0,
                kind.into(),
                mode.into(),
                slot.into(),
            )
        };
        (id < 255).then_some(id as u8)
    }

    /// A borrowed live hunter for the primary player target. C2EB4
    /// handles masked slots and checks the actor's player DTI.
    pub fn primary_hunter_actor(&self) -> Option<Hunter<'_>> {
        self.primary_hunter()?;
        unsafe { crate::memory::singleton(0x1885b58) }?;
        let at: unsafe extern "C" fn(u32, u32, u32) -> u32 =
            unsafe { core::mem::transmute(entry(0xc2eb4)) };
        let mode = self.status.get(TARGET_MODE);
        let slot = self.status.get::<u8>(Field::at(TARGET_SLOTS_BASE));
        unsafe { Hunter::from_raw(at(self.actor_address(), mode.into(), slot.into())) }
    }

    /// The Palico branch of GU 8EBE0, before the extra floor comparison.
    /// 1129214 tests both the airborne bit and its suppression bit.
    pub fn primary_palico_airborne(&self) -> bool {
        let slot = self.status.get::<u8>(Field::at(TARGET_SLOTS_BASE));
        if self.status.get(TARGET_KIND) != 2
            || slot == 255
            || unsafe { crate::memory::singleton(0x1885468) }.is_none()
        {
            return false;
        }
        let find: unsafe extern "C" fn(u32, u32, u32) -> u32 =
            unsafe { core::mem::transmute(entry(0xc2f88)) };
        let airborne: unsafe extern "C" fn(u32) -> u32 =
            unsafe { core::mem::transmute(entry(0x1129214)) };
        let actor = unsafe {
            find(
                self.actor_address(),
                self.status.get(TARGET_MODE).into(),
                slot.into(),
            )
        };
        unsafe { Object::at(actor) }.is_some_and(|cat| {
            cat.get::<u32>(Field::at(13096)) != 0 && unsafe { airborne(actor) } == 1
        })
    }

    /// Individual player index currently followed by GU's primary target.
    pub fn primary_hunter(&self) -> Option<u8> {
        if self.status.get(TARGET_KIND) != 1 {
            return None;
        }
        let index = self.status.get::<u8>(Field::at(TARGET_SLOTS_BASE));
        if index == 255 {
            return None;
        }
        let slot = if self.status.get(TARGET_MODE) == 10 {
            index.trailing_zeros() as u8
        } else {
            index
        };
        (slot < 4).then_some(slot)
    }

    /// Assign a known hunter to primary target slot zero and let GU update its coordinates.
    pub fn track_hunter(&mut self, slot: u8) {
        if slot < 4 && self.locally_owned() {
            self.status.set(TARGET_KIND, 1);
            self.status.set(TARGET_MODE, 0);
            self.status.set(Field::at(TARGET_SLOTS_BASE), slot);
            let refresh: unsafe extern "C" fn(u32, u32, u32) -> u32 =
                unsafe { core::mem::transmute(entry(0xc46c8)) };
            unsafe {
                refresh(self.actor_address(), 0, 0);
            }
        }
    }

    /// Clear primary target slot zero on the simulation owner.
    pub fn clear_primary_target(&mut self) {
        if self.locally_owned() {
            self.status.set(TARGET_KIND, 0);
            self.status.set(TARGET_MODE, 0);
            self.status.set(Field::at(TARGET_SLOTS_BASE), 255u8);
        }
    }

    /// Direction stored by GU hit settlement for the current damage reaction.
    /// GU reverses the incoming direction before storing it at status +1158.
    pub fn damage_reaction_yaw(&self) -> crate::geometry::Angle {
        crate::geometry::Angle::from_units(self.status.get(Field::at(1158)))
    }

    /// First perception row (71144, profile zero). Only read a bound table.
    pub fn base_hunter_sight(&self) -> Option<HunterSight> {
        let tune = unsafe { Object::at(self.actor.get(Field::at(30188))) }?;
        let row = unsafe { Object::at(tune.get(Field::at(120))) }?;
        Some(HunterSight {
            distance: row.get(Field::at(12)),
            above: row.get(Field::at(16)),
            below: row.get(Field::at(20)),
            half_angle: row.get(Field::at(24)),
        })
    }

    /// Initial duration loaded by C4194, in GU frames. Absent before the
    /// base resource is bound or when its recognition section is empty.
    pub fn hunter_recognition_frames(&self) -> Option<i16> {
        if self.actor.get::<u32>(Field::at(30184)) == 0 {
            return None;
        }
        let row = unsafe {
            let recognition: unsafe extern "C" fn(u32) -> u32 =
                core::mem::transmute(entry(0x71304));
            Object::at(recognition(self.actor_address()))
        }?;
        Some(row.get(Field::at(0)))
    }

    /// Recognize an active same-area hunter and enter GU's battle phase.
    /// Call with a validated roster slot. The base parameters supply the recognition duration.
    pub fn engage_hunter(&mut self, slot: u8) {
        if slot >= 4
            || !self.locally_owned()
            || self.health().0 == 0
            || self.status.get::<u32>(Field::at(424)) & 1 == 0
            || self.hunter_recognition_frames().is_none()
        {
            return;
        }
        unsafe {
            let actor = self.actor_address();
            let detect: unsafe extern "C" fn(u32, u32) -> u32 =
                core::mem::transmute(entry(0xc4194));
            let phase: unsafe extern "C" fn(u32, u32) -> u32 = core::mem::transmute(entry(0xbcb9c));
            detect(actor, u32::from(slot));
            phase(actor, 1);
        }
    }

    /// Heading from the simulation position to GU's selected primary target.
    pub fn target_yaw(&self) -> Option<crate::geometry::Angle> {
        let [x, _, z] = self.primary_target_position()?;
        let from = (self.status.get(STATUS_POS_X), self.status.get(STATUS_POS_Z));
        (from != (x, z)).then(|| crate::geometry::Bearing::between_xz(from, (x, z)).yaw)
    }

    /// Segment against the current area's terrain, as queried by GU EMC 0x71.
    pub fn terrain_blocks_path(&self, from: [f32; 3], to: [f32; 3]) -> Option<bool> {
        unsafe { crate::memory::singleton(0x21270e0) }?;
        let from = [from[0], from[1], from[2], 0.];
        let to = [to[0], to[1], to[2], 0.];
        let mut point = [0f32; 4];
        let mut normal = [0f32; 4];
        let mut hit = [0u32; 12];
        Some(
            unsafe {
                query_terrain_segment(
                    self.actor_address(),
                    from.as_ptr(),
                    to.as_ptr(),
                    self.character().area().into(),
                    point.as_mut_ptr(),
                    normal.as_mut_ptr(),
                    hit.as_mut_ptr(),
                    0,
                    30.0f32.to_bits(),
                    entry(0x49c68),
                )
            } != 0,
        )
    }

    /// Bind a GU mode-4 child at the local origin of its parent joint.
    /// GU composes the world transform in 8A8448. Refresh each tick,
    /// including on replicas. Other attachment modes are left untouched.
    ///
    /// # Safety
    /// The parent must stay live until the child is destroyed or explicitly
    /// unbound with `release_joint_parent` on the game thread.
    pub unsafe fn follow_joint(&mut self, parent: &MonsterContext<'_>, joint: u16) -> bool {
        let actor = self.actor.addr();
        let owner = parent.actor.addr();
        let mode = self.status.get(LINK_MODE);
        if actor == owner || self.character().area() != parent.character().area()
            || (mode != 0 && (mode != 4 || self.status.get(LINK_PARENT) != owner))
        {
            return false;
        }
        let Some(matrix) = parent.character().joint_transform(joint) else {
            return false;
        };
        if !matrix.iter().all(|v| v.is_finite()) {
            return false;
        }
        // C2100 calls vtable +72 (45884) to populate the model link. The
        // model can clear +48 independently of the enemy status link.
        if mode == 0 || self.status.get(LINK_JOINT) != u32::from(joint)
            || self.actor.get::<u32>(Field::at(48)) != owner
        {
            unsafe { bind_external_pose(actor, owner, joint.into(), &[0.0; 3], 4, entry(0xc2100)) };
        }
        // 8A8384 builds a LOCAL transform from +64/+80. Mode 4 removes
        // inherited scale before applying the child's own scale at +96.
        self.status.set(Field::at(64), [0.0f32; 3]);
        self.actor.set(Field::at(64), [0.0f32; 3]);
        self.actor.set(Field::at(80), [0.0f32, 0.0, 0.0, 1.0]);
        true
    }

    /// Clear only a mode-4 link to the specified actor, before its storage is freed.
    pub fn release_joint_parent(&mut self, parent: u32) {
        if self.status.get(LINK_MODE) == 4 && self.status.get(LINK_PARENT) == parent {
            unsafe {
                let release: unsafe extern "C" fn(u32) -> u32 = core::mem::transmute(entry(0xc21b0));
                release(self.actor.addr());
            }
            self.status.set(LINK_PARENT, 0);
            // C21B0 clears only the enemy link mode. Retire the model
            // reference as well, before the next 8A8448 dereferences it.
            if self.actor.get::<u32>(Field::at(48)) == parent {
                self.actor.set(Field::at(48), 0u32);
                self.actor.set(Field::at(52), -1i32);
                self.actor.set(Field::at(58), 0u16);
            }
        }
    }

    /// Set the AI owner's authoritative position outside motion playback.
    pub fn set_simulation_position(&mut self, position: [f32; 3]) {
        if self.locally_owned() {
            self.set_motion_position(position);
        }
    }

    /// Apply displacement or a resolved landing from the accepted action on
    /// this console. GU A8138 consumes the simulation position before posing
    /// the model. This leaves the previous sample and terrain checks intact.
    pub fn set_motion_position(&mut self, position: [f32; 3]) {
        if position.into_iter().all(f32::is_finite) {
            self.status.set(Field::at(64), position);
        }
    }

    /// Rebase a terrain-independent motion on each peer after GU accepted the action.
    /// Move the previous sample with it so this change of origin creates no velocity.
    /// Ordinary grounded motions use `set_motion_position` and `set_yaw`.
    pub fn set_motion_pose(&mut self, position: [f32; 3], heading: Angle) {
        if self.status.get(SKIP_TERRAIN_PROBE) != 0 && position.iter().all(|n| n.is_finite()) {
            self.status.set(Field::at(0), position);
            self.status.set(Field::at(64), position);
            self.set_yaw(heading);
        }
    }

    /// Apply the local heading used by GU 77124 and root motion. Run an
    /// accepted action's turns on every peer. Keep AI decisions in owner code.
    pub fn set_yaw(&mut self, heading: crate::geometry::Angle) {
        self.status.set(STATUS_YAW_U16, u32::from(heading.units()));
    }

    /// Facing from GU's enemy status, used by its target-angle calculation.
    pub fn yaw(&self) -> u16 {
        self.status.get(STATUS_YAW_U16) as u16
    }
    /// X rotation from the simulation status. GU CB330 packs the three
    /// rotation components at +80, +84 and +88 into its pose update.
    pub fn pitch(&self) -> u16 {
        self.status.get::<u32>(Field::at(80)) as u16
    }
    pub fn world_offset(&self, offset: [f32; 3]) -> [f32; 3] {
        apply_world_offset(
            self.character().position(),
            Angle::from_units(self.yaw()),
            offset,
        )
    }
    pub fn ground_height(&self) -> f32 {
        self.status.get(GROUND_Y)
    }

    #[deprecated(note = "use ctx.character().position()")]
    pub fn position(&self) -> [f32; 3] {
        self.character().position()
    }

    /// Whether GU has bound an rModel to this actor (the resource set by 939DA4).
    #[deprecated(note = "use ctx.character().has_model()")]
    pub fn has_model(&self) -> bool {
        self.character().has_model()
    }

    #[deprecated(note = "use ctx.character().scale()")]
    pub fn scale(&self) -> [f32; 3] {
        self.character().scale()
    }

    pub fn current_action(&self) -> ActionId {
        ActionId::new(self.actor.get(ACTION_GROUP), self.actor.get(ACTION_SLOT))
    }

    /// GU 76154 stores the accepted action's random word here and copies it
    /// into the native action message. Reading it does not advance the scene RNG.
    pub fn action_seed(&self) -> u16 {
        self.actor.get(ACTION_SEED)
    }

    /// A reproducible draw from the accepted GU action. Index by marker or
    /// projectile component, so omitted effects and repeated samples cannot
    /// shift subsequent draws. Cache the result for events outliving the action.
    pub fn action_roll(&self, index: u32) -> u32 {
        // Mix the indexed word with the MurmurHash3 32-bit finalizer.
        let offset = 0x9e37_79b9u32.wrapping_mul(index.wrapping_add(1));
        let mut x = u32::from(self.action_seed()).wrapping_add(offset);
        x = (x ^ (x >> 16)).wrapping_mul(0x85eb_ca6b);
        x = (x ^ (x >> 13)).wrapping_mul(0xc2b2_ae35);
        x ^ (x >> 16)
    }

    /// Current sample on the active GU animation track.
    #[deprecated(note = "use ctx.character().motion_sample()")]
    pub fn motion_sample(&self) -> f32 {
        self.character().motion_sample()
    }

    /// Remaining GU frames for sleep, paralysis or stun (A28BC/A2C04/A2F0C).
    pub fn ailment_frames(&self) -> f32 {
        self.status.get(Field::at(24076))
    }

    /// GU A2C04 sets the paralysis bit. A synthetic ground restraint may
    /// share its action and countdown without setting this bit.
    pub fn is_paralyzed(&self) -> bool {
        self.status.get::<u8>(Field::at(24072)) & 4 != 0
    }

    pub fn set_ailment_frames(&mut self, frames: f32) {
        self.status.set(Field::at(24076), frames.max(0.));
    }

    /// Start the full native hold after an authored fall. Read the same DT
    /// tune row as A28BC/A2C04/A2F0C without applying the ailment twice.
    /// A synthetic restraint has no active ailment bit and keeps its own timer.
    pub fn restart_ailment_timer(&mut self) {
        let offset = match self.status.get::<u8>(Field::at(24072)) & (1 | 4 | 16) {
            1 => 156,
            4 => 160,
            16 => 164,
            _ => return,
        };
        // 71078 returns the DT tune object +100. Duration is row +6.
        if let Some(tune) = unsafe { Object::at(self.actor.get(Field::at(30188))) }
            && let Some(row) = unsafe { Object::at(tune.get(Field::at(offset))) }
        {
            let frames = row.get::<i16>(Field::at(6));
            if frames > 0 {
                self.set_ailment_frames(f32::from(frames));
            }
        }
    }

    /// Finish a custom action's timed control via the same cleanup as GU 76154.
    /// CommonLarge's EMC resume can bypass that dispatcher on return to idle.
    pub fn finish_timed_ailment(&mut self) {
        for (bit, address) in [(1u8, 0xa29d0), (4, 0xa2c94), (16, 0xa2f80)] {
            if self.status.get::<u8>(Field::at(24072)) & bit != 0 {
                let finish: unsafe extern "C" fn(u32) -> u32 =
                    unsafe { core::mem::transmute(entry(address)) };
                unsafe { finish(self.actor_address()) };
            }
        }
    }

    /// Remaining GU trap frames, initialized by C0654.
    pub fn trap_frames(&self) -> f32 {
        self.status.get(Field::at(23996))
    }

    /// C0654's pitfall row before GU's minimum duration and successive-use penalty.
    /// The use counter already includes the pitfall that started this reaction.
    pub fn pitfall_tuning(&self) -> Option<(u8, i16)> {
        let tune = unsafe { Object::at(self.actor.get(Field::at(30188))) }?;
        let items = unsafe { Object::at(tune.get(Field::at(188))) }?;
        let row = unsafe { Object::at(items.get(Field::at(0))) }?;
        let offset = if matches!(self.status.get(FATIGUED_STATE), 1 | 2) {
            2
        } else if matches!(self.status.get(ENRAGED_STATE), 2 | 3) {
            4
        } else {
            0
        };
        Some((
            self.status.get::<u8>(Field::at(23908)).saturating_sub(1),
            row.get(Field::at(offset)),
        ))
    }

    pub fn set_trap_frames(&mut self, frames: f32) {
        self.status.set(Field::at(23996), frames.max(0.));
    }

    /// Drive a registered single-clip action from its per-frame behavior hook.
    /// GU resets the action phase on entry. Only the owner resumes EMC on completion.
    pub fn tick_motion_action(&mut self, clip: u16, first_frame: u32) {
        self.tick_motion_action_with(clip, first_frame, &[], |_, _, _| {});
    }

    /// Submit an LMT clip and its starting sample to GU's animation player.
    pub fn play_clip(&mut self, clip: u16, first_frame: u32) {
        self.play_clip_blended(clip, first_frame, 4.);
    }

    pub fn play_clip_blended(&mut self, clip: u16, first_frame: u32, blend_frames: f32) {
        unsafe {
            play_motion(
                self.actor.addr(),
                clip.into(),
                (first_frame as f32).to_bits(),
                entry(0xaff40),
                blend_frames.to_bits(),
            );
        }
    }

    /// Start two simultaneous LMT clips with GU's common timing and motion flags.
    /// ACD9C reserves two layers for enemies. Keep the primary on a single-layer actor.
    pub fn play_clip_pair(
        &mut self,
        clips: [u16; 2],
        first_frame: u32,
        blend_frames: f32,
        flags: u32,
        weight: f32,
    ) {
        if self.actor.get::<u32>(Field::at(1188)) < 2 || !weight.is_finite() {
            self.play_clip_blended(clips[0], first_frame, blend_frames);
            return;
        }
        unsafe {
            play_motion_pair(
                self.actor.addr(),
                clips[0].into(),
                clips[1].into(),
                flags,
                blend_frames.to_bits(),
                (first_frame as f32).to_bits(),
                entry(0xb0170),
            );
            set_motion_float(
                self.actor.addr(),
                weight.clamp(0.0, 1.0).to_bits(),
                entry(0x726dc),
            );
        }
    }

    /// Apply a motion playback speed multiplier via GU B0870 (`status+920`, `actor+1292`, `actor+1612`).
    pub fn set_motion_speed(&mut self, speed: f32) {
        if speed.is_finite() && speed > 0.0 {
            unsafe { set_motion_float(self.actor.addr(), speed.to_bits(), entry(0xb0870)) };
        }
    }

    /// Open a primary HDE row on this console, including when following remote AI.
    pub fn open_attack(&mut self, row: u16) {
        self.open_attack_with_flags(row, 0);
    }
    /// Apply additional native GU HDE damage flags to the newly opened primary channel.
    pub fn open_attack_with_flags(&mut self, row: u16, flags: u32) {
        self.open_attack_channel(AttackChannel::Primary, row, flags);
    }

    /// Open a fresh serial on the selected GU channel, with its own HDE/HTS row.
    pub fn open_attack_channel(&mut self, channel: AttackChannel, row: u16, flags: u32) {
        self.open_attack_channel_with(channel, row, flags, 1, 0.0);
    }

    /// Start a contact immediately and keep its hit serial until the caller
    /// closes or replaces the channel. GU 7DC2C uses 0x800 to skip the HDE
    /// start delay and 2 to keep the active duration refreshed each tick.
    pub fn open_sustained_attack_channel(&mut self, channel: AttackChannel, row: u16) {
        self.open_attack_channel_with(channel, row, 0, 0x802, 0.0);
    }

    /// Open a fresh serial on the selected GU channel clocked by pure scene time (`7DC2C` `a4 = 5`),
    /// trimming `elapsed` scene frames from its initial delay and active duration.
    pub fn open_attack_channel_scene_clock(
        &mut self,
        channel: AttackChannel,
        row: u16,
        flags: u32,
        elapsed: f32,
    ) {
        self.open_attack_channel_with(channel, row, flags, 5, elapsed);
    }

    fn open_attack_channel_with(
        &mut self,
        channel: AttackChannel,
        row: u16,
        flags: u32,
        a4: u32,
        elapsed: f32,
    ) {
        // GU checks hunter hits locally (16B15C). AI ownership only controls
        // who chooses the action, not who plays its collision markers.
        let open: unsafe extern "C" fn(u32, u32, u32, u32) -> u32 =
            unsafe { core::mem::transmute(entry(0x7dc2c)) };
        unsafe {
            if open(self.actor.addr(), channel as u32, row.into(), a4) != 0 {
                if let Some(hit) = self.live_attack_channel(channel) {
                    if elapsed.is_finite() && elapsed > 0.0 {
                        let delay: f32 = hit.get(Field::at(92));
                        let dur: f32 = hit.get(Field::at(96));
                        let remaining = delay - elapsed;
                        let duration = dur + remaining.min(0.0);
                        if duration <= 0.0 {
                            hit.set(Field::<u8>::at(5), 0);
                            return;
                        }
                        hit.set(Field::at(92), remaining.max(0.0));
                        hit.set(Field::at(96), duration);
                    }
                    if flags != 0 {
                        let field = Field::<u32>::at(64);
                        hit.set(field, hit.get(field) | flags);
                    }
                    super::direction::record_channel(self, row, hit.addr());
                }
            }
        }
    }

    fn live_attack_channel(&self, channel: AttackChannel) -> Option<Object<'_>> {
        // AttackChannel only indexes GU's two embedded status contacts.
        let hit = unsafe { self.status.embedded(2456 + 184 * channel as usize) };
        (hit.get::<u8>(Field::at(5)) != 0).then_some(hit)
    }

    /// Change a live channel's HDE power and hunter reaction without restarting
    /// its timing, resetting its hit serial or changing the shared HDE resource.
    pub fn set_attack_channel_hit(&mut self, channel: AttackChannel, power: u16, reaction: u8) {
        if let Some(hit) = self.live_attack_channel(channel) {
            hit.set(Field::at(56), power);
            hit.set(Field::at(58), reaction);
        }
    }

    /// Raise an active channel's remaining duration without changing its delay or serial.
    pub fn extend_attack_channel(&mut self, channel: AttackChannel, frames: f32) {
        if let Some(hit) = self.live_attack_channel(channel)
            && frames.is_finite()
            && frames > 0.
            && frames > hit.get::<f32>(Field::at(96))
        {
            hit.set(Field::at(96), frames);
        }
    }

    /// GU 7E048 retires only this channel and clears its per-channel status word.
    pub fn close_attack_channel(&mut self, channel: AttackChannel) {
        let close: unsafe extern "C" fn(u32, u32) -> u32 =
            unsafe { core::mem::transmute(entry(0x7e048)) };
        unsafe { close(self.actor.addr(), channel as u32) };
    }

    /// Close the active attack channels using GU's action-switch cleanup.
    pub fn close_attacks(&mut self) {
        let close: unsafe extern "C" fn(u32) -> u32 =
            unsafe { core::mem::transmute(entry(0x7e084)) };
        unsafe { close(self.actor.addr()) };
    }

    /// Run species code once per crossed marker in an ordered single-action track
    /// of at most 253 samples. The callback receives the marker and live pose frame.
    pub fn tick_motion_action_with(
        &mut self,
        clip: u16,
        first_frame: u32,
        markers: &[u32],
        mut on_marker: impl FnMut(&mut Self, u32, f32),
    ) {
        self.tick_motion_sequence(
            first_frame,
            &[MotionSegment {
                clip,
                markers,
                transition: 0,
            }],
            |ctx, _, sample, now| on_marker(ctx, sample, now),
        );
    }

    /// Preserve the per-action cursor across clip changes and resume EMC after the last clip.
    pub fn tick_motion_sequence(
        &mut self,
        first: u32,
        segments: &[MotionSegment<'_>],
        on_marker: impl FnMut(&mut Self, u16, u32, f32),
    ) {
        self.tick_motion_sequence_with(first, segments, |_, _| 4., on_marker, Self::resume_emc);
    }

    pub fn tick_motion_sequence_with(
        &mut self,
        first: u32,
        segments: &[MotionSegment<'_>],
        blend: impl FnMut(&Self, u16) -> f32,
        on_marker: impl FnMut(&mut Self, u16, u32, f32),
        on_complete: impl FnOnce(&mut Self),
    ) {
        if self.tick_motion_sequence_local(first, segments, blend, on_marker)
            && self.locally_owned()
        {
            on_complete(self);
        }
    }

    /// Advance clips and markers on either peer. Returns true on the last
    /// clip's terminal sample. Callers supporting mid-action AI handoffs can
    /// retain this signal until ownership changes or a new action starts.
    pub fn tick_motion_sequence_local(
        &mut self,
        first: u32,
        segments: &[MotionSegment<'_>],
        mut blend: impl FnMut(&Self, u16) -> f32,
        mut on_marker: impl FnMut(&mut Self, u16, u32, f32),
    ) -> bool {
        const PHASE: Field<u8> = Field::at(417);
        let phase = self.status.get(PHASE);
        if segments.is_empty()
            || phase == 255
            || segments.iter().map(|s| s.markers.len() + 1).sum::<usize>() > 254
        {
            return false;
        }
        let action = self.current_action();
        let mut entering = phase == 0;
        let mut cursor = usize::from(phase.saturating_sub(1));
        let mut base = 0;
        let mut start = first;
        for (i, segment) in segments.iter().enumerate() {
            let end = base + segment.markers.len();
            if cursor > end {
                base = end + 1;
                continue;
            }
            let frame = if entering {
                cursor = base + segment.markers.partition_point(|&s| s < start);
                self.status.set(PHASE, 1 + cursor as u8);
                self.play_clip_blended(segment.clip, start, blend(self, segment.clip));
                start as f32
            } else {
                self.character().motion_sample()
            };
            while cursor < end {
                let stamp = segment.markers[cursor - base];
                if !frame.is_finite() || stamp as f32 > frame {
                    break;
                }
                cursor += 1;
                self.status.set(PHASE, 1 + cursor as u8);
                on_marker(self, segment.clip, stamp, frame);
                if self.current_action() != action || self.status.get(PHASE) != 1 + cursor as u8 {
                    return false;
                }
            }
            if i + 1 < segments.len() {
                let ready = if segment.transition == MotionSegment::ON_END {
                    !entering && self.character().motion_ended()
                } else {
                    frame.is_finite() && frame >= segment.transition as f32
                };
                if !ready {
                    return false;
                }
                base = end + 1;
                cursor = base;
                entering = true;
                start = 0;
            }
        }
        !entering && self.character().motion_ended()
    }

    /// Whether GU has reported the terminal sample of the active motion.
    #[deprecated(note = "use ctx.character().motion_ended()")]
    pub fn motion_ended(&self) -> bool {
        self.character().motion_ended()
    }

    /// Restart the motion sequence owned by this action's behavior callback.
    pub fn restart_motion_sequence(&mut self) {
        self.status.set(Field::at(417), 0u8);
    }

    /// Finish a plugin-driven slain pose on this console. A134C stage zero asks
    /// the actor for its body gather point only for hunt kind zero and handle -1.
    /// Consume the terminal phase even when the scene declines the gather point.
    pub fn finish_slain_motion(&mut self) {
        let phase = Field::<u8>::at(417);
        if self.current_action().group != 11
            || matches!(self.status.get(phase), 0 | 255)
            || !self.character().motion_ended()
        {
            return;
        }
        self.status.set(phase, 255);
        let actor = self.actor.addr();
        let hunt_kind: unsafe extern "C" fn(u32) -> u32 =
            unsafe { core::mem::transmute(entry(0x81640)) };
        if self.status.get::<i32>(Field::at(23864)) == -1 && unsafe { hunt_kind(actor) } == 0 {
            let methods = self.actor.get(Field::<*const usize>::at(0));
            let body_point: unsafe extern "C" fn(u32) =
                unsafe { core::mem::transmute(*methods.add(1056 / 4)) };
            unsafe { body_point(actor) };
        }
    }

    /// Finish the local pose through GU, retaining a generation-checked
    /// reference only if the native body point was created by this call.
    /// Point ownership, skill rolls and rewards remain with the engine.
    pub fn finish_slain_motion_tracked(&mut self) -> Option<crate::gather::BodyCarve> {
        let handle = Field::<i32>::at(23864);
        let vacant = self.status.get(handle) == -1;
        let track = vacant && crate::gather::track_allocations();
        self.finish_slain_motion();
        if !track {
            return None;
        }
        crate::gather::BodyCarve::capture(self.status.get(handle), self.character().area())
    }

    /// Call once on entry to a custom damage reaction, as GU A134C does.
    /// GU 82D8C keeps protected scripts and otherwise lets 8282C choose
    /// the recovery state. This resets the local cursor without dispatching.
    pub fn interrupt_emc_for_reaction(&mut self) {
        let interrupt: unsafe extern "C" fn(u32, u32, u32) -> u32 =
            unsafe { core::mem::transmute(entry(0x82d8c)) };
        unsafe { interrupt(self.actor_address(), 18, 0) };
    }

    pub fn next_emc_action(&self) -> Option<ActionId> {
        let pc = self.actor.get::<*const u8>(Field::at(29432));
        (!pc.is_null() && unsafe { *pc } == 0)
            .then(|| unsafe { ActionId::new(*pc.add(1), *pc.add(2)) })
    }

    /// Keep the final pose if EMC already points to another accepted action.
    /// GU A59FC processes the scheduling flag on its normal simulation update.
    pub fn resume_into_next_action(&mut self, accepts: impl FnOnce(ActionId) -> bool) {
        let phase = Field::<u8>::at(417);
        if self.status.get(phase) == 255 {
            return;
        }
        if self.locally_owned()
            && let Some(next) = self.next_emc_action()
        {
            if self.current_action() != next && accepts(next) {
                self.schedule_emc();
                return;
            }
        }
        self.resume_emc();
    }

    /// Hand control to GU's interpreter on its next update, preserving the current target and pose.
    pub fn schedule_emc(&mut self) {
        let phase = Field::<u8>::at(417);
        if self.locally_owned() && self.status.get(phase) != 255 {
            self.status.set(phase, 255);
            let schedule: unsafe extern "C" fn(u32, u32) -> u32 =
                unsafe { core::mem::transmute(entry(0x82510)) };
            unsafe {
                schedule(self.actor_address(), 0);
            }
        }
    }

    fn emc_script(&self, table: u8, state: u8) -> Option<u32> {
        if table >= 21 {
            return None;
        }
        let tables = unsafe { Object::at(self.actor.get(Field::at(29428))) }?;
        let scripts = unsafe { Object::at(tables.get(Field::at(4 * usize::from(table)))) }?;
        // GU script lists are null-terminated. Stop at the first missing row.
        for i in 0..=state {
            let pc = scripts.get::<u32>(Field::at(4 * usize::from(i)));
            if pc == 0 {
                return None;
            }
            if i == state {
                return Some(pc);
            }
        }
        None
    }

    /// Local interpreter position (table, slot, byte offset of the next instruction).
    /// Match against known offsets of the loaded program. A network action packet
    /// does not transfer this cursor, and a missing or unrelated cursor is possible.
    pub fn emc_position(&self) -> Option<(u8, u8, u32)> {
        let pc = self.actor.get::<u32>(Field::at(29432));
        if pc == 0 {
            return None;
        }
        let table = self.emc_table();
        let slot = self.emc_state();
        let start = self.emc_script(table, slot)?;
        Some((table, slot, pc.checked_sub(start)?))
    }

    /// Evaluate the first arm of GU's EMC 2E for target slot zero. GU uses
    /// the stored coordinates even when the target index has been cleared.
    pub fn emc_target_positive(&self) -> bool {
        // 87520 receives the operands, then scans to the else on a negative
        // angle. Two empty arms let GU calculate its own skip without moving PC.
        const ARGS: &[u8] = &[0, 0, 0x2e, 2, 0x2e, 0xff, 0xff];
        let branch: unsafe extern "C" fn(u32, *const u8) -> i32 =
            unsafe { core::mem::transmute(entry(0x87520)) };
        unsafe { branch(self.actor_address(), ARGS.as_ptr()) == 0 }
    }

    /// Return to a main-table state after an interruption. Discard the macro
    /// return stack and delay as GU 8282C does, without replaying spawn setup.
    /// A missing state keeps the native continuation.
    pub fn resume_emc_at_state(&mut self, state: u8) {
        if !self.locally_owned() || self.status.get::<u8>(Field::at(417)) == 255 {
            return;
        }
        if let Some(pc) = self.emc_script(0, state) {
            self.actor.set(Field::at(29432), pc);
            self.actor.set(EMC_TABLE, 0);
            self.actor.set(EMC_STATE, state);
            self.actor.set(Field::at(29440), 0f32);
            self.actor.set(Field::at(29444), 0u8);
            self.actor.set(Field::at(29516), 0u8);
        }
        self.resume_emc();
    }

    /// Resolve the primary target through GU C2884 and retain the resulting
    /// point until the next explicit update.
    pub fn capture_look_target(&mut self) {
        let capture: unsafe extern "C" fn(u32, u32, u32) -> u32 =
            unsafe { core::mem::transmute(entry(0xc2884)) };
        unsafe {
            capture(self.actor_address(), 0, 0);
        }
    }

    /// Configure GU A79F8 for the current frame. The six positive and
    /// negative shares correspond to indices in the DTP look list.
    pub fn track_from(
        &mut self,
        origin: [f32; 3],
        yaw: u16,
        rate: f32,
        positive: [u16; 6],
        negative: [u16; 6],
    ) {
        if !origin.into_iter().all(f32::is_finite) || !rate.is_finite() || rate <= 0. {
            return;
        }
        self.actor.set(Field::at(29996), positive);
        self.actor.set(Field::at(30008), negative);
        self.actor.set(Field::at(30020), rate);
        self.actor.set(Field::at(30024), 3u8);
        self.actor.set(Field::at(30025), 1u8);
        self.actor
            .set(Field::at(30032), [origin[0], origin[1], origin[2], 0.]);
        self.actor.set(Field::at(30064), u32::from(yaw));
    }

    /// Run GU's normal paint handler without re-entering a species callback.
    pub fn apply_paint(&mut self) {
        let apply: unsafe extern "C" fn(u32) -> u32 =
            unsafe { core::mem::transmute(entry(0xc0908)) };
        unsafe {
            apply(self.actor_address());
        }
    }

    /// Airborne-hit buildup queued by GU 9DBF8, before the A3300 pass.
    pub fn take_mount_buildup(&mut self) -> u16 {
        let queued = Field::<i16>::at(1242);
        let amount = self.status.get(queued).max(0);
        self.status.set(queued, 0);
        amount as u16
    }

    /// Add to this tick's queue, leaving the threshold and eligibility to GU.
    pub fn queue_mount_buildup(&mut self, amount: u16) {
        let queued = Field::<i16>::at(1242);
        self.status.set(
            queued,
            self.status.get(queued).saturating_add_unsigned(amount),
        );
    }

    /// Native airborne-hit meter, separate from the KO and exhaust meters.
    pub fn mount_buildup(&self) -> u16 {
        self.status.get::<i16>(Field::at(23950)).max(0) as u16
    }
    pub fn restore_mount_buildup(&mut self, amount: u16) {
        let threshold = self.status.get::<i16>(Field::at(23952)).max(0);
        self.status
            .set(Field::at(23950), amount.min(threshold as u16) as i16);
    }

    /// Replace GU's queued rage and clear the pending enrage bit for a
    /// controller that supplies its own native rage state.
    pub fn set_pending_rage(&mut self, value: u16) {
        self.status
            .set(Field::at(1296), value.min(i16::MAX as u16) as i16);
        let requests = Field::<u16>::at(866);
        self.status.set(requests, self.status.get(requests) & !4);
    }

    /// Complete a plugin-owned decision action without starting an animation.
    pub fn resume_emc(&mut self) {
        let phase = Field::<u8>::at(417);
        // A replica may finish its recovery just before it becomes the owner.
        // Only consume the phase when we can actually schedule GU's interpreter.
        if self.locally_owned() && self.status.get(phase) != 255 {
            let previous = self.status.get(phase);
            self.status.set(phase, 255);
            let table = self.actor.get(Field::<*const usize>::at(0));
            let resume: unsafe extern "C" fn(u32) -> u32 =
                unsafe { core::mem::transmute(*table.add(988 / 4)) };
            if unsafe { resume(self.actor_address()) } == super::behavior::RETRY
                && self.status.get(phase) == 255
            {
                self.status.set(phase, previous);
            }
        }
    }

    pub fn previous_action(&self) -> ActionId {
        ActionId::new(self.actor.get(PREV_GROUP), self.actor.get(PREV_SLOT))
    }

    pub fn health(&self) -> (u32, u32) {
        let current = self.status.get(HEALTH).max(0) as u32;
        let max = self.status.get(MAX_HEALTH).max(0) as u32;
        (current, max)
    }

    /// Write the monster's live HP (`status + 880`) clamped to `0..=max_hp` on the simulation owner.
    pub fn set_health(&mut self, hp: u32) {
        if !self.locally_owned() {
            return;
        }
        let max = self.status.get(MAX_HEALTH).max(0) as u32;
        let clamped = if max > 0 { hp.min(max) } else { hp };
        self.status.set(HEALTH, clamped as i32);
    }

    /// Restore all hitzone slots to their default DTT rows (`0xBABF4`).
    pub fn reset_hit_zones(&mut self) {
        if self.actor.get::<u32>(Field::at(30188)) == 0 {
            return;
        }
        let reset: unsafe extern "C" fn(u32) = unsafe { core::mem::transmute(entry(0xbabf4)) };
        unsafe { reset(self.actor.addr()) };
    }

    /// Redirect a single hitzone `slot` (`0..8`) to alternate DTT row `alt_row` (`0..8`) via `0xBABB8`.
    pub fn set_hit_zone(&mut self, slot: u8, alt_row: u8) {
        if slot >= 8 || alt_row >= 8 || self.actor.get::<u32>(Field::at(30188)) == 0 {
            return;
        }
        let select: unsafe extern "C" fn(u32, u32, u32) =
            unsafe { core::mem::transmute(entry(0xbabb8)) };
        unsafe { select(self.actor.addr(), u32::from(slot), u32::from(alt_row)) };
    }

    /// Point a single live hitzone at a resident GU ten-byte row. Like BABB8,
    /// this updates a per-actor pointer, leaving the shared DTT untouched.
    /// Call reset_hit_zones to return to the native table.
    pub fn set_static_hit_zone(&mut self, slot: u8, row: &'static [u8; 10]) {
        if slot < 8 && self.actor.get::<u32>(Field::at(30188)) != 0 {
            self.status
                .set(Field::at(1048 + 4 * usize::from(slot)), row.as_ptr() as u32);
        }
    }

    /// Check GU's native rage flag (`0x81744`: `actor+5129 & 0x40 == 0 && status+1304 == 1`,
    /// used by Challenger skills `0x694D0` and EMC opcode `0x1C`).
    pub fn is_native_enraged(&self) -> bool {
        self.actor.get::<u8>(Field::at(5129)) & 0x40 == 0 && self.status.get(FATIGUED_STATE) == 1
    }

    /// Set GU's native rage flag byte (`status + 1304`) on the simulation owner.
    pub fn set_native_enraged(&mut self, enraged: bool) {
        if self.locally_owned() {
            self.status.set(FATIGUED_STATE, u8::from(enraged));
        }
    }

    pub fn health_ratio(&self) -> f32 {
        let (current, max) = self.health();
        if max == 0 {
            0.0
        } else {
            current as f32 / max as f32
        }
    }

    pub fn target_distance(&self) -> Option<f32> {
        let dist = self.actor.get(TARGET_DISTANCE);
        (dist.is_finite() && dist >= 0.0).then_some(dist)
    }

    /// BCB9C records the current battle phase at status +704.
    pub fn in_battle(&self) -> bool {
        self.status.get::<u8>(Field::at(704)) == 1
    }

    /// Restore a cleared discovery bit without extending C9604's countdown.
    /// The caller must validate the hunter's presence in the current area.
    pub fn restore_hunter_detection(&mut self, slot: u8) {
        if slot < 4 && self.locally_owned() && self.in_battle()
            && self.status.get::<f32>(Field::at(712 + usize::from(slot) * 4)) > 0.
        {
            let mask = Field::<u8>::at(589);
            self.status.set(mask, self.status.get(mask) | (1 << slot));
        }
    }

    /// BAD44 applies a signed delta and clamps each hunter's native threat.
    pub fn add_hunter_threat(&mut self, slot: u8, delta: i32) {
        if slot < 4 && self.locally_owned() {
            let add: unsafe extern "C" fn(u32, u32, i32) -> u32 =
                unsafe { core::mem::transmute(entry(0xbad44)) };
            unsafe { add(self.actor_address(), u32::from(slot), delta) };
        }
    }

    /// Hunter slots currently recognized by GU.
    pub fn detected_hunters(&self) -> u8 {
        self.status.get::<u8>(Field::at(589)) & 15
    }

    /// Whether the monster is currently enraged (`sub_816F0` for EMC 0x24).
    pub fn is_enraged(&self) -> bool {
        self.status.get(FATIGUED_STATE) != 1 && matches!(self.status.get(ENRAGED_STATE), 1..=3)
    }

    /// Attack coefficient currently used by GU contacts. In an attack-rate
    /// bonus callback this is C0528's freshly calculated value.
    pub fn attack_rate(&self) -> f32 {
        self.status.get(Field::at(900))
    }

    /// Explicitly enter GU's active rage state via BD184 and set its duration.
    /// 711E8 requires a loaded tune object. BD184 also checks the actor flags.
    pub fn start_enrage(&mut self, frames: f32) -> bool {
        if !self.locally_owned()
            || self.health().0 == 0
            || !frames.is_finite()
            || frames <= 0.
            || self.actor.get::<u32>(Field::at(30188)) == 0
            || self.status.get::<u32>(Field::at(424)) & 0x80001 != 1
        {
            return false;
        }
        let start: unsafe extern "C" fn(u32, u32) = unsafe { core::mem::transmute(entry(0xbd184)) };
        unsafe { start(self.actor_address(), 2) };
        if self.status.get(ENRAGED_STATE) != 2 {
            return false;
        }
        self.status.set(ENRAGED_FRAMES, frames);
        true
    }

    /// Remaining GU frames on the active native rage timer (`status+1292`).
    pub fn enrage_frames(&self) -> f32 {
        self.status.get(ENRAGED_FRAMES)
    }

    /// Extend the active native rage timer initialized by BD184. Pending and
    /// ending transitions are left to GU's state machine.
    pub fn extend_enrage(&mut self, remaining_frames: f32) {
        if self.locally_owned()
            && self.status.get(ENRAGED_STATE) == 2
            && remaining_frames.is_finite()
            && remaining_frames > self.status.get(ENRAGED_FRAMES)
        {
            self.status.set(ENRAGED_FRAMES, remaining_frames);
        }
    }

    /// Explicitly leave GU's native rage state via `BD184(actor, 0)` and clear
    /// the remaining timer.
    pub fn end_enrage(&mut self) {
        if !self.locally_owned() {
            return;
        }
        if self.status.get(ENRAGED_STATE) != 0 {
            let end: unsafe extern "C" fn(u32, u32) = unsafe { core::mem::transmute(entry(0xbd184)) };
            unsafe { end(self.actor_address(), 0) };
        }
        self.status.set(ENRAGED_FRAMES, 0.0f32);
    }

    /// Whether the monster is currently fatigued (`sub_81744` for EMC 0x1C).
    pub fn is_fatigued(&self) -> bool {
        self.actor.get::<u8>(Field::at(5129)) & 0x40 == 0 && self.status.get(FATIGUED_STATE) == 1
    }

    /// Whether the monster is in ferocious/hyper state (`0x81790`: `[status + 24051] != 0`).
    pub fn is_ferocious(&self) -> bool {
        self.status.get(FEROCIOUS_STATE) != 0
    }

    /// Native stagger count (9D428), capped at 14 by 97DDC and 99D64.
    /// CB22C restores all eight counts and remaining durability before a
    /// received action starts. See `part_break_stage` for cut/break progress.
    pub fn part_break_state(&self, part: u8) -> u8 {
        if part >= 8 {
            return 0;
        }
        self.status.get(Field::at(956 + 12 * usize::from(part)))
    }

    /// Quest difficulty with zero-based rank values.
    #[deprecated(note = "use mhgu_sdk::scene::Scene::quest_rank()")]
    pub fn quest_rank_raw(&self) -> u8 {
        Scene::quest_rank().map_or(0, |rank| rank as u8)
    }

    /// Active `EMC` table index (`actor+29436`).
    pub fn emc_table(&self) -> u8 {
        self.actor.get(EMC_TABLE)
    }

    /// Active `EMC` script index within the current table (`actor+29437`).
    pub fn emc_state(&self) -> u8 {
        self.actor.get(EMC_STATE)
    }

    /// Query `vtable[133]` (`0x214`, `sub_81FF8` / EMC `0x6f`).
    pub fn emc_mode(&self) -> u8 {
        let vtable = unsafe { *(self.actor.addr() as *const *const u32) };
        if vtable.is_null() {
            return 0;
        }
        let fn_addr = unsafe { *vtable.add(133) };
        if fn_addr == 0 {
            return 0;
        }
        let query: unsafe extern "C" fn(u32, u32) -> i32 = unsafe { core::mem::transmute(fn_addr) };
        let val = unsafe { query(self.actor.addr(), 0) };
        val.clamp(0, 255) as u8
    }

    /// Shortest horizontal angle (0..=180 deg) from monster facing to target slot 0.
    pub fn target_angle_deg(&self) -> f32 {
        let dx = self.status.get(TARGET0_X) - self.status.get(STATUS_POS_X);
        let dz = self.status.get(TARGET0_Z) - self.status.get(STATUS_POS_Z);
        let target_deg = atan2_deg_approx(dx, dz);
        let yaw_deg = ((self.status.get(STATUS_YAW_U16) & 0xFFFF) as f32) * (360.0 / 65536.0);
        let mut diff = target_deg - yaw_deg;
        while diff > 180.0 {
            diff -= 360.0;
        }
        while diff < -180.0 {
            diff += 360.0;
        }
        if diff < 0.0 { -diff } else { diff }
    }

    pub fn rule_state(&self) -> RuleEvalState {
        let mut part_broken_mask = 0u8;
        let mut target_valid_mask = 0u8;
        for idx in 0..8u8 {
            if self.part_break_state(idx) != 0 {
                part_broken_mask |= 1 << idx;
            }
            if self
                .status
                .get::<u8>(Field::at(TARGET_SLOTS_BASE + usize::from(idx)))
                != 0xFF
            {
                target_valid_mask |= 1 << idx;
            }
        }
        let dy = self.status.get(TARGET0_Y) - self.status.get(STATUS_POS_Y);
        let gh = self.status.get(STATUS_POS_Y) - self.status.get(GROUND_Y);
        RuleEvalState {
            area: self.character().area(),
            sub_kind: self.sub_kind(),
            quest_rank: Scene::quest_rank().map_or(0, |rank| rank as u8),
            part_broken_mask,
            target_valid_mask,
            target_kind: self.status.get(TARGET_KIND),
            move_mode: self.status.get(MOVE_MODE),
            emc_mode: self.emc_mode(),
            emc_table: self.emc_table(),
            emc_state: self.emc_state(),
            quest_map: self.status.get(QUEST_MAP),
            previous_action: self.previous_action(),
            health_ratio: self.health_ratio(),
            target_distance: self.target_distance(),
            target_angle: self.target_angle_deg(),
            target_dy: if dy < 0.0 { -dy } else { dy },
            self_ground_h: if gh < 0.0 { -gh } else { gh },
            actor_flags: self.actor.get(ACTOR_FLAGS),
            status_flags: self.status.get(STATUS_FLAGS),
            enraged: self.is_enraged(),
            fatigued: self.is_fatigued(),
            ferocious: self.is_ferocious(),
        }
    }

    /// Request GU's monster action dispatcher (`sub_76154`) to enter `action`.
    ///
    /// Returns `false` if this console does not own the monster's simulation.
    pub fn request_action(&mut self, action: ActionId, mode: TransitionMode) -> bool {
        if !self.locally_owned() {
            return false;
        }
        let dispatch: unsafe extern "C" fn(u32, u32, i32, i32, i32) -> i32 =
            unsafe { core::mem::transmute(entry(0x76154)) };
        unsafe {
            dispatch(
                self.actor.addr(),
                u32::from(action.group),
                i32::from(action.slot),
                mode as i32,
                0,
            );
        }
        true
    }
}

fn atan2_deg_approx(y: f32, x: f32) -> f32 {
    if x == 0.0 && y == 0.0 {
        return 0.0;
    }
    let ax = if x < 0.0 { -x } else { x };
    let ay = if y < 0.0 { -y } else { y };
    let (num, den) = if ax > ay { (ay, ax) } else { (ax, ay) };
    let r = num / den;
    let r2 = r * r;
    // Fast minimax atan(r) in radians on [0, 1], max error < 0.005 rad (< 0.3 deg)
    let mut ang = (0.97239411 - 0.19194795 * r2) * r;
    if ay > ax {
        ang = core::f32::consts::FRAC_PI_2 - ang;
    }
    if x < 0.0 {
        ang = core::f32::consts::PI - ang;
    }
    if y < 0.0 {
        ang = -ang;
    }
    ang * (180.0 / core::f32::consts::PI)
}
