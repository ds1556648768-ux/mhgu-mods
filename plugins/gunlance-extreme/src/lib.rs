//! Frontier Extreme Gunlance on GU 1.4.
#![cfg_attr(target_arch = "arm", no_std)]

#[cfg(target_arch = "arm")]
extern crate alloc;
#[cfg(target_arch = "arm")]
mod ballistics;
#[cfg(target_arch = "arm")]
mod battle;
#[cfg(target_arch = "arm")]
mod fx;
#[cfg(target_arch = "arm")]
mod heat;
#[cfg(target_arch = "arm")]
mod motion;
#[cfg(any(target_arch = "arm", test))]
mod program;
#[cfg(target_arch = "arm")]
mod shell;
#[cfg(target_arch = "arm")]
mod sound;

#[cfg(target_arch = "arm")]
const WEAPON: u8 = 9;
#[cfg(target_arch = "arm")]
const STYLE_ID: u32 = 15;

#[cfg(target_arch = "arm")]
macro_rules! native {
    ($offset:expr $(, $arg:expr)* $(,)?) => {{
        let f: unsafe extern "C" fn($(native!(@type $arg)),*) -> u32 =
            core::mem::transmute((forge::mem::text_addr() + $offset) as usize);
        f($($arg),*)
    }};
    (@type $arg:expr) => {u32};
}
#[cfg(target_arch = "arm")]
use native;

#[cfg(target_arch = "arm")]
unsafe fn read<T: Copy>(actor: u32, offset: u32) -> T {
    unsafe { ((actor + offset) as *const T).read_unaligned() }
}

#[cfg(target_arch = "arm")]
unsafe fn write<T: Copy>(actor: u32, offset: u32, value: T) {
    unsafe { ((actor + offset) as *mut T).write_unaligned(value) }
}

#[cfg(target_arch = "arm")]
unsafe fn active(actor: u32) -> bool {
    mhgu_sdk::hunter::party::controls_style(actor, STYLE_ID)
}

#[cfg(target_arch = "arm")]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
mod entry {
    use super::*;
    use mhgu_sdk::weapon::controller::HunterController;
    use mhgu_sdk::weapon::style::{Style, StyleRegistry, remote, rules};

    static CONTROLS: HunterController = HunterController {
        resume: Some(battle::resume),
        ..mhfz_sdk::weapon::controller(STYLE_ID, battle::update, battle::suspend, battle::exit)
    };

    static STYLE: Style = Style {
        id: STYLE_ID,
        weapon: WEAPON as u32,
        encode: Some(motion::encode),
        decode: Some(motion::decode),
        independent: true,
        art_slots: 3,
        controls: Some(&CONTROLS),
        request: Some(battle::request),
        actions: program::ACTIONS,
        guard: Some(battle::guard_policy),
        commands: Some(battle::commands),
    };

    extern "C" fn skill_applicable(skill: u32) -> i8 {
        if matches!(skill, 102..=104) { 1 } else { -1 }
    }

    static RULES: rules::Rules = rules::Rules {
        skill_applicable: Some(skill_applicable),
        ground_motion: Some(mhfz_sdk::weapon::draw_sheathe),
        guard_half_angle: 0x4000,
        ..rules::Rules::EMPTY
    };

    #[forge::entry]
    fn main() {
        mhgu_sdk::weapon::style::registry::when_ready(install_style);
    }

    extern "C" fn install_style() {
        let Some(registry) = StyleRegistry::current() else {
            return;
        };
        if let Err(error) = registry.register(
            &STYLE,
            c"极之型铳枪",
            c"点火后可蓄炮和连射，近战不耗斩味。\r\n\
              热度槽改为显示点火时间和冷却，\r\n\
              蓝槽全满时可再次点火。\r\n\
              龙击炮准备中按A可追加装填。\r\n\
              详见猎人笔记的武器操作指南。",
        ) {
            forge::log::prelude::warn!("Extreme Gunlance registration failed: {error:?}");
            return;
        }
        let components = mhfz_sdk::weapon::Components {
            strike_weights: mhfz_sdk::weapon::fixed_weights::<{ super::program::HITZONE_WEIGHTS }>,
            rules: &RULES,
            preload: motion::preload,
            playback: &battle::PLAYBACK,
            sheathe: Some(&motion::SHEATHE_MOTIONS),
            manual: include_str!("manual.txt"),
        };
        if !unsafe {
            components.bind_multi_hits(
                &STYLE,
                mhgu_sdk::combat::hit::HitHooks {
                    begin_hunt: Some(ballistics::begin_hunt),
                    enqueue: Some(ballistics::pass),
                    expand: Some(ballistics::expand),
                    on_resolved: Some(ballistics::impact),
                    ..Default::default()
                },
            )
        } {
            forge::log::prelude::warn!(
                "Style {}: Frontier component registration failed",
                STYLE.id
            );
        }
        mhgu_sdk::weapon::style::guard::own_private_guard_entry(STYLE_ID);
        mhgu_sdk::weapon::style::guard::bind_in_place(STYLE_ID, battle::strong_guard);
        if !remote::bind_position_state(STYLE_ID, &battle::POSITION)
            || !remote::bind_position_events(STYLE_ID, battle::receive_timers)
        {
            forge::log::prelude::warn!("Style {}: remote action playback unavailable", STYLE_ID);
        }
        mhfz_sdk::resource::bind_weapon_archive(c"frontier_gl", c"arc\\frontier\\gl");
        heat::install();
        fx::install();
        motion::install();
        shell::install();
    }
}
