//! Scoped handle and helpers for live GU hunters (`uPlayerBase` / `uPlayerQuest` / `uPlayerLobby`).
//!
//! `Hunter<'a>` composes [`crate::character::Character`] (GU `uFestaChar`) and exposes
//! hunter-specific equipment, status, weapon-part attachment, and contact-sound operations.
//! Fields that belong exclusively to `uPlayerQuest` require either [`Hunter::is_quest`] or a
//! quest-hunter callback contract.

pub mod carry;
pub mod ground;
pub mod interaction;
pub mod party;

use crate::{
    character::Character,
    memory::{Field, Object, entry},
};

core::arch::global_asm!(
    ".syntax unified",
    ".arm",
    ".fpu vfpv3",
    ".text",
    ".align 2",
    ".global mhgu_timed_attack_bonus",
    ".hidden mhgu_timed_attack_bonus",
    ".type mhgu_timed_attack_bonus,%function",
    "mhgu_timed_attack_bonus:",
    "vmov s0,r2",
    "mov r2,#0",
    "bx r3",
);
unsafe extern "C" {
    fn mhgu_timed_attack_bonus(actor: u32, amount: i32, frames: u32, setter: usize);
}

const EQUIPMENT_PTR: Field<u32> = Field::at(5060);
const HEALTH: Field<i16> = Field::at(5078);
const SHARPNESS_GRADE_CACHE: Field<u32> = Field::at(5104);
const TARGET_YAW: Field<u16> = Field::at(5280);
const PRIMARY_WEAPON_PART: Field<u32> = Field::at(9120);
const ACTION_GROUP: Field<u16> = Field::at(9478);
const ACTION_SLOT: Field<u16> = Field::at(9482);
const SHARPNESS_POINTS: Field<i32> = Field::at(10100);
const SHARPNESS_MAX: Field<i32> = Field::at(10104);
const ATTACK_BONUS: Field<i8> = Field::at(10242);
const SUPER_ARMOR_TIMER: Field<f32> = Field::at(10288);
const IMPACT_RESISTANCE_TIMER: Field<f32> = Field::at(10296);
const RESTRAIN_TIMER_A: Field<i32> = Field::at(10404);
const RESTRAIN_TIMER_B: Field<i32> = Field::at(10412);
const EVADE_INVULNERABILITY: Field<f32> = Field::at(11072);

/// GU SND commands `0x67` (surface) and `0x68` (equipment), dispatched with the
/// hunter's live floor material, equipped armour sound type, and area filters.
#[derive(Clone, Copy)]
pub enum ContactSound {
    Footstep(u8),
    Armour,
    WaistArmour,
    ArmArmour,
}

/// Borrowed handle to a live GU hunter (`uPlayerBase` derivative) valid for the current callback.
#[repr(transparent)]
#[derive(Clone, Copy)]
pub struct Hunter<'a>(Character<'a>);

impl<'a> Hunter<'a> {
    pub(crate) fn from_object(actor: Object<'a>) -> Self {
        Self(Character::from_object(actor))
    }

    /// Wrap a raw GU hunter pointer on the game thread.
    ///
    /// # Safety
    /// `actor` must point to a live GU hunter (`uPlayerBase` or subclass) for `'a`.
    pub unsafe fn from_raw(actor: u32) -> Option<Self> {
        unsafe { Character::from_raw(actor) }.map(Self)
    }

    /// Look up the live local hunter on GU's game thread.
    ///
    /// # Safety
    /// Call on GU's game thread and do not retain the returned handle past this callback.
    pub unsafe fn local() -> Option<Self> {
        unsafe { Self::from_raw(local()?) }
    }

    /// Resolve the live quest roster identity without assuming a slot number.
    pub fn member(self) -> Option<party::Member> {
        party::member(self.actor_address())
    }

