use alloc::{boxed::Box, ffi::CString, vec::Vec};
use core::{
    ffi::CStr,
    sync::atomic::{AtomicU32, Ordering},
};
use mhfz_sdk::{effects::MotionClock, sound::play_events};
use mhgu_sdk::combat::hit::HitPolicy;
use mhgu_sdk::{
    combat::{
        collision::CachedHitShape,
        hitstop::{self, Mode, Response},
        melee::{DamageKind, MonsterReaction, Strike, StrikePower},
    },
    equipment::{
        EquipmentManager, EquipmentTarget, InstanceHandle, ParamField, ParamType, ParamView, TemplateId,
    },
    equipment::effects::EffectTemplate,
    hunter::{ContactSound, Hunter},
    motion::MotionFrame,
    sound::Bank,
    sync::Shared,
    weapon::style::RegisterError,
};

static BANKS: [Bank; 5] = [
    Bank::new(c"sound\\se\\pl\\frontier_tf\\blade"),
    Bank::new(c"sound\\se\\pl\\frontier_tf\\common"),
    Bank::new(c"sound\\se\\pl\\frontier_tf\\weapon"),
    Bank::new(c"sound\\se\\pl\\frontier_tf\\voice_m"),
    Bank::new(c"sound\\se\\pl\\frontier_tf\\voice_f"),
];
const TRACKS: &[u8] = include_bytes!("../target/assets/frontier_tf_sound.flse");

#[derive(Clone, Copy)]
struct SoundOverride {
    slot: u8,
    bank: &'static Bank,
}

static OVERRIDES: Shared<Vec<SoundOverride>> = Shared::new(Vec::new());
static SOUND_TEMPLATE_ID: AtomicU32 = AtomicU32::new(0);

static SOUND_SCHEMA: [ParamField; 2] = [
    ParamField::required(c"srqr", ParamType::ResourcePath),
    ParamField::optional(c"slot", ParamType::Int)
        .with_int_range(0, 4)
        .with_default_int(2),
];

unsafe extern "C" fn sound_instantiate(
    _target: EquipmentTarget,
    params: *const ParamView,
) -> InstanceHandle {
    let Some(view) = (unsafe { params.as_ref() }) else {
        return 0;
    };
    let Some(srqr) = view.get_cstr(c"srqr") else {
        return 0;
    };
    let slot = view.get_int(c"slot").unwrap_or(2);
    if !(0..=4).contains(&slot) {
        return 0;
    }
    let path: &'static CStr = Box::leak(CString::from(srqr).into_boxed_c_str());
    let bank: &'static Bank = Box::leak(Box::new(Bank::new(path)));
    OVERRIDES.with(|list| {
        list.push(SoundOverride {
            slot: slot as u8,
            bank,
        });
        list.len()
    })
}

unsafe extern "C" fn sound_preload(handle: InstanceHandle, _actor: u32) {
    let bank = OVERRIDES.with(|list| list.get(handle.checked_sub(1)?).map(|ov| ov.bank));
    if let Some(bank) = bank {
        unsafe { bank.preload() };
    }
}

static SOUND_TEMPLATE: EffectTemplate = {
    let mut t = EffectTemplate::new(c"frontier_tf:sound_bank", &SOUND_SCHEMA, sound_instantiate);
    t.on_preload = Some(sound_preload);
    t
};

pub(super) fn register_effect_template() -> Result<(), RegisterError> {
    let fx = EquipmentManager::current().ok_or(RegisterError::Invalid)?.effects();
    let tid = fx
        .register_template(&SOUND_TEMPLATE)
        .map_err(|_| RegisterError::Invalid)?;
    SOUND_TEMPLATE_ID.store(tid.get(), Ordering::Release);
    Ok(())
}

fn override_bank(actor: u32, slot: u8) -> Option<&'static Bank> {
    let tid = TemplateId::new(SOUND_TEMPLATE_ID.load(Ordering::Acquire))?;
    let fx = EquipmentManager::current()?.effects();
    let handle = unsafe { fx.resolve_for_actor(actor, tid)? };
    OVERRIDES.with(|list| {
        list.get(handle.checked_sub(1)?)
            .filter(|ov| ov.slot == slot)
            .map(|ov| ov.bank)
    })
}

pub(super) unsafe fn preload() {
    for shape in &SHAPES {
        unsafe { shape.preload() };
    }
    for bank in &BANKS {
        unsafe { bank.preload() };
    }
}

pub(super) unsafe fn sample(
    clock: &mut MotionClock,
    actor: u32,
    clip: u16,
    sample: MotionFrame,
    form: u8,
) {
    let window = clock.window(clip, sample);
    if window.is_empty() {
        return;
    }
    let Some(hunter) = (unsafe { Hunter::from_raw(actor) }) else {
        return;
    };
    unsafe {
        play_events(
            TRACKS,
            clip,
            |frame| window.contains(&frame),
            |bank, cue| match bank {
                5 if form != 0 => {}
                6 if form != 2 => {}
                3 => hunter.play_contact_sound(ContactSound::Footstep(cue)),
                4 if cue == 0 => hunter.play_contact_sound(ContactSound::Armour),
                4 if cue == 4 => hunter.play_contact_sound(ContactSound::WaistArmour),
                2 if cue >= 32 => {
                    let female = hunter.is_female();
                    BANKS[3 + usize::from(female)].play_hunter(hunter, cue);
                }
                2 | 5 | 6 => {
                    override_bank(actor, 2)
                        .unwrap_or(&BANKS[2])
                        .play_hunter(hunter, cue);
                }
                0..=1 => BANKS[usize::from(bank)].play_hunter(hunter, cue),
                _ => {}
            },
        )
    };
}

