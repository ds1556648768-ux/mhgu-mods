//! Combat and stat hooks. Take an instance snapshot before invoking any plugin.
use crate::{
    equipment::manager::{self, Instance, Loadout, TRAITS},
    gu::gu,
};
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use mhgu_sdk::equipment::traits::{
    ArtGaugeSource, TraitArtGaugeContext, TraitCritContext, TraitEvadeContext, TraitStatsContext,
    TraitTemplate, combat_fx,
};

type Trait = &'static Instance<TraitTemplate>;

static HAS_EVADE_HOOKS: AtomicBool = AtomicBool::new(false);
static HAS_ART_GAUGE_HOOKS: AtomicBool = AtomicBool::new(false);
static HAS_STATS_HOOKS: AtomicBool = AtomicBool::new(false);
static HAS_CHAOTIC_HOOKS: AtomicBool = AtomicBool::new(false);
static HAS_NAMED_HOOKS: AtomicBool = AtomicBool::new(false);
static HAS_CRIT_HOOKS: AtomicBool = AtomicBool::new(false);

static IN_HIT_ART_GAUGE_PLAYER: AtomicU32 = AtomicU32::new(0);
static SUPPRESS_TRAIT_NAMED_PLAYER: AtomicU32 = AtomicU32::new(0);
static IN_ART_GAUGE_DISPATCH: AtomicU32 = AtomicU32::new(0);

unsafe fn read<T: Copy>(addr: u32) -> T {
    unsafe { (addr as *const T).read_unaligned() }
}

unsafe fn write<T>(addr: u32, value: T) {
    unsafe { (addr as *mut T).write_unaligned(value) }
}

pub(in crate::equipment) fn activate(inst: Trait) {
    let needs_evade = inst.descriptor.on_evade.is_some();
    let needs_art = inst.descriptor.on_art_gauge.is_some();
    let needs_stats = inst.descriptor.on_stats.is_some();
    let needs_chaotic = inst.descriptor.query_chaotic_affinity.is_some();
    let needs_named = inst.descriptor.query_named.is_some();
    let needs_crit = inst.descriptor.on_crit_roll.is_some();

    if let Some(query) = inst.descriptor.query_chaotic_affinity
        && unsafe { query(inst.handle) } >= 0
    {
        manager::set_special_skill(inst.target, 3);
    }

    let base = forge::mem::text_addr();
    if needs_evade && !HAS_EVADE_HOOKS.swap(true, Ordering::AcqRel) {
        forge::install_hook!(base, on_evade_hook);
    }
    if needs_art && !HAS_ART_GAUGE_HOOKS.swap(true, Ordering::AcqRel) {
        forge::install_hook!(base, on_hit_art_gauge_hook);
        forge::install_hook!(base, on_add_art_gauge_hook);
        forge::install_hook!(base, on_alchemy_art_gauge_hook);
    }
    if needs_stats && !HAS_STATS_HOOKS.swap(true, Ordering::AcqRel) {
        forge::install_hook!(base, on_stats_hook);
    }
    if needs_chaotic {
        HAS_CHAOTIC_HOOKS.store(true, Ordering::Release);
        static CHAOTIC_INSTALLED: AtomicBool = AtomicBool::new(false);
        if !CHAOTIC_INSTALLED.swap(true, Ordering::AcqRel) {
            forge::install_hook!(base, query_chaotic_neg_hook);
        }
    }
    if needs_named && !HAS_NAMED_HOOKS.swap(true, Ordering::AcqRel) {
        forge::install_hook!(base, query_named_hook);
    }
    if needs_crit {
        HAS_CRIT_HOOKS.store(true, Ordering::Release);
    }
}

fn for_record(record: u32) -> Vec<Trait> {
    TRAITS.instances(unsafe { manager::record_keys(record) })
}

