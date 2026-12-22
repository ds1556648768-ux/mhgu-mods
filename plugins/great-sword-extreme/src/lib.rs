//! Frontier Extreme Great Sword on GU 1.4. Register its actions with the style registry.
#![cfg_attr(target_arch = "arm", no_std)]

#[cfg(target_arch = "arm")]
mod motion;
#[cfg(target_arch = "arm")]
extern crate alloc;
#[cfg(target_arch = "arm")]
mod battle;
#[cfg(target_arch = "arm")]
mod combat;
#[cfg(target_arch = "arm")]
mod fx;
#[cfg(target_arch = "arm")]
mod program;
#[cfg(target_arch = "arm")]
mod sound;
#[cfg(target_arch = "arm")]
const STYLE_ID: u32 = 10;

// Forge 1.5 generates a safe extern handler that dereferences its ABI argument.
#[cfg(target_arch = "arm")]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
mod entry {
    use super::motion;
    use mhgu_sdk::weapon::controller::HunterController;
    use mhgu_sdk::weapon::style::{Style, StyleRegistry, rules::Rules};

    static RULES: Rules = Rules {
        // FZ 8174277A exempts w00 state 65 from the stamina gate, with a 90° cone.
        guard_half_angle: 0x4000,
        ground_motion: Some(mhfz_sdk::weapon::draw_sheathe_roll),
        ..mhfz_sdk::weapon::RULES
    };

    static CONTROLS: HunterController = HunterController {
        filter_input: Some(super::battle::sample_roll),
        ..mhfz_sdk::weapon::controller(
            super::STYLE_ID,
            super::battle::update,
            super::battle::suspend,
            super::battle::exit,
        )
    };

    static EXTREME: Style = Style {
        id: super::STYLE_ID,
        weapon: 0,
        encode: Some(motion::encode),
        decode: Some(motion::decode),
        independent: true,
        art_slots: 3,
        controls: Some(&CONTROLS),
        request: Some(super::battle::request),
        actions: super::battle::ACTIONS,
        guard: Some(super::battle::guard_policy),
        commands: Some(super::battle::commands),
    };

    #[forge::entry]
    fn main() {
        mhgu_sdk::weapon::style::registry::when_ready(install_style);
    }

    extern "C" fn install_style() {
        let Some(registry) = StyleRegistry::current() else {
            forge::log::prelude::warn!("Extreme GS disabled: style registry unavailable at init");
            return;
        };
        if let Err(err) = registry.register(
            &EXTREME,
            c"极之型大剑",
            c"精准防御成功不耗耐力与锋利度。\r\n\
              挡住怪物攻击三次可发动辉烈剑。\r\n\
              不动可抵抗硬直，兽魂附身强化下一击。\r\n\
              详见猎人笔记的武器操作指南。",
        ) {
            forge::log::prelude::warn!(
                "Extreme GS: could not register style {}: {err:?}",
                EXTREME.id
            );
            return;
        }
        let components = mhfz_sdk::weapon::Components {
            strike_weights: mhfz_sdk::weapon::fixed_weights::<{ super::program::HITZONE_WEIGHTS }>,
            rules: &RULES,
            preload: motion::preload,
            playback: &super::battle::PLAYBACK,
            sheathe: Some(&motion::SHEATHE_MOTIONS),
            manual: include_str!("manual.txt"),
        };
        if !unsafe { components.bind_multi(&EXTREME) } {
            forge::log::prelude::warn!(
                "Style {}: Frontier component registration failed",
                EXTREME.id
            );
        }
        mhfz_sdk::resource::bind_weapon_archive(c"frontier_gs", c"arc\\frontier\\gs");
        motion::install();
        if !unsafe {
            mhgu_sdk::weapon::style::world_contact::bind(EXTREME.id, super::combat::expand)
        } {
            forge::log::prelude::warn!("Extreme GS: world contact service unavailable");
        }
        mhgu_sdk::weapon::style::world_contact::bind_cut_priority(
            EXTREME.id,
            super::combat::prioritizes_cut,
        );
        super::fx::install(EXTREME.id);
    }
}
