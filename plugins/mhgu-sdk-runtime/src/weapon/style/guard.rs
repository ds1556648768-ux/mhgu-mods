//! Carry one accepted style block through GU collision, cost and recoil.
use super::controlled_entry;
use core::cell::Cell;
use core::sync::atomic::{
    AtomicBool, AtomicPtr, AtomicU32,
    Ordering::{Acquire, Relaxed, Release},
};
use mhgu_sdk::{
    hunter,
    hunter::party::HunterStates,
    monster::direction,
    weapon::style::{
        action,
        guard::{self, Decision, GuardResult},
        movement,
    },
};

const GROUP: u16 = 32;
const GUARD_ACTIVE: u32 = 16;
const MIN_GUARD_STAMINA: f32 = 150.;
#[derive(Clone, Copy)]
struct Block {
    invulnerability: f32,
    recoil: u32,
    sharpness_power: u32,
}
static BLOCKS: HunterStates<Option<Block>> = HunterStates::new(|| None);

// These are call-stack markers, restored around each nested GU invocation.
static SETTLING_ACTOR: AtomicU32 = AtomicU32::new(0);
static IN_PLACE_SETTLING_ACTOR: AtomicU32 = AtomicU32::new(0);
static SHARPNESS_ENABLED: AtomicBool = AtomicBool::new(false);
static SHARPNESS: guard::SharpnessService = guard::SharpnessService(bind_sharpness);

extern "C" fn bind_sharpness(style: u32, policy: guard::SharpnessPolicy) -> bool {
    let Some(entry) = super::registered_entry(style) else {
        return false;
    };
    entry.sharpness_policy.store(policy as *mut (), Release);
    SHARPNESS_ENABLED.store(true, Release);
    true
}

// GU writes the solved intersection to hit+32 in both branches of 16BB38
// before invoking the style's block policy. Keep the borrow scoped to that pass.
struct IncomingHit {
    actor: u32,
    hit: u32,
    replaced_sound: Cell<bool>,
}
static INCOMING: AtomicPtr<IncomingHit> = AtomicPtr::new(core::ptr::null_mut());
static IMPACT: guard::Impact = guard::Impact(impact_position);

unsafe fn feedback_for(actor: u32) -> Option<guard::GuardFeedback> {
    if actor == 0 || super::controller::mode_active(actor) {
        return None;
    }
    let entry = unsafe {
        super::equipped_entry(actor).or_else(|| super::multiplayer::advertised_entry(actor))?
    };
    entry.stance()?.feedback
}

// 1798CC has already checked the hit's effect type, area and guard result.
// 179E5C also handles target kind 3, which is not a hunter.
#[forge::hook(offset = 0x179e5c)]
unsafe fn guard_effect(manager: u32, hit: u32, point: u32, angles: u32, target: u32) -> u32 {
    unsafe {
        if target == 0
            && let Some(incoming) = INCOMING.load(Relaxed).as_ref()
            && incoming.hit == hit
            && incoming.actor == ((hit + 176) as *const u32).read()
            && ((manager + 10292) as *const u32).read() != 0
            && let Some(feedback) = feedback_for(incoming.actor)
        {
            let position = (point as *const [f32; 3]).read_unaligned();
            let yaw = ((incoming.actor + 12824) as *const u16).read();
            let replaced = feedback(incoming.actor, &position, yaw);
            incoming.replaced_sound.set(replaced.sound);
            if replaced.effect {
                return 0;
            }
        }
    }
    original!(manager, hit, point, angles, target)
}

// Both 178B00 and 175FF4 issue a separate sound request after the effect.
// Keep the decision on the current collision, including for nested contacts.
#[forge::hook(offset = 0x17fc78)]
unsafe fn hit_sound(
    manager: u32,
    actor: u32,
    kind: u32,
    hit: u32,
    point: u32,
    power: u32,
    guarded: u32,
) {
    if guarded == 1
        && let Some(incoming) = unsafe { INCOMING.load(Relaxed).as_ref() }
        && incoming.actor == actor
        && incoming.hit == hit
        && incoming.replaced_sound.replace(false)
    {
        return;
    }
    original!(manager, actor, kind, hit, point, power, guarded)
}

static PRIVATE_ENTRY: guard::PrivateGuardEntry = guard::PrivateGuardEntry(own_private_entry);
extern "C" fn own_private_entry(style: u32) -> bool {
    let Some(entry) = super::registered_entry(style) else { return false };
    if !super::routes::owns_weapon_moves(entry) {
        return false;
    }
    entry.private_guard_entry.store(true, Relaxed);
    true
}