    pub fn character(self) -> Character<'a> {
        self.0
    }

    pub fn actor_address(self) -> u32 {
        self.0.actor_address()
    }

    pub fn area(self) -> u8 {
        self.0.area()
    }

    /// Whether the hunter is in the area GU is displaying (falling back to the local hunter during setup).
    pub fn in_displayed_area(self) -> bool {
        let owner = self.area();
        crate::scene::Scene::active_area()
            .or_else(|| unsafe { Self::local().map(Self::area) })
            == Some(owner)
    }

    /// Check a peer against both the observer and the displayed scene during area transitions.
    pub fn visible_to(self, observer: Hunter<'_>) -> bool {
        let owner = self.area();
        owner == observer.area()
            && crate::scene::Scene::active_area().is_none_or(|area| area == owner)
    }

    /// Whether this actor has the `uPlayerQuest` layout used by weapon actions.
    pub fn is_quest(self) -> bool {
        unsafe {
            let vtable = self.0.object().get::<*const usize>(Field::at(0));
            if vtable.is_null() {
                return false;
            }
            let get_type: unsafe extern "C" fn(u32) -> *const usize =
                core::mem::transmute(vtable.add(5).read());
            let quest = entry(0x1886bb8) as *const usize; // uPlayerQuest
            let mut kind = get_type(self.actor_address());
            while !kind.is_null() {
                if kind == quest {
                    return true;
                }
                // MtDTI's parent descriptor is set by GU 7AEDCC.
                kind = kind.add(4).read() as *const usize;
            }
            false
        }
    }

    /// Whether a quest hunter currently has positive HP (`actor + 5078 > 0`).
    ///
    /// # Safety
    /// Requires a live `uPlayerQuest` layout.
    pub unsafe fn is_alive(self) -> bool {
        self.0.object().get(HEALTH) > 0
    }

    pub fn equipped_weapon(self) -> Option<u8> {
        let equipment = unsafe { Object::at(self.0.object().get(EQUIPMENT_PTR)) }?;
        Some(equipment.get(Field::at(1236)))
    }

    /// Current primary attack including active modifiers. GU 169548 reads
    /// the same signed field as E173C(equipment + 4, 0) for melee hits.
    pub fn attack_power(self) -> Option<i16> {
        let equipment = unsafe { Object::at(self.0.object().get(EQUIPMENT_PTR)) }?;
        Some(equipment.get(Field::at(800)))
    }

    pub fn is_female(self) -> bool {
        unsafe { Object::at(self.0.object().get(EQUIPMENT_PTR)) }
            .is_some_and(|equipment| equipment.get::<u8>(Field::at(1240)) == 1)
    }

    /// Compare the primary weapon part's bound `rModel` path (GU `BCB6BC` and `307F18`).
    pub fn uses_primary_model(self, path: &core::ffi::CStr) -> bool {
        let Some(part) = self.primary_weapon_part() else {
            return false;
        };
        let model = part.object().get::<u32>(Field::at(240));
        model != 0 && unsafe { core::ffi::CStr::from_ptr((model + 8) as *const _) == path }
    }

    /// Read the hunter's current sharpness grade through the virtual used by GU `178030`.
    ///
    /// # Safety
    /// Requires a live, equipped `uPlayerQuest`.
    pub unsafe fn sharpness_grade(self) -> u32 {
        unsafe {
            let vtable = self.0.object().get::<*const usize>(Field::at(0));
            let grade: unsafe extern "C" fn(u32) -> u32 =
                core::mem::transmute(vtable.add(508 / 4).read());
            grade(self.actor_address())
        }
    }

    /// Hunter target heading (`actor + 5280`, distinct from `character().model_yaw()` at `+4076`).
    pub fn target_yaw(self) -> u16 {
        self.0.object().get(TARGET_YAW)
    }

    /// Current native hunter action `(group, slot)` at `+9478` / `+9482`.
    pub fn current_action(self) -> (u16, u16) {
        (
            self.0.object().get(ACTION_GROUP),
            self.0.object().get(ACTION_SLOT),
        )
    }

    /// The active jump flag used by GU 2F4EE0. Unlike the action ID
    /// this survives changes between airborne animations.
    pub fn airborne(self) -> bool {
        self.0.object().get::<u8>(Field::at(10057)) & 0x40 != 0
    }

    /// Remaining evade invulnerability timer (`actor + 11072`) on a quest hunter.
    ///
    /// # Safety
    /// Requires a live `uPlayerQuest`.
    pub unsafe fn evade_invulnerability_remaining(self) -> f32 {
        self.0.object().get(EVADE_INVULNERABILITY)
    }

    /// Query an armor skill bit via GU `2864C4` (`E0DA0`).
    ///
    /// # Safety
    /// Requires a live, equipped hunter (`actor + 5060 != 0`) and a valid GU skill index.
    pub unsafe fn has_skill(self, skill: u32) -> bool {
        if self.0.object().get(EQUIPMENT_PTR) == 0 {
            return false;
        }
        let has: unsafe extern "C" fn(u32, u32) -> u32 =
            unsafe { core::mem::transmute(entry(0x2864c4)) };
        unsafe { has(self.actor_address(), skill) != 0 }
    }

    /// Query a food skill bit via GU `2864D4`.
    ///
    /// # Safety
    /// Requires a live, equipped hunter (`actor + 5060 != 0`) and a valid GU food-skill index.
    pub unsafe fn has_food_skill(self, skill: u32) -> bool {
        if self.0.object().get(EQUIPMENT_PTR) == 0 {
            return false;
        }
        let has: unsafe extern "C" fn(u32, u32) -> u32 =
            unsafe { core::mem::transmute(entry(0x2864d4)) };
        unsafe { has(self.actor_address(), skill) == 1 }
    }

    /// Resolve the effective Evasion level, including GU's conditional bonuses (`2A69DC`).
    ///
    /// # Safety
    /// Requires a live, equipped hunter (`actor + 5060 != 0`).
    pub unsafe fn evasion_level(self) -> i32 {
        if self.0.object().get(EQUIPMENT_PTR) == 0 {
            return 0;
        }
        let query: unsafe extern "C" fn(u32) -> i32 =
            unsafe { core::mem::transmute(entry(0x2a69dc)) };
        unsafe { query(self.actor_address()) }
    }

    /// Whether GU currently restrains a quest hunter from weapon actions and Hunter Arts
    /// (snowman, mud, web, bone/mucus, heavy bubble, stun, paralysis, or sleep;
    /// matches GU `2A98AC`, `2F1900`, and `11E3F44`).
    ///
    /// # Safety
    /// Requires a live `uPlayerQuest`.
    pub unsafe fn is_restrained(self) -> bool {
        unsafe {
            let actor = self.actor_address();
            let bound: unsafe extern "C" fn(u32) -> u32 = core::mem::transmute(entry(0x2a98ac));
            let stunned: unsafe extern "C" fn(u32) -> u32 = core::mem::transmute(entry(0x2f1900));
            bound(actor) != 0
                || stunned(actor) != 0
                || self.0.object().get(RESTRAIN_TIMER_A) > 0
                || self.0.object().get(RESTRAIN_TIMER_B) > 0
        }
    }

    /// Whether a quest hunter currently has Cool Drink active (`actor + 10304 & 0x200`, GU `269338`).
    ///
    /// # Safety
    /// Requires a live `uPlayerQuest`.
    pub unsafe fn has_cool_drink(self) -> bool {
        self.0.object().get::<u32>(Field::at(10304)) & 0x200 != 0
    }

    /// Whether a quest hunter currently has GU's generic temperature-protection flag (`actor + 10328 & 0x100`, GU `26941C`).
    ///
    /// # Safety
    /// Requires a live `uPlayerQuest`.
    pub unsafe fn has_temperature_protection(self) -> bool {
        self.0.object().get::<u32>(Field::at(10328)) & 0x100 != 0
    }

    /// Whether a quest hunter has GU's environmental heat immunity (Heat Cancel / Tropic Hunter /
    /// compound heat-immunity armor skills `16`, `21`, `324` or temperature protection flag; GU `2A5344`/`2A6B4C`).
    ///
    /// # Safety
    /// Requires a live, equipped `uPlayerQuest`.
    pub unsafe fn has_heat_immunity(self) -> bool {
        unsafe {
            self.has_temperature_protection()
                || self.has_skill(16)
                || self.has_skill(21)
                || self.has_skill(324)
        }
    }

    /// Whether a quest hunter has Heat Surge (GU skill `17`, halves heat tick interval).
    ///
    /// # Safety
    /// Requires a live, equipped `uPlayerQuest`.
    pub unsafe fn has_heat_surge(self) -> bool {
        unsafe { self.has_skill(17) }
    }

    /// Advance GU's shared environmental heat clock (2A49C0). The owner
    /// supplies the interval and only calls while actually exposed.
    ///
    /// # Safety
    /// Requires the local quest hunter during active simulation.
    pub unsafe fn tick_environment_heat(self, dt: f32, interval: f32) -> bool {
        if !(dt.is_finite() && dt > 0. && interval.is_finite() && interval > 0.) {
            return false;
        }
        let blocked: unsafe extern "C" fn(u32) -> u32 =
            unsafe { core::mem::transmute(entry(0x27c9d8)) };
        if unsafe { blocked(self.actor_address()) } != 0 {
            return false;
        }
        let actor = self.0.object();
        let flags = Field::<u32>::at(10320);
        actor.set(flags, actor.get(flags) | 0x1000);
        let clock = Field::<f32>::at(10376);
        let time = actor.get(clock) - dt;
        actor.set(clock, if time > 0. { time } else { interval });
        time <= 0.
    }

    /// Apply environmental/heat health loss (`0x2F4930(hunter, -amount)`) without triggering a hit reaction.
    ///
    /// # Safety
    /// Requires a live `uPlayerQuest` on GU's game thread.
    pub unsafe fn deal_environment_damage(self, amount: i32) {
        if amount <= 0 {
            return;
        }
        let apply: unsafe extern "C" fn(u32, i32) =
            unsafe { core::mem::transmute(entry(0x2f4930)) };
        unsafe { apply(self.actor_address(), -amount) };
    }

    /// Borrow the hunter's primary weapon part (`uPlayerBase + 9120`, a `uPlWeapon` derived from `uFestaChar`).
    pub fn primary_weapon_part(self) -> Option<Character<'a>> {
        let addr = self.0.object().get(PRIMARY_WEAPON_PART);
        unsafe { Character::from_raw(addr) }
    }

    /// Access the primary weapon's particle parent if its model is ready.
    pub fn weapon_parent(self) -> Option<u32> {
        self.primary_weapon_part()?.particle_parent()
    }

    /// Sample a joint on the live main weapon part using GU's direct model joint table (`0xC1628`).
    pub fn weapon_joint_pose(self, joint: u8) -> Option<[f32; 16]> {
        let part = self.primary_weapon_part()?;
        if part.object().get::<u32>(Field::at(48)) != self.actor_address() || !part.has_model() {
            return None;
        }
        part.direct_joint_transform(u32::from(joint))
    }

    /// Transform a local offset by the hunter's model root position and model yaw (`+4076`).
    pub fn world_offset(self, offset: [f32; 3]) -> ([f32; 3], u16) {
        self.0.model_world_offset(offset)
    }

    /// Dispatch GU surface/armour contact audio (`0x4F0BE8`).
    pub fn play_contact_sound(self, sound: ContactSound) {
        let (group, variant) = match sound {
            ContactSound::Footstep(cue) => (9, u32::from(cue)),
            ContactSound::Armour => (5, 0),
            // 4F0BE8 type 5 selects the arm and waist slots at +9360/+9364.
            ContactSound::ArmArmour => (5, 1),
            ContactSound::WaistArmour => (5, 2),
        };
        unsafe {
            let engine = (entry(0x1896f5c) as *const u32).read();
            if engine != 0 {
                let play: unsafe extern "C" fn(u32, u32, u32, u32, u32, u32, u32) =
                    core::mem::transmute(entry(0x4f0be8));
                play(engine, self.actor_address(), 0, 0, 0, group, variant);
            }
        }
    }

    /// Apply a timed additive attack bonus in GU's Might Seed slot if it improves the current bonus.
    ///
    /// # Safety
    /// Must be called on the live local `uPlayerQuest` on the game thread.
    pub unsafe fn apply_attack_bonus(self, amount: i8, frames: f32) {
        if self.0.object().get(ATTACK_BONUS) < amount {
            unsafe {
                mhgu_timed_attack_bonus(
                    self.actor_address(),
                    i32::from(amount),
                    frames.to_bits(),
                    entry(0x301e90),
                );
            }
        }
    }

    /// Extend GU's super armor timer without shortening an existing effect.
    ///
    /// # Safety
    /// Must be called on the live local `uPlayerQuest` on the game thread.
    pub unsafe fn grant_super_armor(self, frames: f32) {
        let current = self.0.object().get(SUPER_ARMOR_TIMER);
        self.0.object().set(SUPER_ARMOR_TIMER, current.max(frames));
    }

    /// Extend GU's heavy impact-resistance timer (`actor + 10296`, read by
    /// `0x2F147C` and decremented by `0x29CF68`) without shortening an existing
    /// effect.
    ///
    /// # Safety
    /// Must be called on the live local `uPlayerQuest` on the game thread.
    pub unsafe fn grant_impact_resistance(self, frames: f32) {
        let current = self.0.object().get(IMPACT_RESISTANCE_TIMER);
        self.0
            .object()
            .set(IMPACT_RESISTANCE_TIMER, current.max(frames));
    }

    /// Restore sharpness up to the equipped weapon's current maximum.
    ///
    /// # Safety
    /// Must be called on the live local `uPlayerQuest` on the game thread.
    pub unsafe fn restore_sharpness(self, amount: u16) {
        let restore: unsafe extern "C" fn(u32, i32, u32) =
            unsafe { core::mem::transmute(entry(0x2ad288)) };
        unsafe { restore(self.actor_address(), i32::from(amount), 0) };
    }

    /// Set the current sharpness points and refresh GU's cached grade without a sharpening event.
    ///
    /// # Safety
    /// Must be called on the live local `uPlayerQuest` with an initialized melee weapon.
    pub unsafe fn set_sharpness_points(self, points: i32) {
        let maximum = self.0.object().get(SHARPNESS_MAX);
        let points = points.clamp(0, maximum.max(0));
        let grade: unsafe extern "C" fn(u32, i32) -> u32 =
            unsafe { core::mem::transmute(entry(0x29cdfc)) };
        self.0.object().set(SHARPNESS_POINTS, points);
        let resolved = unsafe { grade(self.actor_address(), points) };
        self.0.object().set(SHARPNESS_GRADE_CACHE, resolved);
    }
}

