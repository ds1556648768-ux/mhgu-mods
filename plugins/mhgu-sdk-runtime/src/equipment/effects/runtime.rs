//! Visual callbacks and GU part lifetime. Equipment and bindings belong to the manager.
use crate::{
    equipment::manager::{self, EFFECTS, Instance, Loadout},
    gu::gu,
    weapon::model,
};
use alloc::{collections::BTreeMap, ffi::CString, vec::Vec};
use core::{
    ffi::CStr,
    sync::atomic::{AtomicBool, Ordering},
};
use mhgu_sdk::{
    armor::ArmorPart,
    equipment::{
        EquipmentTarget, InstanceHandle,
        effects::{EffectTemplate, PartUpdateContext, StateProviderFn, native_state},
    },
    service::on_game_thread,
    sync::Shared,
};

type Effect = &'static Instance<EffectTemplate>;

struct EffectState {
    arc_instances: Vec<Effect>,
    release_callbacks: Vec<(unsafe extern "C" fn(InstanceHandle, u32), InstanceHandle)>,
    attached_parts: BTreeMap<(u32, u32), Vec<Effect>>,
    part_states: BTreeMap<(u32, u32), u64>,
}

static STATE: Shared<EffectState> = Shared::new(EffectState {
    arc_instances: Vec::new(),
    release_callbacks: Vec::new(),
    attached_parts: BTreeMap::new(),
    part_states: BTreeMap::new(),
});

static HAS_PART_HOOKS: AtomicBool = AtomicBool::new(false);
static HAS_ARC_HOOKS: AtomicBool = AtomicBool::new(false);

unsafe fn read<T: Copy>(addr: u32) -> T {
    unsafe { (addr as *const T).read_unaligned() }
}

fn ensure_part_hooks_installed() {
    if !HAS_PART_HOOKS.swap(true, Ordering::AcqRel) {
        let base = forge::mem::text_addr();
        model::install_gimmick_update(base);
        forge::install_hook!(base, armor_part_update);
        forge::install_hook!(base, part_bind);
        forge::install_hook!(base, part_exit);
    }
}

fn ensure_arc_hooks_installed() {
    if !HAS_ARC_HOOKS.swap(true, Ordering::AcqRel) {
        crate::stage::install_arc_path_hook();
    }
}

pub(in crate::equipment) fn activate(inst: Effect) {
    let needs_part_hooks = inst.descriptor.on_attach.is_some()
        || inst.descriptor.on_part_update.is_some()
        || inst.descriptor.on_detach.is_some();
    let needs_arc_hook = inst.descriptor.resolve_arc.is_some();

    STATE.with(|s| {
        if needs_arc_hook {
            s.arc_instances.push(inst);
        }
        if let Some(cb) = inst.descriptor.on_particle_release {
            s.release_callbacks.push((cb, inst.handle));
        }
    });
    if needs_part_hooks {
        ensure_part_hooks_installed();
    }
    if needs_arc_hook {
        ensure_arc_hooks_installed();
    }
}

pub(crate) unsafe fn on_quest_preload(actor: u32) {
    if !EFFECTS.active() || actor == 0 {
        return;
    }
    let keys = unsafe { manager::actor_keys(actor, Loadout::Displayed) };
    for inst in EFFECTS.instances(keys) {
        if let Some(cb) = inst.descriptor.on_preload {
            unsafe { cb(inst.handle, actor) };
        }
    }
}

pub(crate) fn on_particle_release(unit: u32) {
    if unit == 0 || !EFFECTS.active() {
        return;
    }
    let callbacks = STATE.with(|s| s.release_callbacks.clone());
    for (cb, handle) in callbacks {
        unsafe { cb(handle, unit) };
    }
}

fn detach(actor: u32, part: u32, old: Vec<Effect>) {
    for inst in old {
        if let Some(cb) = inst.descriptor.on_detach {
            unsafe { cb(inst.handle, actor, part) };
        }
    }
}

fn detach_part_pair(actor: u32, part: u32) {
    let old = STATE.with(|s| {
        s.part_states.remove(&(actor, part));
        s.attached_parts.remove(&(actor, part))
    });
    if let Some(old) = old {
        detach(actor, part, old);
    }
}

fn detach_by_part(part: u32) {
    let actors = STATE.with(|s| {
        s.attached_parts
            .keys()
            .filter_map(|&(a, p)| (p == part).then_some(a))
            .collect::<Vec<_>>()
    });
    for actor in actors {
        detach_part_pair(actor, part);
    }
}