static STANCE: guard::StanceService = guard::StanceService(bind_stance);
extern "C" fn bind_stance(style: u32, stance: &'static guard::Stance) -> bool {
    static FEEDBACK_INSTALLED: AtomicBool = AtomicBool::new(false);
    let Some(entry) = super::registered_entry(style).filter(|e| e.kind.is_some()) else {
        return false;
    };
    if stance.half_angle > 0x8000 {
        return false;
    }
    if stance.half_angle == 0 {
        entry.stance.store(core::ptr::null_mut(), Release);
        return true;
    }
    entry
        .stance
        .store(core::ptr::from_ref(stance).cast_mut(), Release);
    if stance.feedback.is_some() && !FEEDBACK_INSTALLED.swap(true, Relaxed) {
        let base = forge::mem::text_addr();
        forge::install_hook!(base, guard_effect);
        forge::install_hook!(base, hit_sound);
    }
    true
}

static IN_PLACE: guard::InPlaceService = guard::InPlaceService(bind_in_place);
extern "C" fn bind_in_place(style: u32, policy: guard::InPlacePolicy) -> bool {
    let Some(entry) = super::registered_entry(style) else { return false };
    entry.in_place_guard.store(policy as *mut (), Release);
    true
}

unsafe fn in_place(entry: &super::Entry, actor: u32) -> Option<&'static guard::InPlaceGuard> {
    let policy = entry.in_place_guard.load(Acquire);
    if policy.is_null() {
        return None;
    }
    unsafe {
        let policy: guard::InPlacePolicy = core::mem::transmute(policy);
        policy(actor).as_ref().filter(|rule| (1..=0x8000).contains(&rule.half_angle))
    }
}

#[forge::hook(offset = 0x16bb38)]
unsafe fn hunter_collision(manager: u32, hit: u32, actor: u32) -> u32 {
    let mut context = IncomingHit {
        actor,
        hit,
        replaced_sound: Cell::new(false),
    };
    let previous = INCOMING.swap(&mut context, Relaxed);
    let value = unsafe {
        mhgu_sdk::monster::world::resolve_hunter(manager, hit, || original!(manager, hit, actor))
    };
    INCOMING.store(previous, Relaxed);
    value
}

#[forge::hook(offset = 0x16da88)]
unsafe fn attack_direction(manager: u32, hit: u32, start: u32, end: u32) -> u32 {
    let yaw = unsafe {
        direction::travel_yaw(hit, || {
            let incoming = INCOMING.load(Relaxed).as_ref()?;
            // Match the defender's facing reference in GU 2F2BA0.
            (incoming.hit == hit && incoming.actor != 0)
                .then(|| ((incoming.actor + 5280) as *const u16).read())
        })
    };
    if let Some(yaw) = yaw {
        return u32::from(yaw);
    }
    original!(manager, hit, start, end)
}

unsafe extern "C" fn impact_position(actor: u32, out: *mut [f32; 3]) -> bool {
    unsafe {
        let Some(incoming) = INCOMING.load(Relaxed).as_ref() else {
            return false;
        };
        let hit = incoming.hit;
        if actor != incoming.actor || hit == 0 || ((hit + 176) as *const u32).read() != actor {
            return false;
        }
        out.write(((hit + 32) as *const [f32; 3]).read_unaligned());
        true
    }
}

pub(super) fn pending(actor: u32) -> bool {
    BLOCKS.with(actor, |block| block.is_some())
}

pub(super) fn permits_private_recoil(actor: u32) -> bool {
    IN_PLACE_SETTLING_ACTOR.load(Relaxed) == actor
        || (SETTLING_ACTOR.load(Relaxed) == actor && pending(actor))
}

unsafe fn recoil_slot(actor: u32) -> Option<u16> {
    match unsafe { action::current(actor) } {
        (GROUP, slot @ (3 | 4 | 5 | 8)) => Some(slot),
        _ => None,
    }
}

pub(super) fn clear(actor: u32) {
    BLOCKS.remove(actor);
}

unsafe fn has_guard_up(actor: u32) -> bool {
    unsafe {
        if *((actor + 5068) as *const u8) & 8 != 0 {
            let has: unsafe extern "C" fn(u32, u32) -> u32 =
                core::mem::transmute(forge::mem::text_addr() + 0x2864e0);
            has(actor, 18) != 0
        } else {
            hunter::has_skill(actor, 171) || hunter::has_skill(actor, 317)
        }
    }
}