/// Apply a timed additive attack bonus in GU's Might Seed slot if it improves
/// the current bonus. GU handles expiry, stat recalculation and the HUD.
///
/// # Safety
/// The actor must be the live local quest hunter on the game thread.
pub unsafe fn apply_attack_bonus(actor: u32, amount: i8, frames: f32) {
    if let Some(hunter) = unsafe { Hunter::from_raw(actor) } {
        unsafe { hunter.apply_attack_bonus(amount, frames) };
    }
}

/// Extend GU's super armor timer without shortening an existing effect.
///
/// # Safety
/// The actor must be the live local quest hunter on the game thread.
pub unsafe fn grant_super_armor(actor: u32, frames: f32) {
    if let Some(hunter) = unsafe { Hunter::from_raw(actor) } {
        unsafe { hunter.grant_super_armor(frames) };
    }
}

/// Extend GU's heavy impact-resistance timer (`actor + 10296`) without
/// shortening an existing effect.
///
/// # Safety
/// The actor must be the live local quest hunter on the game thread.
pub unsafe fn grant_impact_resistance(actor: u32, frames: f32) {
    if let Some(hunter) = unsafe { Hunter::from_raw(actor) } {
        unsafe { hunter.grant_impact_resistance(frames) };
    }
}

/// Restore sharpness up to the equipped weapon's current maximum.
///
/// # Safety
/// The actor must be the live local quest hunter on the game thread.
pub unsafe fn restore_sharpness(actor: u32, amount: u16) {
    if let Some(hunter) = unsafe { Hunter::from_raw(actor) } {
        unsafe { hunter.restore_sharpness(amount) };
    }
}