#[forge::hook(offset = 0x2DF9D0)]
unsafe fn on_evade_hook(player: u32, evade_type: u32) -> u32 {
    if !HAS_EVADE_HOOKS.load(Ordering::Acquire) || player == 0 {
        return original!(player, evade_type);
    }
    let keys = unsafe { manager::actor_keys(player, Loadout::Actual) };
    let cbs: Vec<_> = TRAITS
        .instances(keys)
        .into_iter()
        .filter_map(|inst| {
            inst.descriptor
                .on_evade
                .map(|cb| (cb, inst.handle, inst.target))
        })
        .collect();
    if cbs.is_empty() {
        return original!(player, evade_type);
    }

    if unsafe { gu!(0x27BCD0, player) } != 1 {
        return original!(player, evade_type);
    }
    let vt = unsafe { read::<u32>(player) };
    let drawn = if vt != 0 {
        let fn_ptr = unsafe { read::<u32>(vt + 376) };
        if fn_ptr != 0 {
            let get_drawn: unsafe extern "C" fn(u32) -> u32 =
                unsafe { core::mem::transmute(fn_ptr) };
            unsafe { get_drawn(player) == 1 }
        } else {
            false
        }
    } else {
        false
    };

    let effective_kind = unsafe { manager::effective_kind(player) };

    let mut ctx = TraitEvadeContext {
        player,
        target: cbs[0].2,
        weapon_kind: effective_kind,
        evade_type: evade_type as u8,
        drawn,
        has_bladescale_skill: unsafe {
            combat_fx::has_skill(player, 95) || combat_fx::has_skill(player, 297)
        },
        sharpness: unsafe { read::<i32>(player + 2525 * 4) },
        max_sharpness: unsafe { read::<i32>(player + 2526 * 4) },
        restore_sharpness: 0,
        reload_ammo: 0,
        bladescale_sound_id: 0,
        reload_sound_mode: 0,
        handled_native: false,
    };

    for (cb, handle, target) in cbs {
        ctx.target = target;
        unsafe { cb(handle, &mut ctx) };
    }

    if ctx.restore_sharpness > 0 {
        unsafe { combat_fx::restore_sharpness(player, ctx.restore_sharpness) };
        if ctx.bladescale_sound_id != 0 {
            unsafe { combat_fx::play_bladescale_se(player, ctx.bladescale_sound_id) };
        }
    }
    if ctx.reload_ammo > 0 {
        let reloaded = unsafe { combat_fx::reload_bowgun_ammo(player, ctx.reload_ammo as u32) };
        if reloaded && ctx.reload_sound_mode != 0 {
            unsafe { combat_fx::play_reload_feedback(player, ctx.reload_sound_mode) };
        }
    }

    if ctx.handled_native {
        0
    } else {
        original!(player, evade_type)
    }
}

fn dispatch_art_gauge(
    player: u32,
    source: ArtGaugeSource,
    alchemy_kind: u8,
    base_amount: i32,
) -> i32 {
    if !HAS_ART_GAUGE_HOOKS.load(Ordering::Acquire)
        || player == 0
        || IN_ART_GAUGE_DISPATCH.load(Ordering::Acquire) == player
    {
        return base_amount;
    }
    let keys = unsafe { manager::actor_keys(player, Loadout::Actual) };
    let cbs: Vec<_> = TRAITS
        .instances(keys)
        .into_iter()
        .filter_map(|inst| {
            inst.descriptor
                .on_art_gauge
                .map(|cb| (cb, inst.handle, inst.target))
        })
        .collect();
    if cbs.is_empty() {
        return base_amount;
    }

    let mut ctx = TraitArtGaugeContext {
        player,
        target: cbs[0].2,
        source: source as u8,
        alchemy_kind,
        _pad: [0; 2],
        base_amount,
        multiplier: 1.0,
        flat_bonus: 0,
    };
    let prev = IN_ART_GAUGE_DISPATCH.swap(player, Ordering::AcqRel);
    for (cb, handle, target) in cbs {
        ctx.target = target;
        unsafe { cb(handle, &mut ctx) };
    }
    IN_ART_GAUGE_DISPATCH.store(prev, Ordering::Release);

    (((base_amount as f32) * ctx.multiplier) as i32)
        .saturating_add(ctx.flat_bonus)
        .max(0)
}

#[forge::hook(offset = 0x1722C0)]
unsafe fn on_hit_art_gauge_hook(a1: u32, a2: u32, a3: u32, a4: u32, player: u32) -> u32 {
    if !HAS_ART_GAUGE_HOOKS.load(Ordering::Acquire) || player == 0 {
        return original!(a1, a2, a3, a4, player);
    }
    let prev_hit = IN_HIT_ART_GAUGE_PLAYER.swap(player, Ordering::AcqRel);
    let prev_sup = SUPPRESS_TRAIT_NAMED_PLAYER.swap(player, Ordering::AcqRel);
    let ret = original!(a1, a2, a3, a4, player);
    IN_HIT_ART_GAUGE_PLAYER.store(prev_hit, Ordering::Release);
    SUPPRESS_TRAIT_NAMED_PLAYER.store(prev_sup, Ordering::Release);
    ret
}

