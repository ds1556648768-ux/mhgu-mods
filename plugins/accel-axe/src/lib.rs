//! MHXR Accel Axe (爆速斧) by knivesphere (Bilibili), adapted to the local GU SDK.
#![no_std]

extern crate alloc;

mod battle;
mod fx;
mod gauge;
mod media;
mod motion;
mod sound;

use mhgu_sdk::weapon::{
    Weapon, WeaponId,
    controller::HunterController,
    registry::{self, WeaponRegistry},
    style::{RegisterError, Style, guard, hud, part_motion, remote, rules},
};
use mhgu_sdk::{archive, combat::hit};

const TYPE: WeaponId = WeaponId::new(18).unwrap();
const STYLE_ID: u32 = 18;
const ICON_ID: u8 = 253;
const ARCHIVE: &core::ffi::CStr = cr"arc\xr\accel_axe";

static CONTROLS: HunterController = HunterController {
    filter_input: Some(battle::input_filter),
    ..mhxr_sdk::weapon::controller(STYLE_ID, battle::update, battle::suspend, battle::exit)
};

static RULES: rules::Rules = rules::Rules {
    ground_motion: Some(motion::finish_ground_motion),
    ..rules::Rules::EMPTY
};

static STYLE: Style = Style {
    id: STYLE_ID,
    weapon: TYPE.style_key(),
    independent: true,
    art_slots: 3,
    encode: Some(motion::encode),
    decode: Some(motion::decode),
    controls: Some(&CONTROLS),
    request: None,
    actions: battle::ACTIONS,
    guard: None,
    commands: Some(battle::run_commands),
};

#[allow(clippy::not_unsafe_ptr_arg_deref)]
mod entry {
    #[forge::entry]
    fn main() {
        super::registry::when_ready(register);
    }

    extern "C" fn register() {
        if let Err(error) = super::register() {
            forge::log::prelude::warn!("Accel Axe registration failed: {error:?}");
        }
    }
}

fn register() -> Result<(), RegisterError> {
    let registry = WeaponRegistry::current().ok_or(RegisterError::Invalid)?;
    registry.register_icon(ICON_ID, cr"GUI\xr_accel_axe\icon")?;
    registry.register(
        &Weapon {
            id: TYPE,
            ranged: false,
            icon: ICON_ID,
        },
        &STYLE,
        c"爆速斧",
        c"爆速斧",
        c"消耗燃料喷射突进、跃击与蓄力爆破。积满爆速槽可发动 Full Accel。",
    )?;
    let components = mhxr_sdk::weapon::Components {
        archive: archive::Route {
            namespace: c"xr_ax",
            archive: ARCHIVE,
            dependency: None,
        },
        rules: &RULES,
        preload: motion::preload,
        playback: &battle::PLAYBACK,
        sheathe: Some(&motion::SHEATHE),
        manual: include_str!("manual.txt"),
    };
    if !unsafe { components.bind(&STYLE) }
        || !hit::bind(
            STYLE_ID,
            &hit::HitHooks {
                expand: Some(media::expand),
                on_strike: Some(gauge::on_hit),
                ..Default::default()
            },
        )
        || !part_motion::bind(STYLE_ID, &motion::PARTS)
        || !hud::bind_meter(STYLE_ID, gauge::meter)
        || !guard::bind_in_place(STYLE_ID, battle::in_place_guard)
        || !remote::bind_position_state(STYLE_ID, &battle::POSITION)
        || !fx::bind(STYLE_ID)
        || !unsafe { mhgu_sdk::hunter::party::enable_style(STYLE_ID) }
    {
        return Err(RegisterError::Invalid);
    }
    Ok(())
}
