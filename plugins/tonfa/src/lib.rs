//! MHF-Z Extreme Tonfa on GU's registered weapon and action services.
#![cfg(all(target_arch = "arm", target_endian = "little"))]
#![no_std]

extern crate alloc;

mod battle;
mod controls;
mod dragon;
mod equipment;
mod flight;
mod fx;
mod gauge;
mod media;
mod motion;
mod piston;
mod program;
mod recovery;
mod trail;

use mhgu_sdk::archive;
use mhgu_sdk::weapon::controller::HunterController;
use mhgu_sdk::weapon::{
    Weapon, WeaponId,
    registry::{self, WeaponRegistry},
    style::{RegisterError, Style, guard, part_motion, remote, rules},
};

const TYPE: WeaponId = WeaponId::new(17).unwrap();
const ARCHIVE: &core::ffi::CStr = cr"arc\frontier\tonfa";
const STYLE_ID: u32 = 17;
static CONTROLS: HunterController = HunterController {
    filter_input: Some(controls::poll),
    allow_effect: Some(fx::allow_shell_effect),
    ..mhfz_sdk::weapon::controller(STYLE_ID, battle::update, battle::suspend, battle::exit)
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
    actions: program::ACTIONS,
    guard: Some(battle::guard),
    commands: Some(run_commands),
};
unsafe extern "C" fn run_commands(actor: u32, table: u32) -> *const mhgu_sdk::weapon::style::action::command::CommandSet {
    use mhgu_sdk::weapon::style::{action, movement};
    if unsafe { action::current(actor) } == (action::GROUP, action::slot(program::SPRINT)) {
        movement::climb_commands(table)
    } else {
        core::ptr::null()
    }
}
extern "C" fn skill_applicable(skill: u32) -> i8 {
    if matches!(skill, 172 | 173 | 175 | 176 | 265 | 287 | 302 | 306) {
        1
    } else {
        -1
    }
}

static RULES: rules::Rules = rules::Rules {
    ground_motion: Some(motion::finish_ground_motion),
    guard_half_angle: 20025, // mhfdat +0x65c, row 11: 110 degrees.
    skill_applicable: Some(skill_applicable),
    ..mhfz_sdk::weapon::RULES
};

static STANCE: guard::Stance = guard::Stance {
    half_angle: RULES.guard_half_angle,
    feedback: Some(fx::guard_impact),
};

#[allow(clippy::not_unsafe_ptr_arg_deref)]
mod entry {
    #[forge::entry]
    fn main() {
        super::registry::when_ready(register);
    }
    extern "C" fn register() {
        if let Err(error) = super::register() {
            forge::log::prelude::warn!("Tonfa registration failed: {error:?}");
        }
    }
}

fn register() -> Result<(), RegisterError> {
    let registry = WeaponRegistry::current().ok_or(RegisterError::Invalid)?;
    media::register_effect_template()?;
    registry.register_icon(254, cr"GUI\frontier_tonfa\icon")?;
    registry.register(
        &Weapon {
            id: TYPE,
            ranged: false,
            icon: 254,
        },
        &STYLE,
        c"穿龙棍",
        c"极之型穿龙棍",
        c"双腕操纵的打击武器。",
    )?;
    equipment::register()?;
    let components = mhfz_sdk::weapon::Components {
        strike_weights: mhfz_sdk::weapon::fixed_weights::<{ program::HITZONE_WEIGHTS }>,
        rules: &RULES,
        preload: motion::preload,
        playback: &battle::PLAYBACK,
        sheathe: Some(&motion::SHEATHE),
        manual: include_str!("manual.txt"),
    };
    if !unsafe { components.bind(&STYLE) } {
        return Err(RegisterError::Invalid);
    }
    if !archive::bind(archive::Route {
        namespace: c"frontier_tf",
        archive: ARCHIVE,
        dependency: None,
    }) || !part_motion::bind(STYLE.id, &motion::PRIMARY)
        || !fx::bind_charge(STYLE.id)
        || !mhgu_sdk::combat::hitstop::bind(STYLE.id, media::contact_stop)
        || !mhgu_sdk::weapon::style::hud::bind_meter(STYLE.id, gauge::meter)
        || !mhgu_sdk::combat::melee::bind_part_impact(STYLE.id, gauge::impact)
        || !mhgu_sdk::weapon::style::world_contact::bind_attack(STYLE.id, gauge::evade_contact)
        || !mhgu_sdk::combat::melee::bind_monster_strikes(STYLE.id, &dragon::HUNT)
        || !remote::bind_monster_state(STYLE.id, dragon::receive)
        || !mhgu_sdk::weapon::style::world_contact::observe_resolved_hurt(STYLE.id, dragon::update)
        || !guard::bind_stance(STYLE.id, &STANCE)
        || !remote::bind_position_state(STYLE.id, &battle::POSITION)
    {
        return Err(RegisterError::Invalid);
    }
    if !unsafe { mhgu_sdk::hunter::party::enable_style(STYLE.id) } {
        return Err(RegisterError::Invalid);
    }
    trail::install();
    Ok(())
}