#[forge::hook(offset = 0x2A2720)]
unsafe fn on_add_art_gauge_hook(player: u32, amount: i32) -> u32 {
    let source = if IN_HIT_ART_GAUGE_PLAYER.load(Ordering::Acquire) == player && player != 0 {
        ArtGaugeSource::Hit
    } else {
        ArtGaugeSource::Other
    };
    let scaled = dispatch_art_gauge(player, source, 0, amount);
    original!(player, scaled)
}

#[forge::hook(offset = 0x11E3690)]
unsafe fn on_alchemy_art_gauge_hook(player: u32, amount: i32, kind: u32) -> u32 {
    if !HAS_ART_GAUGE_HOOKS.load(Ordering::Acquire) || player == 0 || kind >= 6 {
        return original!(player, amount, kind);
    }
    let prev_sup = SUPPRESS_TRAIT_NAMED_PLAYER.swap(player, Ordering::AcqRel);
    let scaled = dispatch_art_gauge(player, ArtGaugeSource::Alchemy, kind as u8, amount);
    let ret = original!(player, scaled, kind);
    SUPPRESS_TRAIT_NAMED_PLAYER.store(prev_sup, Ordering::Release);
    ret
}

#[forge::hook(offset = 0xDBB98)]
unsafe fn query_named_hook(record: u32) -> u32 {
    if HAS_NAMED_HOOKS.load(Ordering::Acquire) && record != 0 {
        let sup_player = SUPPRESS_TRAIT_NAMED_PLAYER.load(Ordering::Acquire);
        let suppressed = sup_player != 0
            && unsafe { read::<u32>(sup_player + 5060) }.checked_add(24) == Some(record);
        if !suppressed {
            let active = for_record(record).iter().any(|inst| {
                inst.descriptor
                    .query_named
                    .is_some_and(|cb| unsafe { cb(inst.handle) })
            });
            if active {
                return 1;
            }
        }
    }
    original!(record)
}

#[forge::hook(offset = 0xDE21C)]
unsafe fn query_chaotic_neg_hook(record: u32) -> u32 {
    if HAS_CHAOTIC_HOOKS.load(Ordering::Acquire) && record != 0 {
        for inst in for_record(record) {
            if let Some(cb) = inst.descriptor.query_chaotic_affinity {
                let value = unsafe { cb(inst.handle) };
                if value > 0 {
                    return value as u32;
                }
            }
        }
    }
    original!(record)
}

pub(crate) fn has_chaotic_affinity(record: u32) -> bool {
    HAS_CHAOTIC_HOOKS.load(Ordering::Acquire)
        && record != 0
        && for_record(record).iter().any(|inst| {
            inst.descriptor
                .query_chaotic_affinity
                .is_some_and(|cb| unsafe { cb(inst.handle) } >= 0)
        })
}

pub(crate) unsafe fn on_crit_roll(
    actor: u32,
    monster: u32,
    hit_data: u32,
    part_data: u32,
    affinity_ptr: *mut f32,
    out_ret: &mut u32,
) {
    if !HAS_CRIT_HOOKS.load(Ordering::Acquire)
        || actor == 0
        || hit_data == 0
        || affinity_ptr.is_null()
    {
        return;
    }
    let keys = unsafe { manager::actor_keys(actor, Loadout::Actual) };
    let cbs: Vec<_> = TRAITS
        .instances(keys)
        .into_iter()
        .filter_map(|inst| {
            inst.descriptor
                .on_crit_roll
                .map(|cb| (cb, inst.handle, inst.target))
        })
        .collect();
    if cbs.is_empty() {
        return;
    }

    let orig_crit_result = unsafe { read::<u8>(hit_data + 84) };
    let orig_mult = unsafe { affinity_ptr.read() };
    let mut ctx = TraitCritContext {
        player: actor,
        monster,
        hit_data,
        part_data,
        target: cbs[0].2,
        affinity: unsafe { read::<i16>(hit_data + 144) },
        roll: (unsafe { read::<u16>(hit_data + 146) } % 100) as u8,
        crit_result: orig_crit_result,
        crit_multiplier: orig_mult,
    };

    for (cb, handle, target) in cbs {
        ctx.target = target;
        unsafe { cb(handle, &mut ctx) };
    }

    if ctx.crit_result != orig_crit_result {
        unsafe { write::<u8>(hit_data + 84, ctx.crit_result) };
        *out_ret = u32::from(ctx.crit_result);
    }
    if ctx.crit_multiplier != orig_mult {
        unsafe { affinity_ptr.write(ctx.crit_multiplier) };
    }
}