/// Set the current points and refresh GU's cached grade without a sharpening event.
///
/// # Safety
/// The actor must be the live local quest hunter with an initialized melee weapon.
pub unsafe fn set_sharpness_points(actor: u32, points: i32) {
    if let Some(hunter) = unsafe { Hunter::from_raw(actor) } {
        unsafe { hunter.set_sharpness_points(points) };
    }
}

pub(crate) unsafe fn manager() -> Option<u32> {
    let manager = unsafe { (entry(0x1885b58) as *const u32).read() };
    (manager != 0).then_some(manager)
}

pub(crate) unsafe fn local_in(manager: u32) -> u32 {
    let local: unsafe extern "C" fn(u32) -> u32 = unsafe { core::mem::transmute(entry(0x276278)) };
    unsafe { local(manager) }
}

/// Raw pointer to the local live GU hunter on the game thread.
///
/// # Safety
/// Call on GU's game thread and use the actor within this callback.
pub unsafe fn local() -> Option<u32> {
    let actor = unsafe { local_in(manager()?) };
    (actor != 0).then_some(actor)
}

/// # Safety
/// The actor must be a live GU hunter on the game thread.
pub unsafe fn area(actor: u32) -> u8 {
    unsafe {
        Hunter::from_raw(actor)
            .expect("hunter::area requires a non-null actor")
            .area()
    }
}