fn sync_attached_and_run_attach(actor: u32, part: u32, part_slot: u8, matched: &[Effect]) {
    let key = (actor, part);
    let old = STATE.with(|s| {
        let current = s.attached_parts.get(&key).map_or(&[][..], Vec::as_slice);
        if current.len() == matched.len()
            && current
                .iter()
                .zip(matched)
                .all(|(&a, &b)| core::ptr::eq(a, b))
        {
            return None;
        }
        s.part_states.remove(&key);
        let old = if matched.is_empty() {
            s.attached_parts.remove(&key)
        } else {
            s.attached_parts.insert(key, matched.to_vec())
        };
        Some(old.unwrap_or_default())
    });
    let Some(old) = old else { return };
    detach(actor, part, old);
    for inst in matched {
        if let Some(cb) = inst.descriptor.on_attach {
            unsafe { cb(inst.handle, actor, part, inst.target, part_slot) };
        }
    }
}

unsafe fn sample_actor_state(actor: u32) -> (u8, bool, u32, bool) {
    if actor == 0 {
        return (0, false, 0, false);
    }
    let role: u8 = unsafe { read(actor + 5064) };
    let vtable: u32 = unsafe { read(actor) };
    let is_quest = if vtable != 0 && unsafe { read::<u32>(vtable + 20) } != 0 {
        unsafe { mhgu_sdk::hunter::is_quest(actor) }
    } else {
        false
    };
    let motion_id = if vtable != 0 && unsafe { read::<u32>(vtable + 192) } != 0 {
        unsafe { gu!(0x53a058, actor) }
    } else {
        u32::from(unsafe { read::<u16>(actor + 1204) })
    };
    let drawn = if vtable != 0 && unsafe { read::<u32>(vtable + 376) } != 0 {
        let query: unsafe extern "C" fn(u32) -> u32 =
            unsafe { core::mem::transmute(read::<u32>(vtable + 376)) };
        unsafe { query(actor) == 1 }
    } else {
        false
    };
    (role, is_quest, motion_id, drawn)
}

fn synthesize_native_states(role: u8, is_quest: bool, drawn: bool) -> u64 {
    let mut bits = 0u64;
    bits |= 1u64
        << if drawn {
            native_state::DRAWN
        } else {
            native_state::SHEATHED
        };
    if role == 3 {
        bits |= 1u64 << native_state::PREVIEW;
    } else if !is_quest {
        bits |= 1u64 << native_state::LOBBY;
    }
    bits
}

fn dispatch_part_update(
    actor: u32,
    part: u32,
    part_slot: u8,
    target: EquipmentTarget,
    provider: Option<StateProviderFn>,
    native_states_override: Option<(u64, u64)>,
) {
    let matched = EFFECTS.for_target(target);
    sync_attached_and_run_attach(actor, part, part_slot, &matched);
    if matched.is_empty() {
        return;
    }

    let (role, is_quest, motion_id, drawn) = unsafe { sample_actor_state(actor) };
    let delta_frames = unsafe { f32::from_bits(read::<u32>(part + 28)) }.max(0.0);
    // Some GU controllers only report the lobby/preview channel. Preserve
    // native bits and keep a consistent previous pose for edge triggers.
    let synthesized = synthesize_native_states(role, is_quest, drawn);
    let native_states = match native_states_override {
        Some((bits, _)) if bits & 3 == 0 => bits | (synthesized & 3),
        Some((bits, _)) => bits,
        None => synthesized,
    };
    let last = STATE.with(|s| {
        s.part_states
            .insert((actor, part), native_states)
            .unwrap_or(0)
    });
    let prev_states = match native_states_override {
        Some((_, prev)) if prev & 3 == 0 => prev | (last & 3),
        Some((_, prev)) => prev,
        None => last,
    };
    let custom_states = provider.map_or(0, |sample| sample(actor));

    for inst in matched {
        if let Some(cb) = inst.descriptor.on_part_update {
            let ctx = PartUpdateContext {
                actor,
                part,
                target: inst.target,
                part_slot,
                role,
                drawn,
                is_quest,
                native_states,
                prev_states,
                motion_id,
                delta_frames,
                custom_states,
            };
            unsafe { cb(inst.handle, &ctx) };
        }
    }
}