// Preserve GU 2F2BA0's hit exclusions and Guard Up requirement when a
// registered style supplies its own guard cone.
unsafe fn guardable(actor: u32, angle: u16, half_angle: u16) -> bool {
    unsafe {
        let flags = *((actor + 12820) as *const u16);
        let kind = *((actor + 12822) as *const u8);
        if *((actor + 12828) as *const i16) < 0
            || flags & 0x100 != 0
            || matches!(kind, 0x19..=0x1d | 0x3a | 0x43 | 0x44 | 0x46)
        {
            return false;
        }
        if flags & 0x20 != 0 && !has_guard_up(actor) {
            return false;
        }
        flags & 0x40 != 0 || angle_from_front(actor, angle) <= half_angle
    }
}

unsafe fn angle_from_front(actor: u32, angle: u16) -> u16 {
    let facing = unsafe { ((actor + 5280) as *const u16).read() };
    (facing.wrapping_sub(angle) as i16).unsigned_abs()
}

unsafe fn guard_below_stamina_limit(actor: u32) -> bool {
    // 2F2BA0 checks 2A5CBC's stamina threshold before the guard flag at 282F58.
    unsafe {
        *((actor + 9488) as *const u32) & GUARD_ACTIVE != 0
            && *((actor + 5088) as *const f32) < MIN_GUARD_STAMINA
    }
}

#[forge::hook(offset = 0x2f2ba0)]
unsafe fn block(actor: u32, angle: u32) -> u32 {
    let accepted = original!(actor, angle);
    unsafe {
        let (group, slot) = action::current(actor);
        let custom = action::custom(group, slot);
        if !custom && group != GROUP {
            return accepted;
        }
        let Some(entry) = controlled_entry(actor) else {
            return accepted;
        };
        if recoil_slot(actor).is_none() {
            // A later collision probe can reject before the policy runs.
            // Only the current probe may authorize a new precise recoil.
            clear(actor);
        }
        if custom && let Some(rule) = in_place(entry, actor) {
            return u32::from(guardable(actor, angle as u16, rule.half_angle));
        }
        if let Some(stance) = entry.stance()
            && matches!((group, slot), (GROUP, 0 | 1 | 9))
        {
            return u32::from(
                *((actor + 9488) as *const u32) & GUARD_ACTIVE != 0
                    && *((actor + 5088) as *const f32) >= MIN_GUARD_STAMINA
                    && guardable(actor, angle as u16, stance.half_angle),
            );
        }
        let Some(policy) = entry.style.guard else {
            return accepted;
        };
        let half_angle = entry.rules().map_or(0, |rules| rules.guard_half_angle);
        if accepted == 0 {
            if half_angle == 0
                || (!custom && !guard_below_stamina_limit(actor))
                || !guardable(actor, angle as u16, half_angle)
            {
                return 0;
            }
        }
        let mut result = GuardResult::default();
        match policy(actor, &mut result) {
            Decision::Native => accepted,
            Decision::Reject => 0,
            Decision::InPlace => u32::from(
                half_angle != 0 && (accepted == 0 || guardable(actor, angle as u16, half_angle)),
            ),
            Decision::Precise => {
                BLOCKS.with(actor, |block| {
                    *block = Some(Block {
                        invulnerability: result.invulnerability,
                        recoil: result.recoil,
                        sharpness_power: result.sharpness_power,
                    })
                });
                accepted.max(1)
            }
        }
    }
}

#[forge::hook(offset = 0x2f0670)]
unsafe fn settle(actor: u32, kind: u32, damage: *mut i32, special: *mut u8) -> u32 {
    unsafe {
        let (group, slot) = action::current(actor);
        let custom = action::custom(group, slot);
        if (!custom && group != GROUP) || !mhgu_sdk::weapon::style::input::commands_enabled(actor) {
            return original!(actor, kind, damage, special);
        }
        let Some(entry) = controlled_entry(actor) else {
            return original!(actor, kind, damage, special);
        };
        clear(actor);
        if custom && let Some(rule) = in_place(entry, actor) {
            let angle = ((actor + 12824) as *const u16).read();
            if !guardable(actor, angle, rule.half_angle) {
                return 0;
            }
            let power: unsafe extern "C" fn(u32) -> u32 =
                core::mem::transmute(forge::mem::text_addr() + 0x2f4a2c);
            let power = power(actor);
            let previous = IN_PLACE_SETTLING_ACTOR.swap(actor, Relaxed);
            let chip = (rule.settle)(actor, angle_from_front(actor, angle), power, damage.read());
            IN_PLACE_SETTLING_ACTOR.store(previous, Relaxed);
            damage.write(chip);
            special.write(0);
            return 1;
        }
        if let Some(policy) = entry.style.guard
            && let Some(rules) = entry.rules().filter(|rules| rules.guard_half_angle != 0)
            && (custom || *((actor + 9488) as *const u32) & GUARD_ACTIVE != 0)
            && guardable(
                actor,
                ((actor + 12824) as *const u16).read(),
                rules.guard_half_angle,
            )
        {
            let mut result = GuardResult::default();
            if matches!(policy(actor, &mut result), Decision::InPlace) {
                // GU has selected this hit for settlement. Returning the native
                // guarded result keeps the current move and skips damage/recoil.
                damage.write(0);
                special.write(0);
                movement::grant_evade_invulnerability(actor, result.invulnerability);
                movement::grant_body_push_ignore(actor, result.invulnerability);
                if let Some(on_block) = result.on_block {
                    on_block(actor);
                }
                return 1;
            }
        }
        // Native settlement rechecks the incoming hit before it can request
        // recoil. A collision probe alone must not release the private action.
        let previous = SETTLING_ACTOR.swap(actor, Relaxed);
        let result = original!(actor, kind, damage, special);
        SETTLING_ACTOR.store(previous, Relaxed);
        result
    }
}