/// Is the hunter in the area GU is displaying? During scene setup, use the local hunter.
///
/// # Safety
/// The actor must be a live hunter on the game thread.
pub unsafe fn in_displayed_area(actor: u32) -> bool {
    unsafe { Hunter::from_raw(actor) }.is_some_and(Hunter::in_displayed_area)
}

/// Check a peer against both the observer and the displayed scene during area transitions.
///
/// # Safety
/// Both actors must be live hunters on the game thread.
pub unsafe fn visible_to(actor: u32, observer: u32) -> bool {
    let (Some(actor), Some(observer)) =
        (unsafe { Hunter::from_raw(actor) }, unsafe { Hunter::from_raw(observer) })
    else {
        return false;
    };
    actor.visible_to(observer)
}

/// # Safety
/// The actor must be a live quest hunter on the game thread.
pub unsafe fn is_alive(actor: u32) -> bool {
    unsafe { Hunter::from_raw(actor) }.is_some_and(|hunter| unsafe { hunter.is_alive() })
}

/// # Safety
/// The actor must be a live GU hunter on the game thread.
pub unsafe fn equipped_weapon(actor: u32) -> Option<u8> {
    unsafe { Hunter::from_raw(actor) }?.equipped_weapon()
}

/// # Safety
/// The actor must be a live GU hunter on the game thread.
pub unsafe fn is_female(actor: u32) -> bool {
    unsafe { Hunter::from_raw(actor) }.is_some_and(Hunter::is_female)
}

