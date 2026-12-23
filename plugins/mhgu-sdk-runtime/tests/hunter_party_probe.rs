//! External HunterPartyV1 consumer, compiled by verify_hunter_party.py.
#![cfg(all(target_arch = "arm", target_endian = "little"))]
#![no_std]

use mhgu_sdk::{
    combat::{collision::hurt::HurtScene, hitstop},
    hunter::carry::FieldCarry,
    hunter::party::{self, HunterStates, Member, Role, Roster, Sample, Simulation},
    sync::Shared,
    weapon::style::{
        Style,
        action::{
            Actions,
            command::{BufferedCommand, CommandInput, CommandSet},
        },
        guard::{Decision, GuardResult},
        input::PadButton,
        registry::{self, StyleRegistry},
        world_contact,
    },
};

static COUNTERS: HunterStates<u32> = HunterStates::new(|| 0);
static HURT: HunterStates<u32> = HunterStates::new(|| 0);
static LOAD: Shared<Option<FieldCarry>> = Shared::new(None);

#[unsafe(no_mangle)]
pub unsafe extern "C" fn begin_carry(actor: u32) -> bool {
    let Some(member) = party::member(actor) else {
        return false;
    };
    let Some(load) = (unsafe { FieldCarry::begin(member) }) else {
        return false;
    };
    drop(LOAD.with(|owned| owned.replace(load)));
    true
}

#[unsafe(no_mangle)]
pub extern "C" fn end_carry() {
    drop(LOAD.with(Option::take));
}

extern "C" fn hurt(scene: &HurtScene<'_>, selected: bool) {
    HURT.with(scene.owner(), |v| *v += if selected { 1 } else { 100 });
}

const fn row(index: u8) -> BufferedCommand {
    BufferedCommand {
        group: 1,
        slot: 10 + index as u16,
        input: CommandInput::Weapon(index),
        accept_from: 0,
        execute_from: 0,
        accept_until: 20,
    }
}

static TABLES: [CommandSet; 4] = [
    CommandSet::new(&[row(0)]),
    CommandSet::new(&[row(1)]),
    CommandSet::new(&[row(2)]),
    CommandSet::new(&[row(3)]),
];

unsafe extern "C" fn commands(actor: u32, _: u32) -> *const CommandSet {
    party::member(actor).map_or(core::ptr::null(), |m| &TABLES[m.index()])
}

unsafe extern "C" fn guard(_: u32, out: *mut GuardResult) -> Decision {
    unsafe { out.write(GuardResult::default()) };
    Decision::Precise
}

extern "C" fn stop(frames: f32, _: f32) -> hitstop::Response {
    hitstop::Response {
        mode: hitstop::Mode::AddFull,
        frames,
    }
}

static STYLE: Style = Style {
    id: 40,
    weapon: 0,
    encode: None,
    decode: None,
    independent: true,
    art_slots: 3,
    controls: None,
    request: None,
    actions: Actions::new(1),
    guard: Some(guard),
    commands: Some(commands),
};

#[forge::entry]
fn main() {
    registry::when_ready(register);
}

extern "C" fn register() {
    if let Some(api) = StyleRegistry::current()
        && api.register(&STYLE, c"probe", c"").is_ok()
    {
        world_contact::observe_hurt(STYLE.id, hurt);
        hitstop::bind(STYLE.id, stop);
    }
}

unsafe extern "C" fn poll(member: &Member, sample: &mut Sample) {
    if member.role == Role::Simulated && member.current() {
        sample.press(PadButton::X);
        sample.aim_at([1., 2., 3.]);
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn create(slot: u8, template: u32, style: u16) -> u32 {
    let config = Simulation {
        poll: Some(poll),
        style,
        ..Simulation::default()
    };
    let ticket = if let Some(source) = party::quest_equipment(slot) {
        unsafe { config.prepare(slot, source) }
    } else {
        party::member(template).and_then(|m| unsafe { config.prepare_from(slot, m) })
    };
    ticket
        .and_then(|t| unsafe { t.spawn() })
        .map_or(0, |m| m.actor)
}

#[unsafe(no_mangle)]
pub extern "C" fn enable() -> bool {
    unsafe { party::enable_style(STYLE.id) }
}

macro_rules! check {
    ($e:expr) => {
        if !$e {
            return line!();
        }
    };
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn exercise() -> u32 {
    let Some(roster) = (unsafe { Roster::current() }) else {
        return line!();
    };
    check!(roster.iter().count() == 4);
    for key in roster.iter() {
        let actor = key.actor;
        check!(key.current() && roster.find(actor) == Some(key));
        check!(unsafe { key.hunter() }.and_then(|h| h.member()) == Some(key));
        check!(roster.peer_index(actor).is_some() == (key.role == Role::Remote));
        check!((actor == roster.local()) == (key.role == Role::Player));
        check!(key.loadout().is_some_and(|loadout| loadout.weapon == 0));
        check!(key.aim().is_some() == (key.role == Role::Simulated));
        check!(
            COUNTERS.try_with(actor, |v| {
                *v = u32::from(key.slot) + 10;
                COUNTERS.owner(actor) == Some(key) && COUNTERS.try_with(actor, |_| ()).is_none()
            }) == Some(true)
        );
    }
    for key in roster.iter() {
        let n = u32::from(key.slot) + 10;
        check!(COUNTERS.with(key.actor, |v| *v) == n);
        if key.role.controlled() {
            COUNTERS.update_peer(key.index(), 0, |_, _| {});
            check!(COUNTERS.with(key.actor, |v| *v) == n);
        }
    }
    let player = roster.local();
    check!(COUNTERS.with(player, |_| {
        COUNTERS.remove(player);
        COUNTERS.owner(player).is_none()
    }));
    check!(COUNTERS.with(player, |v| *v) == 0);
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn count(actor: u32) -> u32 {
    COUNTERS.with(actor, |v| *v)
}

#[unsafe(no_mangle)]
pub extern "C" fn contacts(actor: u32) -> u32 {
    HURT.with(actor, |v| *v)
}