fn color_flag(cur: i16, base: i16) -> u32 {
    if cur > base {
        1
    } else if cur < base {
        2
    } else {
        0
    }
}

#[forge::hook(offset = 0xE1FE4)]
unsafe fn on_stats_hook(calc: u32, player: u32, a3: u32, a4: u32, a5: u32) -> u32 {
    let ret = original!(calc, player, a3, a4, a5);
    if !HAS_STATS_HOOKS.load(Ordering::Acquire) || calc == 0 {
        return ret;
    }
    let keys = unsafe { manager::calc_keys(calc) };
    let cbs: Vec<_> = TRAITS
        .instances(keys)
        .into_iter()
        .filter_map(|inst| {
            inst.descriptor
                .on_stats
                .map(|cb| (cb, inst.handle, inst.target))
        })
        .collect();
    if cbs.is_empty() {
        return ret;
    }

    let effective_kind = unsafe { manager::calc_kind(calc) };

    let orig_bow_coating = unsafe { read::<u16>(calc + 1148) };
    let orig_atk = unsafe { read::<i16>(calc + 826) };
    let orig_aff = unsafe { read::<i16>(calc + 828) };
    let orig_el1 = unsafe { read::<i16>(calc + 834) };
    let orig_el2 = unsafe { read::<i16>(calc + 836) };
    let orig_def = unsafe { read::<i16>(calc + 838) };
    let orig_res = [
        unsafe { read::<i16>(calc + 840) },
        unsafe { read::<i16>(calc + 842) },
        unsafe { read::<i16>(calc + 844) },
        unsafe { read::<i16>(calc + 846) },
        unsafe { read::<i16>(calc + 848) },
    ];

    let mut ctx = TraitStatsContext {
        equip_calc: calc,
        player,
        target: cbs[0].2,
        weapon_kind: effective_kind,
        _pad: 0,
        bow_close_coating: orig_bow_coating,
        attack: orig_atk,
        affinity: orig_aff,
        element_1: orig_el1,
        element_2: orig_el2,
        defense: orig_def,
        resistances: orig_res,
    };

    for (cb, handle, target) in cbs {
        ctx.target = target;
        unsafe { cb(handle, &mut ctx) };
    }

    if ctx.bow_close_coating != orig_bow_coating {
        unsafe { write::<u16>(calc + 1148, ctx.bow_close_coating) };
    }
    if ctx.attack != orig_atk {
        let clamped = ctx.attack.clamp(1, 1600);
        unsafe {
            write::<i16>(calc + 826, clamped);
            let base = read::<i16>(calc + 332);
            write::<u32>(calc + 944, color_flag(clamped, base));
        }
    }
    if ctx.affinity != orig_aff {
        let clamped = ctx.affinity.clamp(-100, 100);
        unsafe {
            write::<i16>(calc + 828, clamped);
            let base = read::<i16>(calc + 334);
            write::<u32>(calc + 948, color_flag(clamped, base));
        }
    }
    if ctx.element_1 != orig_el1 {
        let clamped = ctx.element_1.clamp(0, 128);
        unsafe {
            write::<i16>(calc + 834, clamped);
            let base = read::<i16>(calc + 342);
            write::<u32>(calc + 960, color_flag(clamped, base));
        }
    }
    if ctx.element_2 != orig_el2 {
        let clamped = ctx.element_2.clamp(0, 128);
        unsafe {
            write::<i16>(calc + 836, clamped);
            let base = read::<i16>(calc + 344);
            write::<u32>(calc + 964, color_flag(clamped, base));
        }
    }
    if ctx.defense != orig_def {
        let clamped = ctx.defense.max(1);
        unsafe {
            write::<i16>(calc + 838, clamped);
            let base = read::<i16>(calc + 346);
            write::<u32>(calc + 968, color_flag(clamped, base));
        }
    }
    for i in 0..5 {
        if ctx.resistances[i] != orig_res[i] {
            let clamped = ctx.resistances[i].clamp(-100, 100);
            unsafe {
                write::<i16>(calc + 840 + (i as u32) * 2, clamped);
                let base = read::<i16>(calc + 348 + (i as u32) * 2);
                write::<u32>(calc + 972 + (i as u32) * 4, color_flag(clamped, base));
            }
        }
    }

    ret
}