/// Compare the primary part's bound rModel path (GU `BCB6BC` and `307F18`).
///
/// # Safety
/// The actor must be a live GU hunter on the game thread.
pub unsafe fn uses_primary_model(actor: u32, path: &core::ffi::CStr) -> bool {
    unsafe { Hunter::from_raw(actor) }.is_some_and(|hunter| hunter.uses_primary_model(path))
}

/// Read the hunter's current sharpness grade through the virtual used by GU `178030`.
///
/// # Safety
/// The actor must be a live, equipped quest hunter on the game thread.
pub unsafe fn sharpness_grade(actor: u32) -> u32 {
    unsafe {
        Hunter::from_raw(actor)
            .expect("hunter::sharpness_grade requires a non-null actor")
            .sharpness_grade()
    }
}

/// Whether this actor has the task hunter layout used by weapon actions.
///
/// # Safety
/// The actor must be a live GU hunter on the game thread.
pub unsafe fn is_quest(actor: u32) -> bool {
    unsafe { Hunter::from_raw(actor) }.is_some_and(Hunter::is_quest)
}

/// # Safety
/// The actor must be a live, equipped GU hunter on the game thread.
pub unsafe fn has_skill(actor: u32, skill: u32) -> bool {
    unsafe { Hunter::from_raw(actor) }.is_some_and(|hunter| unsafe { hunter.has_skill(skill) })
}

