//! Frontier Extreme Sword and Shield on GU 1.4.
#![cfg_attr(target_arch = "arm", no_std)]

#[cfg(target_arch = "arm")]
extern crate alloc;

#[cfg(target_arch = "arm")]
mod battle;
#[cfg(target_arch = "arm")]
mod collision;
#[cfg(target_arch = "arm")]
mod fx;
#[cfg(target_arch = "arm")]
mod motion;
#[cfg(any(target_arch = "arm", test))]
mod program;
#[cfg(target_arch = "arm")]
mod sound;
#[cfg(target_arch = "arm")]
mod trail;
#[cfg(target_arch = "arm")]
const WEAPON: u8 = 1;
#[cfg(target_arch = "arm")]
const STYLE_ID: u32 = 14;

#[cfg(target_arch = "arm")]
macro_rules! native {
    ($offset:expr) => {{
        let f: unsafe extern "C" fn() -> u32 =
            core::mem::transmute((forge::mem::text_addr() + $offset) as usize);
        f()
    }};
    ($offset:expr, $($arg:expr),+ $(,)?) => {{
        let f: unsafe extern "C" fn($(native!(@type $arg)),+) -> u32 =
            core::mem::transmute((forge::mem::text_addr() + $offset) as usize);
        f($($arg),+)
    }};
    (@type $arg:expr) => {u32};
}
#[cfg(target_arch = "arm")]
use native;

#[cfg(target_arch = "arm")]
unsafe fn read<T: Copy>(address: u32, offset: u32) -> T {
    unsafe { ((address + offset) as *const T).read_unaligned() }
}
#[cfg(target_arch = "arm")]
unsafe fn write<T>(address: u32, offset: u32, value: T) {
    unsafe { ((address + offset) as *mut T).write_unaligned(value) }
}

#[cfg(target_arch = "arm")]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
mod entry {
    use super::*;
    use mhgu_sdk::combat::melee;
    use mhgu_sdk::weapon::controller::HunterController;
    use mhgu_sdk::weapon::style::{Style, StyleRegistry, rules, world_contact};
    static RULES: rules::Rules = rules::Rules {
        ground_motion: Some(finish_ground),
        ..mhfz_sdk::weapon::RULES
    };
    extern "C" fn finish_ground(slot: u16, phase: u8, motion: u32) -> bool {
        mhfz_sdk::weapon::draw_sheathe_roll(slot, phase, motion)
            || (slot, phase, motion) == (6, 2, 28)
    }
    static CONTROLS: HunterController =
        mhfz_sdk::weapon::controller(STYLE_ID, battle::update, battle::suspend, battle::exit);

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
        guard: None,
        commands: Some(battle::commands),
    };
    #[forge::entry]
    fn main() {
        mhgu_sdk::weapon::style::registry::when_ready(install_style);
    }

    extern "C" fn install_style() {
        let Some(registry) = StyleRegistry::current() else {
            return;
        };
        if let Err(err) = registry.register(
            &STYLE,
            c"极之型单手剑",
            c"回旋斩及同名狩技常驻各发一道真空波。\r\n\
              真空波动作值为16。\r\n\
              真空波造成50%属性伤害与异常积蓄。\r\n\
              跳步和回避斩均可累积刃鳞。\r\n\
              详见猎人笔记的武器操作指南。",
        ) {
            forge::log::prelude::warn!("Extreme SnS registration failed: {err:?}");
            return;
        }
        let components = mhfz_sdk::weapon::Components {
            strike_weights: super::program::strike_weights,
            rules: &RULES,
            preload: motion::preload,
            playback: &battle::PLAYBACK,
            sheathe: Some(&motion::SHEATHE_MOTIONS),
            manual: include_str!("manual.txt"),
        };
        if !unsafe { components.bind_multi(&STYLE) } {
            forge::log::prelude::warn!(
                "Style {}: Frontier component registration failed",
                STYLE.id
            );
        }
        battle::install_round_force();
        motion::install();
        mhfz_sdk::resource::bind_weapon_archive(c"frontier_sns", c"arc\\frontier\\sns");
        trail::install();
        unsafe {
            if !world_contact::bind(STYLE_ID, collision::expand)
                || !world_contact::bind_pass(STYLE_ID, collision::submit_waves)
                || !melee::bind_world_strike_power(STYLE_ID, collision::wave_power)
            {
                forge::log::prelude::warn!("Extreme SnS wave service unavailable");
            }
        }
    }
}