static SHAPES: [CachedHitShape; 11] = [
    CachedHitShape::new(cr"player\hit\frontier_tf\melee_1"),
    CachedHitShape::new(cr"player\hit\frontier_tf\melee_2"),
    CachedHitShape::new(cr"player\hit\frontier_tf\melee_3"),
    CachedHitShape::new(cr"player\hit\frontier_tf\melee_4"),
    CachedHitShape::new(cr"player\hit\frontier_tf\melee_5"),
    CachedHitShape::new(cr"player\hit\frontier_tf\melee_6"),
    CachedHitShape::new(cr"player\hit\frontier_tf\melee_7"),
    CachedHitShape::new(cr"player\hit\frontier_tf\melee_8"),
    CachedHitShape::new(cr"player\hit\frontier_tf\melee_9"),
    CachedHitShape::new(cr"player\hit\frontier_tf\melee_10"),
    CachedHitShape::new(cr"player\hit\frontier_tf\melee_11"),
];

pub unsafe fn strike(
    actor: u32,
    id: u16,
    late: f32,
    tier: u8,
    evade_bonus: bool,
    form: u8,
    sequence: u8,
) {
    let row = crate::program::contact(id);
    let half = |i| u16::from_le_bytes([row[i], row[i + 1]]);
    let selector = half(16);
    if selector == 0 {
        return;
    }
    let (delay, duration) = mhfz_sdk::combat::contact_window(half(0), half(2));
    let duration = duration - (late - delay).max(0.);
    if duration <= 0. {
        return;
    }
    let mut motion = if (79..=90).contains(&id) {
        crate::program::punch_power(sequence)
    } else {
        half(4) + crate::program::martial_king_power(id)
    };
    // 81DE1D32 writes 81ECF80A's truncated result to the motion value
    // before the remaining weapon multipliers and critical calculation.
    if evade_bonus {
        let multiplier = (1000. + f32::from(crate::program::param(1516))) / 1000.;
        motion = (f32::from(motion) * multiplier) as u16;
    }
    // 81DE10D6 applies parameter rows 16 and 42 to the first two contact
    // classes in long form. The third class keeps its source duration.
    let ticks = if form == 2 && matches!(crate::dragon::contact_class(id), 1 | 2) {
        row[29] / 2
    } else {
        row[29]
    };
    if let Some(shape) = unsafe { SHAPES[usize::from(selector - 1)].load() } {
        let strike = Strike {
            delay: (delay - late).max(0.),
            duration,
            power: StrikePower {
                motion,
                bonus: crate::program::bonus(u16::from(tier)),
            },
            damage: if row[15] == 2 {
                DamageKind::Slash
            } else {
                DamageKind::Impact
            },
            stun: row[33].saturating_add(if form == 2 {
                crate::program::param(1542) as u8
            } else {
                0
            }),
            hitstop: hitstop::profiled_frames(mhfz_sdk::combat::attacker_hitstop_frames(ticks)),
            deflectable: true,
            reaction: MonsterReaction::Native,
        };
        HitPolicy::DEFAULT
            .group(form, (u16::from(tier) << 8) | id)
            .strike(actor, &strike, &shape);
    }
}

pub extern "C" fn contact_stop(base: f32, ratio: f32) -> Response {
    // 816FD81E truncates the w11 row's 2.2x full stop to whole FZ ticks.
    let (mode, frames) = if ratio >= 1. {
        (Mode::AddFull, 2. * ((base * 0.5 * 2.2) as u32) as f32)
    } else if ratio >= 0.45 {
        (Mode::Slow, base)
    } else {
        (Mode::Preserve, 0.)
    };
    Response { mode, frames }
}

// 81F9F864 plays common01 at the contact when family 16:6 initializes.
pub fn guard_impact(hunter: Hunter<'_>, point: [f32; 3]) -> bool {
    BANKS[1].try_play_hunter_at(hunter, 99, point)
}

// 81F76944 coalesces type-7 requests with the same cue before playback.
static PIERCE: mhgu_sdk::sync::Shared<[Option<[f32; 3]>; 2]> =
    mhgu_sdk::sync::Shared::new([None; 2]);

pub fn pierce_sound(burst: bool, point: [f32; 3]) {
    PIERCE.with(|pending| {
        pending[usize::from(burst)].get_or_insert(point);
    });
}

pub fn flush_pierce(actor: u32) {
    for (i, point) in PIERCE.with(core::mem::take).into_iter().enumerate() {
        if let Some(point) = point
            && let Some(hunter) = unsafe { Hunter::from_raw(actor) }
        {
            BANKS[0].play_hunter_at(hunter, 15 + i as u8, point);
        }
    }
}

/// Gameplay requests sent to we11.snd by FZ 818DD2DC.
pub unsafe fn blade(actor: u32, cue: u8) {
    if let Some(hunter) = unsafe { Hunter::from_raw(actor) } {
        BANKS[0].play_hunter(hunter, cue);
    }
}

/// FZ 81DE28B4 plays one weapon cue and one camera preset on detonation.
pub unsafe fn finishing_burst(caster: u32, tier: usize, at: Option<[f32; 3]>) {
    if let Some(hunter) = unsafe { Hunter::from_raw(caster) } {
        let cue = 24 + tier as u8;
        if let Some(point) = at {
            BANKS[0].play_hunter_at(hunter, cue, point);
        } else {
            BANKS[0].play_hunter(hunter, cue);
        }
    }
    unsafe { mhfz_sdk::feedback::camera(caster, crate::program::param(1544) & 255) };
}
