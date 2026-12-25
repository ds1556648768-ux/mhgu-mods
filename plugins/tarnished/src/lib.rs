//! 褪色者。武器类型提供 GU 控制器，装备词条选择动作集。
#![no_std]

extern crate alloc;

mod ash;
mod battle;
mod controls;
mod equipment;
mod media;
mod motion;
mod moveset;
mod ruins;
mod shock;
mod starscourge;

use mhgu_sdk::{
    archive,
    combat::hit,
    hunter::party,
    weapon::{
        Weapon, WeaponId,
        controller::{ControllerGroup, HunterController},
        customization,
        registry::{self, WeaponRegistry},
        style::{RegisterError, Style, manual, part_motion, preload, remote, rules},
    },
};

const TYPE: WeaponId = WeaponId::new(100).unwrap();
const STYLE_ID: u32 = 100;
const ICON: u8 = 252;
static GROUP: ControllerGroup = ControllerGroup::new(u32::from_le_bytes(*b"ELDR"), 0);

static CONTROLS: HunterController = HunterController {
    filter_input: Some(battle::filter),
    suspend: Some(battle::suspend),
    ..HunterController::new(&GROUP, STYLE_ID, battle::update, battle::exit)
};

static RULES: rules::Rules = rules::Rules {
    ground_motion: Some(motion::ground_motion),
    guard_half_angle: 0x4000,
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
    actions: equipment::ACTIONS,
    guard: Some(battle::guard),
    commands: None,
};

#[allow(clippy::not_unsafe_ptr_arg_deref)]
mod entry {
    #[forge::entry]
    fn main() {
        super::registry::when_ready(register);
    }

    extern "C" fn register() {
        if let Err(error) = super::register() {
            forge::log::prelude::warn!("Tarnished registration failed: {error:?}");
        }
    }
}

fn register() -> Result<(), RegisterError> {
    let registry = WeaponRegistry::current().ok_or(RegisterError::Invalid)?;
    equipment::register()?;
    registry.register_icon(ICON, cr"GUI\er_tarnished\icon")?;
    registry.register(
        &Weapon {
            id: TYPE,
            ranged: false,
            icon: ICON,
        },
        &STYLE,
        c"褪色者",
        c"褪色者",
        c"招式与派生随装备改变，可在工房强化页面绑定战灰，按特殊攻击键发动战技。",
    )?;
    customization::bind(TYPE, &ash::PROVIDER)?;
    if !archive::bind(archive::Route {
        namespace: c"tarnished",
        archive: cr"arc\er\tarnished",
        dependency: None,
    }) || !rules::bind(STYLE_ID, &RULES)
        || !manual::bind(STYLE_ID, include_str!("manual.txt"))
        || !unsafe { preload::bind(STYLE_ID, motion::preload) }
        || !unsafe { remote::bind_playback(STYLE_ID, &battle::PLAYBACK) }
        || !part_motion::bind(STYLE_ID, &motion::PRIMARY)
        || !part_motion::bind_offhand_template(TYPE, &motion::OFFHAND)
        || !hit::bind(
            STYLE_ID,
            &hit::HitHooks {
                begin_hunt: Some(shock::begin_hunt),
                enqueue: Some(shock::enqueue),
                expand: Some(shock::expand),
                observe_hurt: Some(battle::gravity),
                ..Default::default()
            },
        )
        || !media::bind()
        || !unsafe { party::enable_style(STYLE_ID) }
    {
        return Err(RegisterError::Invalid);
    }
    Ok(())
}
