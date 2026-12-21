//! CommonLarge opt-ins. Patch only the registered species' private table.
//! The retail vtable and the MonsterRegistryV1 layout remain untouched.
use super::{DEFINITIONS, MonsterKind};
use crate::gu::{gu, read, set};
use core::sync::atomic::{AtomicBool, Ordering};
use mhgu_sdk::{
    monster::{
        behavior::{self, BehaviorExt, Completion},
        context::MonsterContext,
        hit::{CombatHooks, Reaction},
    },
    service::on_game_thread,
};

#[derive(Default)]
pub(super) struct Callbacks {
    combat: Option<&'static CombatHooks>,
    behavior: Option<&'static BehaviorExt>,
}

static HAS_REACTIONS: AtomicBool = AtomicBool::new(false);
static AILMENTS: AtomicBool = AtomicBool::new(false);
static LOOK: AtomicBool = AtomicBool::new(false);
static MAP: AtomicBool = AtomicBool::new(false);

// Each group owns disjoint slots of the species' private actor table.
// Keep callback pointers on the registered definition and drop the lock
// before installing detours or invoking plugin code.
fn bind<T: 'static>(
    kind: MonsterKind,
    callbacks: &'static T,
    field: fn(&mut Callbacks) -> &mut Option<&'static T>,
    slots: &[(usize, u32, bool, *const ())],
) -> bool {
    if !on_game_thread() {
        return false;
    }
    let base = forge::mem::text_addr();
    DEFINITIONS.with(|defs| {
        let Some(def) = defs.get_mut(&kind) else {
            return false;
        };
        if def.data.base_template.is_some() {
            return false;
        }
        let target = field(&mut def.callbacks);
        if let Some(previous) = *target {
            return core::ptr::eq(previous, callbacks);
        }
        let table = def.actor.actor_table();
        if slots.iter().any(|&(slot, original, enabled, _)| {
            enabled && unsafe { *table.add(slot) } != base + original
        }) {
            return false;
        }
        *target = Some(callbacks);
        for &(slot, _, enabled, method) in slots {
            if enabled {
                unsafe { *table.add(slot) = method as u32 }
            }
        }
        true
    })
}

pub(crate) extern "C" fn register_combat(
    kind: MonsterKind,
    callbacks: &'static CombatHooks,
) -> bool {
    let slots = [
        (38, 0xafbbc, callbacks.shared_hit, landed as *const ()),
        (
            140,
            0x6bf54,
            callbacks.allow_secondary.is_some(),
            secondary as *const (),
        ),
        (
            143,
            0x6bf6c,
            callbacks.break_flinch.is_some(),
            flinch as *const (),
        ),
        (
            175,
            0x6c034,
            callbacks.allow_death.is_some(),
            allow_death as *const (),
        ),
        (209, 0x6c18c, callbacks.shared_hit, candidate as *const ()),
        (
            240,
            0xc0908,
            callbacks.painted.is_some(),
            painted as *const (),
        ),
    ];
    if !bind(kind, callbacks, |c| &mut c.combat, &slots) {
        return false;
    }
    let base = forge::mem::text_addr();
    if callbacks.reaction.is_some() {
        HAS_REACTIONS.store(true, Ordering::Release);
    }
    if callbacks.before_ailments.is_some() && !AILMENTS.swap(true, Ordering::AcqRel) {
        forge::install_hook!(base, accumulate);
    }
    true
}

pub(crate) extern "C" fn register_behavior(
    kind: MonsterKind,
    callbacks: &'static BehaviorExt,
) -> bool {
    let slots = [(
        247,
        0x75224,
        callbacks.complete.is_some(),
        complete as *const (),
    )];
    if !bind(kind, callbacks, |c| &mut c.behavior, &slots) {
        return false;
    }
    let base = forge::mem::text_addr();
    if callbacks.before_look.is_some() && !LOOK.swap(true, Ordering::AcqRel) {
        forge::install_hook!(base, look);
    }
    if callbacks.map_joint.is_some() && !MAP.swap(true, Ordering::AcqRel) {
        forge::install_hook!(base, map_position);
    }
    true
}

unsafe fn lookup<'a, T: 'static>(
    actor: u32,
    select: fn(&Callbacks) -> Option<&'static T>,
) -> Option<(MonsterContext<'a>, &'static T)> {
    if !on_game_thread() {
        return None;
    }
    let ctx = unsafe { MonsterContext::from_raw(actor) }?;
    let handlers = DEFINITIONS.with(|defs| select(&defs.get(&ctx.kind())?.callbacks))?;
    Some((ctx, handlers))
}