#[forge::hook(offset = 0x2f4b20)]
unsafe fn reaction(actor: u32, recoil: u32, impact: u32, damage: *mut i32) -> u32 {
    let recoil = BLOCKS
        .with(actor, |b| b.map(|v| v.recoil))
        .unwrap_or(recoil);
    original!(actor, recoil, impact, damage)
}

#[forge::hook(offset = 0x2ad288)]
unsafe fn sharpness(actor: u32, amount: i32, fixed: u32) -> u32 {
    unsafe {
        if amount < 0
            && SHARPNESS_ENABLED.load(Acquire)
            && let Some(entry) = controlled_entry(actor)
        {
            let policy = entry.sharpness_policy.load(Acquire);
            if !policy.is_null() && core::mem::transmute::<_, guard::SharpnessPolicy>(policy)(actor)
            {
                return 0;
            }
        }
        if amount < 0
            && fixed == 0
            && let Some(threshold) = BLOCKS.with(actor, |b| b.map(|v| v.sharpness_power))
        {
            if threshold == GuardResult::NO_SHARPNESS_COST {
                return 0;
            }
            if ((actor + 12820) as *const u16).read() & 0x20 == 0 {
                let power: unsafe extern "C" fn(u32) -> u32 =
                    core::mem::transmute(forge::mem::text_addr() + 0x2f4a2c);
                if power(actor) < threshold {
                    return 0;
                }
            }
        }
    }
    original!(actor, amount, fixed)
}

pub(super) unsafe fn after_change(actor: u32, group: u32, slot: u32) {
    let Some(invulnerability) = BLOCKS.with(actor, |b| b.map(|v| v.invulnerability)) else {
        return;
    };
    unsafe {
        if group == u32::from(GROUP) && recoil_slot(actor).map(u32::from) == Some(slot) {
            movement::grant_evade_invulnerability(actor, invulnerability);
            movement::grant_body_push_ignore(actor, invulnerability);
        } else {
            clear(actor);
        }
    }
}

pub(super) unsafe extern "C" fn take(actor: u32) -> u32 {
    unsafe { take_result(actor, true) }
}

unsafe extern "C" fn take_for_followup(actor: u32) -> u32 {
    unsafe { take_result(actor, false) }
}

unsafe fn take_result(actor: u32, play_recoil: bool) -> u32 {
    unsafe {
        if !pending(actor) || recoil_slot(actor).is_none() {
            return 0;
        }
        clear(actor);
        let monster = guard::is_monster_contact(actor);
        // Finish native recoil setup before the style starts its follow-up.
        if play_recoil {
            let recoil: unsafe extern "C" fn(u32) -> u32 =
                core::mem::transmute(forge::mem::text_addr() + 0x2c4eec);
            recoil(actor);
        }
        if monster { 2 } else { 1 }
    }
}

pub(super) fn install(base: u32) {
    static FOLLOWUP: guard::FollowupService = guard::FollowupService(take_for_followup);
    unsafe { guard::publish_followup(&FOLLOWUP) };
    unsafe { guard::publish_private_guard_entry(&PRIVATE_ENTRY) };
    unsafe { guard::publish_stance(&STANCE) };
    unsafe { guard::publish_in_place(&IN_PLACE) };
    unsafe { guard::publish_sharpness(&SHARPNESS) };
    if unsafe { guard::publish_impact(&IMPACT) } {
        forge::install_hook!(base, hunter_collision);
    }
    unsafe {
        direction::set_activation(|| {
            forge::install_hook!(forge::mem::text_addr(), attack_direction)
        })
    };
    forge::install_hook!(base, block);
    forge::install_hook!(base, settle);
    forge::install_hook!(base, reaction);
    forge::install_hook!(base, sharpness);
}
