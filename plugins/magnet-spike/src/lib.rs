//! Frontier Magnet Spike for GU 1.4.
#![no_std]

extern crate alloc;

mod battle;
mod bind;
mod combat;
mod controls;
mod flight;
mod fx;
mod magnet;
mod motion;
mod native_media;
mod peer;
mod program;
mod shock;
mod sound;

use mhgu_sdk::weapon::controller::HunterController;
use mhgu_sdk::weapon::{
    Weapon, WeaponId,
    registry::{self, WeaponRegistry},
    style::{RegisterError, Style, hud, part_motion, remote, rules},
};

const MAGNET_SPIKE: WeaponId = WeaponId::new(16).unwrap();
const MAGNET_SPIKE_ICON: u8 = 255;

static WEAPON: Weapon = Weapon {
    id: MAGNET_SPIKE,
    ranged: false,
    icon: MAGNET_SPIKE_ICON,
};

const STYLE_ID: u32 = 16;
static CONTROLS: HunterController = HunterController {
    filter_input: Some(controls::poll),
    camera_yaw: Some(bind::camera_yaw),
    camera_lens: Some(bind::camera_lens),
    ..mhfz_sdk::weapon::controller(STYLE_ID, battle::update, battle::suspend, battle::exit)
};

static STYLE: Style = Style {
    id: STYLE_ID,
    weapon: MAGNET_SPIKE.style_key(),
    encode: Some(motion::encode),
    decode: Some(motion::decode),
    independent: true,
    art_slots: 3,
    controls: Some(&CONTROLS),
    request: None,
    actions: program::ACTIONS,
    guard: Some(battle::guard_policy),
    commands: Some(run_commands),
};
unsafe extern "C" fn run_commands(actor: u32, table: u32) -> *const mhgu_sdk::weapon::style::action::command::CommandSet {
    use mhgu_sdk::weapon::style::{action, movement};
    let (group, slot) = unsafe { action::current(actor) };
    if matches!(action::custom_id(group, slot), Some(40 | 41 | 44 | 45)) {
        movement::climb_commands(table)
    } else {
        core::ptr::null()
    }
}

extern "C" fn skill_applicable(skill: u32) -> i8 {
    if matches!(skill, 172 | 173 | 265 | 302 | 306) {
        1
    } else {
        -1
    }
}

static RULES: rules::Rules = rules::Rules {
    // FZ 81813350 reads w13's 90-degree half-angle at mhfdat[0x65c].
    ground_motion: Some(motion::finish_ground_motion),
    guard_half_angle: 0x4000,
    skill_applicable: Some(skill_applicable),
    ..rules::Rules::EMPTY
};

#[allow(clippy::not_unsafe_ptr_arg_deref)]
mod entry {
    use super::*;

    #[forge::entry]
    fn main() {
        registry::when_ready(register);
    }

    extern "C" fn register() {
        match register_weapon() {
            Ok(()) => {
                forge::log::prelude::info!("Magnet Spike: weapon, icon and trade offers registered")
            }
            Err(error) => forge::log::prelude::warn!("Magnet Spike registration failed: {error:?}"),
        }
    }
}

fn register_weapon() -> Result<(), RegisterError> {
    let registry = WeaponRegistry::current().ok_or(RegisterError::Invalid)?;
    sound::register_effect_template()?;
    registry.register_icon(MAGNET_SPIKE_ICON, c"GUI\\frontier_magnet_spike\\icon")?;
    registry.register(
        &WEAPON,
        &STYLE,
        c"磁斩锤",
        c"极之型磁斩锤",
        c"磁斩锤专属极之型。",
    )?;
    let components = mhfz_sdk::weapon::Components {
        strike_weights: program::strike_weights,
        rules: &RULES,
        preload: motion::preload,
        playback: &peer::PLAYBACK,
        sheathe: None,
        manual: include_str!("manual.txt"),
    };
    if !unsafe {
        components.bind_hits(
            &STYLE,
            mhgu_sdk::combat::hit::HitHooks {
                begin_hunt: Some(bind::begin_hunt),
                enqueue: Some(shock::pass),
                expand: Some(shock::expand),
                hitstop: Some(combat::hitstop),
                target: Some(bind::restrained_contact),
                on_monster: Some(bind::contact),
                observe_hurt: Some(bind::observe),
                attack_pass: Some(battle::evade_contact),
                hurt_pass: Some(magnet::update),
                on_strike: Some(magnet::strike_contact),
                ..Default::default()
            },
        )
    } {
        return Err(RegisterError::Invalid);
    }
    if !part_motion::bind(STYLE.id, &motion::PARTS)
        || !remote::bind_position_state(STYLE.id, &peer::POSITION)
        || !remote::bind_position_events(STYLE.id, magnet::network::receive)
        || !remote::bind_target_events(STYLE.id, magnet::network::receive_target)
        || !fx::bind(STYLE.id)
        || !bind::bind()
        || !hud::bind_meter(STYLE.id, magnet::meter)
    {
        return Err(RegisterError::Invalid);
    }
    if !unsafe { mhgu_sdk::hunter::party::enable_style(STYLE.id) } {
        return Err(RegisterError::Invalid);
    }
    Ok(())
}