unsafe extern "C" fn landed(actor: u32, hit: u32, attacker: u32, kind: u32) -> u32 {
    let result = unsafe { gu!(0xafbbc, actor, hit, attacker, kind) };
    if hit != 0 && unsafe { lookup(actor, |c| c.combat) }.is_some_and(|(_, h)| h.shared_hit) {
        unsafe { set(hit, 181, read::<u8>(hit, 181) | 0x20) }
    }
    result
}
unsafe extern "C" fn candidate(actor: u32, hit: u32) -> u32 {
    if hit != 0 && unsafe { lookup(actor, |c| c.combat) }.is_some_and(|(_, h)| h.shared_hit) {
        unsafe { gu!(0x106f964, actor, hit) }
    } else {
        unsafe { gu!(0x6c18c, actor, hit) }
    }
}
unsafe extern "C" fn secondary(actor: u32, part: u32) -> u32 {
    if let Some((ctx, h)) = unsafe { lookup(actor, |c| c.combat) }
        && let Some(f) = h.allow_secondary
    {
        return u32::from(f(&ctx, part as u8));
    }
    unsafe { gu!(0x6bf54, actor, part) }
}
unsafe extern "C" fn flinch(actor: u32, part: u32) -> u32 {
    if let Some((ctx, h)) = unsafe { lookup(actor, |c| c.combat) }
        && let Some(f) = h.break_flinch
    {
        return u32::from(f(&ctx, part as u8));
    }
    unsafe { gu!(0x6bf6c, actor, part) }
}
unsafe extern "C" fn allow_death(actor: u32) -> u32 {
    if let Some((ctx, h)) = unsafe { lookup(actor, |c| c.combat) }
        && let Some(f) = h.allow_death
    {
        return u32::from(f(&ctx));
    }
    unsafe { gu!(0x6c034, actor) }
}
unsafe extern "C" fn painted(actor: u32) -> u32 {
    let result = unsafe { gu!(0xc0908, actor) };
    if let Some((mut ctx, h)) = unsafe { lookup(actor, |c| c.combat) }
        && let Some(f) = h.painted
        && unsafe { read::<u8>(actor, 5609) } & 4 == 0
    {
        f(&mut ctx);
    }
    result
}
unsafe extern "C" fn complete(actor: u32) -> u32 {
    if let Some((ctx, h)) = unsafe { lookup(actor, |c| c.behavior) }
        && let Some(f) = h.complete
        && ctx.locally_owned()
        && ctx.current_action().group != 11
        && let Completion::Resume(action) = f(&ctx)
    {
        unsafe {
            gu!(0xbc8b0, actor, 0);
            gu!(
                0x76154,
                actor,
                u32::from(action.group),
                u32::from(action.slot),
                2,
                0
            );
            // 76154 returns an angle. Only the committed actor state can
            // distinguish acceptance (including re-entry) from a veto.
            let status = read::<u32>(actor, 5160);
            if ctx.current_action() != action || read::<u8>(status, 417) != 0 {
                return behavior::RETRY;
            }
            return gu!(0x82510, actor, 0);
        }
    }
    unsafe { gu!(0x75224, actor) }
}

#[forge::hook(offset = 0x9a34c)]
unsafe fn accumulate(actor: u32) -> u32 {
    if let Some((mut ctx, h)) = unsafe { lookup(actor, |c| c.combat) }
        && let Some(f) = h.before_ailments
        && ctx.locally_owned()
    {
        f(&mut ctx);
    }
    original!(actor)
}

pub(crate) unsafe fn prepare_reaction(actor: u32) {
    if !HAS_REACTIONS.load(Ordering::Acquire) {
        return;
    }
    if let Some((mut ctx, h)) = unsafe { lookup(actor, |c| c.combat) }
        && let Some(f) = h.reaction
        && ctx.locally_owned()
    {
        let s = unsafe { read::<u32>(actor, 5160) };
        let current = unsafe {
            Reaction {
                kind: read(s, 942),
                part: read(s, 946),
                secondary: read(s, 947),
            }
        };
        let next = f(&mut ctx, current);
        if next != current {
            unsafe {
                set(s, 942, next.kind);
                set(s, 946, next.part);
                set(s, 947, next.secondary);
            }
        }
    }
}

// A5198 resets the look parameters earlier in ADB3C. A post-update
// callback is too late for A79F8 to apply them.
#[forge::hook(offset = 0xa79f8)]
unsafe fn look(actor: u32) -> u32 {
    if let Some((mut ctx, h)) = unsafe { lookup(actor, |c| c.behavior) }
        && let Some(f) = h.before_look
    {
        f(&mut ctx);
    }
    original!(actor)
}

// The two C09C8 callers are the painted and unpainted area-map draws.
#[forge::hook(offset = 0xc09c8)]
unsafe fn map_position(out: u32, actor: u32) -> u32 {
    let result = original!(out, actor);
    if let Some((ctx, h)) = unsafe { lookup(actor, |c| c.behavior) }
        && let Some(joint) = h.map_joint
        && let Some(pos) = ctx.character().joint_position(joint(&ctx))
    {
        unsafe { set(out, 0, pos) };
    }
    result
}
