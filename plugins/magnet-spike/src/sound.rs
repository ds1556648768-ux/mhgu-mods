use alloc::{boxed::Box, ffi::CString, vec::Vec};
use core::{
    ffi::CStr,
    sync::atomic::{AtomicU32, Ordering},
};
use mhfz_sdk::{effects::MotionClock, sound::play_events};
use mhgu_sdk::{
    equipment::{
        EquipmentManager, EquipmentTarget, InstanceHandle, ParamField, ParamType, ParamView, TemplateId,
    },
    equipment::effects::EffectTemplate,
    hunter::{ContactSound, Hunter},
    motion::MotionFrame,
    particle,
    sound::Bank,
    sync::Shared,
    weapon::style::{RegisterError, feedback::PadBank},
};

static BANKS: [Bank; 5] = [
    Bank::new(c"sound\\se\\pl\\frontier_ms\\blade"),
    Bank::new(c"sound\\se\\pl\\frontier_ms\\common"),
    Bank::new(c"sound\\se\\pl\\frontier_ms\\weapon"),
    Bank::new(c"sound\\se\\pl\\frontier_ms\\voice_m"),
    Bank::new(c"sound\\se\\pl\\frontier_ms\\voice_f"),
];
const TRACKS: &[u8] = include_bytes!("../target/assets/frontier_ms_sound.flse");

pub(super) static PAD: PadBank = PadBank::new(cr"sound\se\pl\frontier_ms\feedback");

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
    let mut t = EffectTemplate::new(c"frontier_ms:sound_bank", &SOUND_SCHEMA, sound_instantiate);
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
    unsafe { PAD.preload() };
    for bank in &BANKS {
        unsafe { bank.preload() };
    }
}

pub(super) unsafe fn sample(clock: &mut MotionClock, actor: u32, clip: u16, sample: MotionFrame) {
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
                3 => hunter.play_contact_sound(ContactSound::Footstep(cue)),
                4 if cue == 0 => hunter.play_contact_sound(ContactSound::Armour),
                4 if cue == 4 => hunter.play_contact_sound(ContactSound::WaistArmour),
                2 if cue >= 32 => {
                    let female = hunter.is_female();
                    BANKS[3 + usize::from(female)].play_hunter(hunter, cue);
                }
                0..=2 => {
                    override_bank(actor, bank)
                        .unwrap_or(&BANKS[usize::from(bank)])
                        .play_hunter(hunter, cue);
                }
                _ => {}
            },
        )
    };
}

pub(super) unsafe fn splash(actor: u32, surface: u16, point: [f32; 3]) {
    // 81F99FA4 calls 81F96370 with unit strength. Class 1 has a separate sound.
    let Some(hunter) = (unsafe { Hunter::from_raw(actor) }) else {
        return;
    };
    if matches!(surface, 0 | 3 | 20) {
        BANKS[1].play_hunter_at(hunter, 46, point);
    } else if crate::magnet::scene_tick(actor) & 7 != 0 {
        BANKS[1].play_hunter_at(hunter, 112, point);
    }
}

pub(super) unsafe fn charge(actor: u32) {
    // 812223E6 queues we13 request 7 on reaching the impact charge threshold.
    if let Some(hunter) = unsafe { Hunter::from_raw(actor) } {
        BANKS[0].play_hunter(hunter, 7);
    }
}

pub(super) unsafe fn shot(actor: u32) {
    // 811659F8 plays we13 request 9 when the shot enters the scene.
    if let Some(hunter) = unsafe { Hunter::from_raw(actor) } {
        if let Some(position) = unsafe { crate::magnet::shot_origin(actor) } {
            BANKS[0].play_hunter_at(hunter, 9, position);
        } else {
            BANKS[0].play_hunter(hunter, 9);
        }
    }
}

pub(super) unsafe fn shock(actor: u32, point: [f32; 3]) {
    // 8102D1D2 and 8102D1E2 layer the two requests at the first flash.
    if let Some(hunter) = unsafe { Hunter::from_raw(actor) } {
        BANKS[0].play_hunter_at(hunter, 23, point);
        BANKS[0].play_hunter_at(hunter, 5, point);
    }
}

pub(super) unsafe fn at(actor: u32, cue: u8, point: [f32; 3]) {
    if let Some(hunter) = unsafe { Hunter::from_raw(actor) } {
        BANKS[0].play_hunter_at(hunter, cue, point);
    }
}

pub(super) unsafe fn bind_caster(actor: u32, cue: u8) {
    if let Some(hunter) = unsafe { Hunter::from_raw(actor) } {
        BANKS[0].play_hunter(hunter, cue);
    }
}

pub(super) unsafe fn motion_accent(actor: u32, played: &mut bool, joint: u32, offset: [f32; 3]) {
    if core::mem::replace(played, true) {
        return;
    }
    if let Some(hunter) = unsafe { Hunter::from_raw(actor) } {
        if let Some(matrix) = hunter.character().direct_joint_transform(joint) {
            let point = particle::transform_offset(&matrix, offset);
            BANKS[0].play_hunter_at(hunter, 13, point);
        } else {
            BANKS[0].play_hunter(hunter, 13);
        }
    }
}

pub(super) unsafe fn slash_counter(actor: u32, played: &mut bool) {
    // 8102D310 shares 812210B2's per-action latch with ordinary motion FX;
    // the following request 12 always sounds at the wrist.
    unsafe { motion_accent(actor, played, 8, [30., 0., -70.]) };
    if let Some(hunter) = unsafe { Hunter::from_raw(actor) } {
        if let Some(point) = hunter.character().direct_joint_position(8) {
            BANKS[0].play_hunter_at(hunter, 12, point);
        } else {
            BANKS[0].play_hunter(hunter, 12);
        }
    }
}