/// # Safety
/// The actor must be a live, equipped GU hunter on the game thread.
pub unsafe fn has_food_skill(actor: u32, skill: u32) -> bool {
    unsafe { Hunter::from_raw(actor) }
        .is_some_and(|hunter| unsafe { hunter.has_food_skill(skill) })
}

/// Resolve the effective Evasion level, including GU's conditional bonuses.
///
/// # Safety
/// The actor must be a live, equipped GU hunter on the game thread.
pub unsafe fn evasion_level(actor: u32) -> i32 {
    unsafe { Hunter::from_raw(actor) }.map_or(0, |hunter| unsafe { hunter.evasion_level() })
}

/// Whether GU currently restrains the hunter from weapon actions and Hunter Arts.
///
/// # Safety
/// The actor must be a live quest hunter on the game thread.
pub unsafe fn is_restrained(actor: u32) -> bool {
    unsafe { Hunter::from_raw(actor) }.is_some_and(|hunter| unsafe { hunter.is_restrained() })
}

/// Access the primary weapon's particle parent if its model is ready.
///
/// # Safety
/// The actor must be a live quest hunter on the game thread.
pub unsafe fn weapon_parent(actor: u32) -> Option<u32> {
    unsafe { Hunter::from_raw(actor)?.weapon_parent() }
}

/// Sample a joint on the live main weapon part using GU's direct model joint table.
///
/// # Safety
/// Call with a live quest hunter on the game thread.
pub unsafe fn weapon_joint_pose(actor: u32, joint: u8) -> Option<[f32; 16]> {
    unsafe { Hunter::from_raw(actor)?.weapon_joint_pose(joint) }
}

/// Transform a local offset by the hunter's model root position and model yaw (`+4076`).
///
/// # Safety
/// The actor must be a live GU hunter on the game thread.
pub unsafe fn world_offset(actor: u32, offset: [f32; 3]) -> ([f32; 3], u16) {
    unsafe {
        Character::from_raw(actor)
            .expect("hunter::world_offset requires a non-null actor")
            .model_world_offset(offset)
    }
}

/// Dispatch GU surface/armour contact audio (`0x4F0BE8`).
///
/// # Safety
/// The hunter must be a live game-thread actor.
pub unsafe fn contact(actor: u32, sound: ContactSound) {
    if let Some(hunter) = unsafe { Hunter::from_raw(actor) } {
        hunter.play_contact_sound(sound);
    }
}