pub(crate) unsafe fn on_part_rebound(actor: u32, part: u32, part_slot: u8) {
    if !HAS_PART_HOOKS.load(Ordering::Acquire) || !on_game_thread() || actor == 0 || part == 0 {
        return;
    }
    detach_part_pair(actor, part);
    if let Some((target, _)) = unsafe { manager::displayed_weapon(actor) } {
        let matched = EFFECTS.for_target(target);
        sync_attached_and_run_attach(actor, part, part_slot, &matched);
    }
}

pub(crate) unsafe fn on_weapon_part_update(part: u32, actor: u32, channels: Option<(u64, u64)>) {
    if !HAS_PART_HOOKS.load(Ordering::Acquire)
        || !on_game_thread()
        || actor == 0
        || part == 0
        || unsafe { read::<u32>(part + 48) } != actor
    {
        return;
    }
    let Some((target, class)) = (unsafe { manager::displayed_weapon(actor) }) else {
        detach_part_pair(actor, part);
        return;
    };
    let slot = u8::from(unsafe { read::<u32>(actor + 9124) } == part);
    dispatch_part_update(
        actor,
        part,
        slot,
        target,
        model::state_provider(class),
        channels,
    );
}

#[forge::hook(offset = 0x303790)]
unsafe fn armor_part_update(part: u32) -> u32 {
    let result = original!(part);
    if !on_game_thread() || part == 0 {
        return result;
    }
    let actor = unsafe { read::<u32>(part + 48) };
    if actor == 0 || (unsafe { read::<u8>(actor + 5068) } & 8) != 0 {
        return result;
    }
    let model_slot = unsafe { read::<u32>(part + 4980) };
    if model_slot > 4 || unsafe { read::<u32>(actor + 9092 + 4 * model_slot) } != part {
        return result;
    }
    let Some(armor_part) = ArmorPart::from_model_slot(model_slot as u8) else {
        return result;
    };
    if let Some(target) = unsafe { manager::displayed_armor(actor, armor_part) } {
        dispatch_part_update(actor, part, armor_part as u8, target, None, None);
    } else {
        detach_part_pair(actor, part);
    }
    result
}

#[forge::hook(offset = 0x289670)]
unsafe fn part_bind(actor: u32, slot: u32, part: u32) -> u32 {
    let guard = HAS_PART_HOOKS.load(Ordering::Acquire) && on_game_thread();
    if guard && actor != 0 && part != 0 {
        detach_part_pair(actor, part);
        if slot == 7 {
            let other = unsafe { read::<u32>(actor + 9124) };
            if other != 0 {
                detach_part_pair(actor, other);
            }
        }
    }
    let result = original!(actor, slot, part);
    if !guard || actor == 0 || part == 0 {
        return result;
    }
    if unsafe { read::<i32>(part + 4992) } < 0 || (unsafe { read::<u8>(actor + 5068) } & 8) != 0 {
        return result;
    }
    if slot <= 4 {
        if let Some(armor_part) = ArmorPart::from_model_slot(slot as u8)
            && let Some(target) = unsafe { manager::displayed_armor(actor, armor_part) }
        {
            sync_attached_and_run_attach(
                actor,
                part,
                armor_part as u8,
                &EFFECTS.for_target(target),
            );
        }
    } else if matches!(slot, 7 | 8)
        && let Some((target, _)) = unsafe { manager::displayed_weapon(actor) }
    {
        sync_attached_and_run_attach(actor, part, (slot - 7) as u8, &EFFECTS.for_target(target));
    }
    result
}

#[forge::hook(offset = 0x303c10)]
unsafe fn part_exit(part: u32) -> u32 {
    if HAS_PART_HOOKS.load(Ordering::Acquire) && on_game_thread() && part != 0 {
        detach_by_part(part);
    }
    original!(part)
}

pub(crate) unsafe fn resolve_arc_path(case_id: u32, arg4: u32, arg5: u32) -> Option<CString> {
    if !HAS_ARC_HOOKS.load(Ordering::Acquire) {
        return None;
    }
    if case_id == 38 && arg5 < 200 {
        return None;
    }
    let candidates = STATE.with(|s| {
        s.arc_instances
            .iter()
            .filter_map(|inst| inst.descriptor.resolve_arc.map(|cb| (cb, inst.handle)))
            .collect::<Vec<_>>()
    });
    for (cb, handle) in candidates {
        let ptr = unsafe { cb(handle, case_id, arg4, arg5) };
        if !ptr.is_null() {
            return Some(CString::from(unsafe { CStr::from_ptr(ptr) }));
        }
    }
    None
}
