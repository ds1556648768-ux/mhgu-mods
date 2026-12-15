//! Local w07 state machine. GU owns accepted transitions, collisions and terrain.
use crate::{
    collision, discharge, fx, instant, motion, native,
    peer::{LOCAL, Slot},
    program::{
        self, BRAKE, CMD_A, CMD_DISCHARGE, CMD_EVADE_BACK, CMD_EVADE_LEFT, CMD_EVADE_RIGHT,
        CMD_EVADE_SLASH, CMD_PARRY, CMD_RELEASE, CMD_SPIRIT, CMD_SPRINT, CMD_STEP_X, CMD_X, SPRINT,
    },
    read, release, sound, write,
};
use core::sync::atomic::{
    AtomicU8, AtomicU32,
    Ordering::{AcqRel, Relaxed, Release},
};
use mhfz_sdk::{
    action::Cursor,
    combat::{GU_EVADE_BASE_FRAMES, HitWindow, evade_bonus_frames},
    sound::Clock,
    sprint::{self, STICK_DEADZONE},
};
use mhgu_sdk::weapon::controller::ExitReason;
use mhgu_sdk::{
    combat::melee::{self, BLADE_CONTACT_OFFSETS, take_deflection},
    motion::MotionFrame,
    weapon::style::{
        ActionRequest, Input, NATIVE_ACTION, PASS,
        action::{self, Attack, command::CommandSet},
        guard,
        input::{DeferredAttack, PadButton, attack_chord_with_shoulder},
        movement::{self, CLIMBS, stamina},
    },
};

static TERRAIN_COMMANDS: CommandSet = CommandSet::new(&[]).retaining_native(1, CLIMBS);
const BLADE_CONTACT: u32 = BLADE_CONTACT_OFFSETS[0];
const COUNTER_THRUST: u8 = 81;
// 811FA9FE uses the same gates for the forward and both lateral rolls.
const ROLL_INPUT_FRAME: f32 = 6.;
const ROLL_EXECUTE_FRAME: f32 = 36.;

static OWNER: AtomicU32 = AtomicU32::new(0);
static CUT: AtomicU32 = AtomicU32::new(0);
static HUD_CLOCK: AtomicU32 = AtomicU32::new(0);
static CUT_FLASH: AtomicU32 = AtomicU32::new(0);
static FULL_TIME: AtomicU32 = AtomicU32::new(0);
static GUARD_FRAME: AtomicU32 = AtomicU32::new(0);
static GUARD_BLOCK_ACTOR: AtomicU32 = AtomicU32::new(0);
static GUARD_BLOCK_CONTACT: AtomicU8 = AtomicU8::new(0);
static STRIKE: AtomicU32 = AtomicU32::new(0);

unsafe extern "C" fn record_guard(actor: u32) {
    let contact = if unsafe { guard::is_monster_contact(actor) } {
        2
    } else {
        1
    };
    GUARD_FRAME.store(unsafe { read::<f32>(actor, 1280) }.to_bits(), Relaxed);
    if GUARD_BLOCK_ACTOR.swap(actor, AcqRel) == actor {
        GUARD_BLOCK_CONTACT.fetch_max(contact, AcqRel);
    } else {
        GUARD_BLOCK_CONTACT.store(contact, Release);
    }
}

fn take_guard_block(actor: u32) -> Option<guard::Contact> {
    let contact = GUARD_BLOCK_CONTACT.swap(0, AcqRel);
    let owner = GUARD_BLOCK_ACTOR.swap(0, AcqRel);
    if owner != actor {
        return None;
    }
    match contact {
        1 => Some(guard::Contact::Other),
        2 => Some(guard::Contact::Monster),
        _ => None,
    }
}

fn clear_guard_block() {
    GUARD_BLOCK_CONTACT.store(0, Release);
    GUARD_BLOCK_ACTOR.store(0, Release);
}

pub(super) unsafe extern "C" fn bind_commands(actor: u32, table: u32) -> *const CommandSet {
    let (group, slot) = unsafe { action::current(actor) };
    if table == 2000 && matches!(action::custom_id(group, slot), Some(SPRINT | 71 | 82)) {
        &TERRAIN_COMMANDS
    } else if (group, slot, table) == (1, 6, 2023) && unsafe { native!(0x2a2444, actor) } != 0 {
        &TERRAIN_COMMANDS
    } else {
        core::ptr::null()
    }
}

pub(super) fn cut(actor: u32) -> u32 {
    if actor == OWNER.load(Relaxed) {
        CUT.load(Relaxed)
    } else {
        0
    }
}

pub(super) fn hud_state(actor: u32) -> (u32, u32, u32, bool) {
    let tick = (f32::from_bits(HUD_CLOCK.load(Relaxed)) * 0.5) as u32;
    let flash = 30 - libm::ceilf(0.5 * f32::from_bits(CUT_FLASH.load(Relaxed))) as u32;
    (
        cut(actor),
        tick,
        flash,
        actor == OWNER.load(Relaxed) && FULL_TIME.load(Relaxed) != 0,
    )
}

unsafe fn gain_cut(actor: u32, amount: u32) {
    let scale = match unsafe { action::ChargeSkill::equipped(actor) } {
        action::ChargeSkill::Focus => 1.2,
        action::ChargeSkill::Slow => 0.8,
        action::ChargeSkill::Normal => 1.,
    };
    add_cut((amount as f32 * program::CUT_FACTOR * scale) as u32);
}

fn add_cut(gain: u32) {
    if let Ok(old) = CUT.try_update(Relaxed, Relaxed, |points| {
        Some((points + gain).min(program::CUT_MAX))
    }) && old < program::CUT_MAX
        && old + gain >= program::CUT_MAX
    {
        CUT_FLASH.store(60f32.to_bits(), Relaxed);
    }
}

#[derive(Default)]
pub(super) struct Battle {
    slot: Slot,
    equipment: u32,
    cursor: Option<Cursor>,
    pending_blade: Option<u16>,
    counter_strikes: [Option<(u16, f32)>; 7],
    packed: u16,
    audio: Clock,
    trail: crate::trail::History,
    motion_fx: mhfz_sdk::effects::MotionClock,
    stab_fx: Option<fx::Stab>,
    sprint: mhfz_sdk::sprint::Sprint,
    sprint_buffer: f32,
    spirit_hold: Option<f32>,
    attack_direction: DeferredAttack<(i16, bool)>,
    evade_yaw: Option<u16>,
    charge: f32,
    charge_limit: f32,
    dash_slash: Option<fx::DashSlash>,
    dash_charge_effect: Option<fx::DashCharge>,
    poise: bool,
    discharge_lead: u16,
    discharge_frame: f32,
    discharge_yaw: u16,
    counter_yaw: Option<u16>,
    thrust_released: bool,
    side_sample: i16,
    side_turn: i16,
    roll_command: Option<u16>,
    deflected: bool,
    guard_follow: Option<(u8, f32)>,
    guard_protection: Option<mhfz_sdk::combat::GuardSuccessProtection>,
    ground_clock: f32,
    ground_sound_frames: f32,
}

fn is_sprinting(state: u8) -> bool {
    matches!(state, SPRINT | 71 | 82)
}

unsafe fn configure_movement(actor: u32, state: u8) {
    unsafe {
        native!(0x282fd8, actor, 0, u32::from(!is_sprinting(state)), 0);
        if state == BRAKE {
            movement::keep_upright(actor);
        }
    }
}

// 8172C2D4: straight ahead, straight behind and neutral do not turn the hunter.
fn side(yaw: i16) -> i16 {
    if yaw == i16::MIN { 0 } else { yaw.signum() }
}

fn discharge_state(spirit: i32, chain: u16) -> u8 {
    54 + 3 * chain as u8 + u8::from(spirit >= 75) + u8::from(spirit >= 100)
}

// GU w07 1199114 maps X+A but omits 27CA28's shoulder chord.
fn attack_command(input: &Input, shoulder_chord: bool) -> Option<u16> {
    if input.weapon_command(1) || shoulder_chord {
        Some(CMD_EVADE_SLASH)
    } else if input.weapon_command(0) {
        Some(CMD_X)
    } else if input.weapon_command(2) {
        Some(CMD_A)
    } else {
        None
    }
}

unsafe fn relative(actor: u32, input: &Input) -> i16 {
    if input.stick_strength < STICK_DEADZONE {
        return 0;
    }
    unsafe { movement::command_stick_yaw(actor).unwrap_or(0) as i16 }
}

unsafe fn spirit(actor: u32) -> i32 {
    unsafe { read(actor, 10112) }
}

// Route all spirit changes through GU to retain its skill and gauge rules.
unsafe fn change_spirit(actor: u32, amount: i32) {
    unsafe {
        native!(0x2a309c, actor, amount as u32, 0);
    }
}

unsafe fn clear_blade_color(actor: u32) {
    unsafe {
        write(actor, 13104, 0u32);
        write(actor, 13100, 0f32);
    }
}

fn dash_charge_limit(skill: action::ChargeSkill) -> f32 {
    // 811F8EEA adjusts the integer base before dividing into 30 Hz ticks.
    let base = program::CHARGE_TICKS;
    let adjusted = match skill {
        action::ChargeSkill::Focus => base * 8 / 10,
        action::ChargeSkill::Slow => base * 12 / 10,
        action::ChargeSkill::Normal => base,
    };
    (2 * (adjusted / 2)) as f32
}

impl Battle {
    unsafe fn commands(&mut self, actor: u32, input: &Input, dt: f32, braking: bool) -> u32 {
        unsafe {
            let mut bits = 1u32; // unconditional branches are tested by their eligibility predicate
            let yaw = relative(actor, input);
            if input.command(3) && read::<f32>(actor, 5088) >= 150. {
                bits |= 1 << 1;
            }
            let sprint = self.sprint.update(input, dt);
            if braking || input.stick_strength < STICK_DEADZONE {
                // The brake exit only accepts a fresh second push.
                self.sprint_buffer = 0.;
            } else if sprint {
                self.sprint_buffer = 12.;
            } else {
                self.sprint_buffer = (self.sprint_buffer - dt).max(0.);
            }
            if (sprint || self.sprint_buffer > 0.) && read::<f32>(actor, 5088) > 0. {
                bits |= 1 << CMD_SPRINT;
            }
            let shoulder_chord = attack_chord_with_shoulder(actor);
            let attack = attack_command(input, shoulder_chord);
            if let Some(command) = attack {
                bits |= 1 << command | 1 << 20;
            }
            let resolved = match attack {
                Some(CMD_X) => PadButton::X as u16,
                Some(CMD_A) => PadButton::A as u16,
                _ => 0,
            };
            let (attack_yaw, directed) = self.attack_direction.sample(
                actor,
                resolved,
                (yaw, input.stick_strength >= STICK_DEADZONE),
            );
            let shoulder_held = input.command(27);
            let chord = attack == Some(CMD_EVADE_SLASH);
            if chord {
                if yaw.unsigned_abs() > 0x6000 {
                    bits |= 1 << CMD_EVADE_BACK;
                } else if yaw > 0x2000 {
                    bits |= 1 << CMD_EVADE_RIGHT;
                } else if yaw < -0x2000 {
                    bits |= 1 << CMD_EVADE_LEFT;
                }
            } else if attack == Some(CMD_X) {
                if directed {
                    bits |= 1 << CMD_STEP_X;
                }
            } else if attack == Some(CMD_A) {
                let (attack_yaw, directed) = if movement::ground_idle(action::current(actor)) {
                    (attack_yaw, directed)
                } else {
                    (yaw, input.stick_strength >= STICK_DEADZONE)
                };
                if directed {
                    bits |= 1 << 11;
                }
                if (-0x6000..-0x2000).contains(&attack_yaw) {
                    bits |= 1 << 12;
                }
                if (0x2001..=0x6000).contains(&attack_yaw) {
                    bits |= 1 << 13;
                }
            }
            if shoulder_chord || (chord && shoulder_held) {
                self.spirit_hold = None;
            } else if input.command(70) {
                self.spirit_hold = Some(0.);
            }
            if let Some(held) = self.spirit_hold.as_mut() {
                if shoulder_held {
                    *held += dt;
                    if *held >= 28. {
                        let (group, slot) = action::current(actor);
                        // 811F1A4A falls back to Spirit when the move has no discharge row.
                        let discharge = spirit(actor) >= 50
                            && action::custom_id(group, slot).is_none_or(program::allows_discharge);
                        bits |= 1 << if discharge { CMD_DISCHARGE } else { CMD_SPIRIT };
                        self.spirit_hold = None;
                    }
                } else {
                    bits |= 1 << CMD_SPIRIT;
                    self.spirit_hold = None;
                }
            }
            if !shoulder_held {
                bits |= 1 << 19;
            }
            if input.auxiliary_pressed != 0 {
                bits |= 1 << CMD_PARRY;
            }
            // 2A79CC masks the filtered press down to the dash shoulder when
            // GU's dash flag is set. Its gameplay snapshot still has Special.
            let (group, slot) = action::current(actor);
            let sprint_special = action::custom_id(group, slot).is_some_and(is_sprinting)
                && read::<u32>(actor, 10096) & 1 != 0
                && read::<u32>(actor, 5124)
                    & u32::from(mhgu_sdk::weapon::style::input::special_attack_mask() | 0x1000)
                    != 0;
            if input.command(8) || sprint_special {
                bits |= 1 << CMD_RELEASE;
            }
            bits
        }
    }

    pub(super) fn clear_action_effects(&mut self) {
        self.dash_charge_effect = None;
        self.dash_slash = None;
        self.stab_fx = None;
        self.ground_clock = 0.;
        self.ground_sound_frames = 30.;
    }

    fn clear_action(&mut self) {
        self.clear_action_effects();
        self.motion_fx.seek(0, 0.);
        self.cursor = None;
        self.guard_follow = None;
        self.guard_protection = None;
        GUARD_FRAME.store(0, Relaxed);
        clear_guard_block();
        self.deflected = false;
        self.thrust_released = false;
        self.counter_yaw = None;
        self.counter_strikes.fill(None);
        self.side_turn = 0;
        self.evade_yaw = None;
        self.poise = false;
        instant::reset(self.slot);
        release::disarm(self.slot);
        STRIKE.store(0, Relaxed);
    }

    unsafe fn finish(&mut self, actor: u32) {
        self.clear_action();
        self.sprint.set_resume(false);
        unsafe {
            native!(0x2b6e5c, actor);
        }
    }

    unsafe fn begin(&mut self, actor: u32, state: u8) -> bool {
        unsafe { self.begin_facing(actor, state, None) }
    }

    unsafe fn begin_parry_success(&mut self, actor: u32, state: u8, input: &Input) {
        unsafe {
            // GU can resolve a tap on the same tick as the transition.
            let attack = attack_command(input, attack_chord_with_shoulder(actor));
            if !self.begin(actor, state) {
                return;
            }
            if state == 80 {
                gain_cut(actor, program::GUARD_GAIN);
            }
            // Both success clips buffer X/A from frame 0 and aim at execution.
            if let Some(command @ (CMD_X | CMD_A)) = attack
                && let Some(cursor) = &mut self.cursor
            {
                cursor.branch(1 << command, |id| id == 6);
            }
        }
    }

    unsafe fn begin_facing(&mut self, actor: u32, state: u8, facing: Option<u16>) -> bool {
        unsafe {
            if !program::ACTIONS.contains(state) {
                return false;
            }
            let discharge_yaw = if (54..=65).contains(&state) {
                let facing = read::<u16>(actor, 4076);
                let direction = movement::attack_turn_yaw(actor).unwrap_or(0) as i16;
                facing.wrapping_add_signed(-0x1000 * side(direction))
            } else {
                0
            };
            if !action::accept_custom_start(actor, state) {
                return false;
            }
            if matches!(state, 76 | 83 | 84) {
                CUT.store(0, Relaxed);
                CUT_FLASH.store(0, Relaxed);
            }
            if state != 81 && let Some(yaw) = facing {
                movement::set_facing(actor, yaw);
            }
            if (54..=65).contains(&state) {
                // 811F2206 applies one signed 1/16-turn to the pre-transition facing.
                self.discharge_yaw = discharge_yaw;
                self.select_discharge_lead(actor);
                change_spirit(actor, -spirit(actor));
            }
            let charged_slash = state == 72 && self.dash_charge_ready();
            if charged_slash {
                change_spirit(actor, -program::DASH_COST);
            }
            self.clear_action();
            if state == 81 {
                self.counter_yaw = facing;
            }
            if state == 72 {
                self.dash_slash = Some(fx::DashSlash::new(self.slot, charged_slash));
            }
            if state == instant::ACTION {
                instant::begin(self.slot, actor);
            }
            self.sprint.set_resume(false);
            self.cursor = Some(program::cursor(state));
            self.charge = if state == 47 { 2. } else { 0. };
            self.side_sample = if matches!(state, 33 | 37 | 41 | 67) {
                -1
            } else {
                1
            };
            if matches!(state, 47 | 71 | 82) {
                let skill = action::ChargeSkill::equipped(actor);
                self.charge_limit = if state == 47 {
                    2. * match skill {
                        action::ChargeSkill::Focus => 50.,
                        action::ChargeSkill::Slow => 75.,
                        action::ChargeSkill::Normal => 60.,
                    }
                } else {
                    dash_charge_limit(skill)
                };
            }
            write(actor, 5, 1u8);
            write(actor, BLADE_CONTACT + 176, 0u32);
            configure_movement(actor, state);
            if native!(0x2a2444, actor) == 0 {
                native!(0x2a264c, actor, 1);
            } else {
                native!(0x2a2560, actor, 1);
            }
            if is_sprinting(state) {
                native!(0x283238, actor, 0, 0x1180, 0);
                native!(0x2e9b7c, actor, 2000, 0);
                native!(0x2a25a8, actor, 1);
                movement::set_facing(actor, mhfz_sdk::weapon::ground_facing(actor));
                self.sprint_buffer = 0.;
                self.spirit_hold = None;
            }
            if let Some(yaw) = self.counter_yaw {
                movement::set_facing(actor, yaw);
                // Refresh GU's model rotation before clip 1452 samples its start pose.
                native!(0x53a9fc, actor);
            }
            self.play_step(actor);
            if (54..=65).contains(&state) {
                fx::spirit_flash(actor, false);
            }
            true
        }
    }

    unsafe fn activate_art(&mut self, actor: u32) -> bool {
        unsafe {
            if !action::activate_hunter_art(actor) {
                return false;
            }
            self.clear_action();
            self.spirit_hold = None;
            self.sprint_buffer = 0.;
            self.sprint.set_resume(false);
            true
        }
    }

    unsafe fn play_step(&mut self, actor: u32) {
        unsafe {
            let Some(c) = &mut self.cursor else { return };
            if let Some(step) = program::step(c.state, c.time.step, self.discharge_lead) {
                if step.op == 2 {
                    if self.slot != LOCAL {
                        return;
                    }
                    let next = match step.clip {
                        103 => 34,
                        104 => 38,
                        105 => 42,
                        106 => 69,
                        id => id as u8,
                    };
                    let heading = if matches!(step.clip, 103..=106) {
                        self.side_turn
                    } else {
                        0
                    };
                    if self.begin(actor, next) && heading != 0 {
                        movement::turn(actor, (heading * -8192) as u16);
                    }
                    return;
                } else if matches!(step.op, 3..=5)
                    && let Some(packed) = motion::play(
                        actor,
                        if c.state == 12 && step.clip == 1401 {
                            1460
                        } else {
                            step.clip
                        },
                        step.start,
                        step.blend,
                    )
                {
                    self.packed = packed;
                    self.pending_blade = None;
                    self.motion_fx.seek(step.clip, f32::from(step.start));
                    if (54..=65).contains(&c.state) {
                        movement::set_facing(actor, self.discharge_yaw);
                    }
                    if step.clip == 1437 {
                        self.discharge_frame = -1.;
                    }
                    c.time.cycles = 0;
                    c.time.frame = f32::from(step.start);
                    c.time.blend = mhfz_sdk::action::blend_ticks(step.blend);
                    sound::update(
                        &mut self.audio,
                        actor,
                        Some(step.clip),
                        c.time.frame,
                        Some(c.time.frame),
                    );
                    self.events(actor);
                    return;
                }
            }
            if self.slot == LOCAL {
                self.finish(actor);
            } else {
                self.cursor = None;
            }
        }
    }

    unsafe fn events(&mut self, actor: u32) {
        unsafe {
            while let Some(c) = &mut self.cursor
                && let Some((kind, param, late)) = c.next_event()
            {
                if self.slot != LOCAL && !matches!(kind, 1 | 2 | 3 | 10 | 17 | 20..=26) {
                    continue;
                }
                let frames = (2. * f32::from(param) - late).max(0.);
                match kind {
                    1 => {
                        native!(
                            0x282fd8,
                            actor,
                            u32::from(param & 2),
                            u32::from(param & 1),
                            0
                        );
                    }
                    2 => {
                        native!(0x2a2560, actor, u32::from(param != 0));
                    }
                    3 => movement::turn(actor, param),
                    4 => {
                        self.poise = false;
                        write(actor, 10288, frames);
                    }
                    5 => self.poise = true,
                    6 if matches!(c.state, 79 | 80) => {
                        self.guard_protection =
                            Some(mhfz_sdk::combat::GuardSuccessProtection::set(
                                read::<f32>(actor, 28),
                                frames,
                            ));
                    }
                    6 => movement::set_evade_invulnerability(actor, frames),
                    7 => movement::set_evade_invulnerability(
                        actor,
                        frames + evade_bonus_frames(actor),
                    ),
                    8 => {
                        movement::set_evade_invulnerability(
                            actor,
                            (GU_EVADE_BASE_FRAMES + evade_bonus_frames(actor) - late).max(0.),
                        );
                        movement::record_drawn_evade(actor, movement::DrawnEvade::Step);
                    }
                    10 => {
                        let active = match param {
                            3 => true,
                            2 => mhfz_sdk::combat::guard_bonus_frames(actor) >= 2,
                            1 => mhfz_sdk::combat::guard_bonus_frames(actor) >= 4,
                            _ => false,
                        };
                        if active {
                            native!(0x283238, actor, 0, 16, 0);
                        } else {
                            native!(0x28321c, actor, 0, 16, 0);
                        }
                    }
                    // The registry clears the accepted GU recoil on transition.
                    // Drop its saved impact as FZ 8182A760 starts a new guard.
                    11 => fx::clear_impact(),
                    12 => stamina(actor, -150., false),
                    13..=16 => {
                        let cost: i32 = match kind {
                            13 => 15,
                            14 => 20,
                            _ => 25,
                        };
                        change_spirit(actor, -cost);
                    }
                    // Rows with a clip-relative start wait on the playhead.
                    // GU's collision clock can run ahead of it during a swing.
                    17 if c.state == COUNTER_THRUST => {
                        if let Some(pending) = self.counter_strikes.iter_mut().find(|s| s.is_none()) {
                            *pending = Some((param, c.time.frame - late));
                        }
                    }
                    17 if program::strike(param).is_some_and(|row| row.start != 0) => {
                        self.pending_blade = Some(param);
                    }
                    17 => strike(self.slot, actor, param, c.time.frame, late),
                    // FZ 817C426E marks a fade attack. Its extra protection
                    // and attack bonus still require Frontier equipment.
                    18 => movement::record_drawn_evade(actor, movement::DrawnEvade::Step),
                    19 => mhfz_sdk::feedback::camera(actor, param),
                    20 | 21 => self.trail.start(self.slot, actor, frames, kind == 21),
                    22 | 23 => fx::spirit_flash(actor, kind == 23),
                    24 => {
                        fx::joint(actor, 1, 0);
                        sound::weapon(actor, 12);
                    }
                    25 => release::arm(self.slot, c.state),
                    26 => fx::parry(actor),
                    _ => {}
                }
            }
            if let (Some(id), Some(c)) = (self.pending_blade, &self.cursor)
                && let Some(row) = program::strike(id)
                && c.time.blend <= 0.
                && c.time.frame >= f32::from(row.start)
            {
                self.pending_blade = None;
                strike(self.slot, actor, id, c.time.frame, 0.);
            }
        }
    }

    unsafe fn evade(&mut self, actor: u32, yaw: u16) -> bool {
        if !unsafe { motion::ROLL.enter(actor, yaw) } {
            return false;
        }
        self.clear_action();
        true
    }

    unsafe fn branch(&mut self, actor: u32, input: &Input, id: u16) -> bool {
        unsafe {
            let gauge = spirit(actor);
            let yaw = relative(actor, input);

            let to = match id {
                0..=84 => id as u8,
                85 => return self.evade(actor, self.evade_yaw.unwrap_or(yaw as u16)),
                86 => SPRINT,
                87 => 47,
                88 => 4,
                89 => 20,
                90 => 24,
                91 => 32,
                92 => {
                    if gauge >= 15 {
                        7
                    } else {
                        18
                    }
                }
                93 => {
                    if gauge >= 15 {
                        28
                    } else {
                        29
                    }
                }
                94 => 8,
                95 => 45,
                96 => 27,
                97 => 9,
                98 => 10,
                99 => 46,
                100 => 23,
                101 => 15,
                102 => 70,
                107..=110 => discharge_state(gauge, id - 107),
                111 => program::release(cut(actor)),
                112 => instant::ACTION,
                113 => 78,
                _ => return false,
            };
            let offset = match id {
                112 => (yaw as u16).wrapping_neg(),
                // 811D5188 turns one 1/16 turn toward the stick when a buffered
                // branch executes. The counter thrust takes that single 22.5
                // degree step, the same adjustment as the great sword's release.
                81 | 87..=102 | 113 => (side(yaw) * -4096) as u16,
                _ => 0,
            };
            let facing = (offset != 0).then(|| read::<u16>(actor, 4076).wrapping_add(offset));
            self.begin_facing(actor, to, facing)
        }
    }

    fn select_discharge_lead(&mut self, actor: u32) {
        unsafe {
            self.discharge_lead = if native!(0x2a2444, actor) == 0 {
                1447
            } else {
                match self.cursor.as_ref().map(|c| c.state) {
                    None => 1443,
                    Some(7 | 18 | 28..=31) => 1441,
                    Some(9 | 27 | 45) => 1442,
                    Some(10 | 20 | 32) => 1446,
                    _ => 0,
                }
            };
        }
    }

    unsafe fn discharge_hits(&mut self, actor: u32, state: u8, clip: u16, frame: f32) {
        unsafe {
            if (54..=65).contains(&state) && clip == 1437 {
                movement::set_facing(actor, self.discharge_yaw);
                let last = self.discharge_frame;
                self.discharge_frame = last.max(frame);
                if last < 122. && frame >= 122. {
                    if self.slot == LOCAL {
                        // FZ 811F5D0A and 811F5D12 issue the two independent requests.
                        let preset = u16::from(((state - 54) / 3).saturating_sub(1));
                        crate::sound::PAD.play(actor, preset);
                        mhfz_sdk::feedback::camera(actor, preset);
                    }
                    strike(
                        self.slot,
                        actor,
                        203 + u16::from((state - 54) / 3),
                        frame,
                        frame - 122.,
                    );
                }
                discharge::frame(self.slot, actor, state, last, frame, self.discharge_yaw);
                if last < 136. && frame >= 136. {
                    self.trail
                        .start(self.slot, actor, (20. - (frame - 136.)).max(0.), true);
                }
            }
        }
    }

    fn dash_charge_ready(&self) -> bool {
        self.cursor.as_ref().is_some_and(|c| c.state == 71) && self.charge >= self.charge_limit
    }

    unsafe fn dash_hit(&self, actor: u32, last: f32, frame: f32) {
        let Some(slash) = &self.dash_slash else {
            return;
        };
        unsafe {
            if last < 2. && frame >= 2. {
                slash.opening(actor);
            }
            if last < 18. && frame >= 18. {
                strike(
                    self.slot,
                    actor,
                    if slash.charged { 249 } else { 248 },
                    frame,
                    frame - 18.,
                );
            }
            if last < 24. && frame >= 24. {
                slash.impact(actor);
            }
        }
    }

    unsafe fn blade_effects(&mut self, actor: u32, state: u8, last: f32, frame: f32) {
        unsafe {
            if state == 71 && self.charge >= self.charge_limit {
                self.dash_charge_effect
                    .get_or_insert_with(|| fx::DashCharge::new(self.slot))
                    .update(actor);
            }
            if read::<f32>(actor, 1268) > 0. {
                return;
            }
            let (start, end) = match state {
                48..=50 => (16u16, 16),
                // The counter's family 108:5 shares the strong thrust window.
                51..=53 | 81 => (36, 60),
                _ => return,
            };
            for (index, tick) in (start..=end).step_by(2).enumerate() {
                let at = f32::from(tick);
                if !(last < at && at <= frame) {
                    continue;
                }
                self.stab_fx
                    .get_or_insert_with(|| fx::Stab::new(self.slot))
                    .pulse(actor, state >= 51, state == 81, index);
            }
        }
    }

    unsafe fn dash_ground(&mut self, actor: u32, state: u8, sample: MotionFrame, dt: f32) {
        if !matches!(state, 71 | 82) || dt <= 0. {
            return;
        }
        self.ground_clock = (self.ground_clock + dt) % 4.;
        self.ground_sound_frames += dt;
        let charged = state == 71 && self.charge >= self.charge_limit;
        // The uncharged phase requires the clip to pass frame 28 outside a blend.
        if (charged || (sample.blend <= 0. && sample.frame >= 28.))
            && self.ground_clock < dt
            && unsafe { fx::dash_ground(actor, charged, self.ground_sound_frames > 30.) }
        {
            self.ground_sound_frames = 0.;
        }
    }

    unsafe fn advance_step(
        &mut self,
        actor: u32,
        step: mhfz_sdk::action::Step,
        sample: MotionFrame,
        wrapped: bool,
    ) -> bool {
        unsafe {
            let c = self.cursor.as_mut().unwrap();
            if step.complete(c.time, sample, wrapped) {
                c.time.step += 1;
                self.play_step(actor);
                return true;
            }
            false
        }
    }

    pub(super) fn peer(slot: Slot) -> Self {
        Self {
            slot,
            ..Default::default()
        }
    }

    pub(super) unsafe fn submit_counter_strike(&mut self, actor: u32) {
        let Some((id, start)) = self.counter_strikes[0] else {
            return;
        };
        if unsafe { action::current(actor) } != (action::GROUP, action::slot(COUNTER_THRUST))
            || unsafe { action::waiting_to_start(actor) }
            || unsafe { read::<i16>(actor, 5078) } <= 0
        {
            self.counter_strikes.fill(None);
            return;
        }
        self.counter_strikes[0] = None;
        self.counter_strikes.rotate_left(1);
        if let Some(row) = program::strike(id) {
            let frame = unsafe { MotionFrame::sample(actor) }.frame;
            let window = HitWindow {
                delay: 0.,
                duration: (start + f32::from(row.duration) - frame).max(1.),
            };
            // The seven strikes share one native blade slot. Give each queued
            // strike a collision pass before the next one replaces its serial.
            unsafe { submit_blade(self.slot, actor, id, row, window) };
        }
    }

    // 1FF308 has already applied the sender's position, facing and accepted action.
    // Only the sender chooses the next action and consumes inputs, gauges and skills.
    pub(super) unsafe fn play_received(&mut self, actor: u32, state: u8) {
        unsafe {
            self.trail.tick(actor, read::<f32>(actor, 28).max(0.));
            if read::<u8>(actor, 5) == 0 {
                self.counter_strikes.fill(None);
                clear_blade_color(actor);
                instant::reset(self.slot);
                release::disarm(self.slot);
                let (previous_group, previous_slot) = action::previous(actor);
                if self.cursor.as_ref().map(|c| c.state)
                    != action::custom_id(previous_group, previous_slot)
                {
                    self.cursor = None;
                }
                if (54..=65).contains(&state) {
                    self.discharge_yaw = read(actor, 4076);
                    self.select_discharge_lead(actor);
                }
                let charged_slash = state == 72 && self.dash_charge_ready();
                if state == 71 {
                    self.charge = 0.;
                    self.charge_limit = dash_charge_limit(action::ChargeSkill::equipped(actor));
                }
                if state == instant::ACTION {
                    instant::begin(self.slot, actor);
                }
                self.clear_action_effects();
                if state == 72 {
                    self.dash_slash = Some(fx::DashSlash::new(self.slot, charged_slash));
                }
                self.cursor = Some(program::cursor(state));
                write(actor, 5, 1u8);
                configure_movement(actor, state);
                if native!(0x2a2444, actor) == 0 {
                    native!(0x2a264c, actor, 1);
                } else {
                    native!(0x2a2560, actor, 1);
                }
                self.play_step(actor);
                if (54..=65).contains(&state) {
                    fx::spirit_flash(actor, false);
                }
                return;
            }
            let Some(c) = self.cursor.as_mut().filter(|c| c.state == state) else {
                return;
            };
            let Some(step) = program::step(state, c.time.step, self.discharge_lead) else {
                return;
            };
            if step.op == 2 || read::<u16>(actor, 1204) != self.packed {
                return;
            }
            let sample = MotionFrame::sample(actor);
            let frame = sample.frame;
            let last = c.time.frame;
            let wrapped = c.time.observe(frame, sample.blend * 0.5);
            let dt = read::<f32>(actor, 28).max(0.);
            self.dash_ground(actor, state, sample, dt);
            if state == 71 {
                self.charge += dt;
            }
            sound::update(&mut self.audio, actor, Some(step.clip), frame, None);
            self.events(actor);
            fx::motion_events(
                &mut self.motion_fx,
                actor,
                self.slot,
                &mut self.trail,
                step.clip,
                sample,
            );
            self.discharge_hits(actor, state, step.clip, frame);
            self.blade_effects(actor, state, last, frame);
            self.dash_hit(actor, last, frame);
            self.advance_step(actor, step, sample, wrapped);
        }
    }

    unsafe fn advance(&mut self, actor: u32, input: &Input, bits: u32, dt: f32) -> bool {
        unsafe {
            mhfz_sdk::combat::GuardSuccessProtection::update(&mut self.guard_protection, actor, dt);
            let c = self.cursor.as_ref().unwrap();
            let state = c.state;
            let Some(step) = program::step(state, c.time.step, self.discharge_lead) else {
                self.finish(actor);
                return true;
            };
            if step.op == 2 {
                // GU can defer the transition during hitstop. Keep the selected
                // follow-up and the saved turn until it accepts the transition.
                self.play_step(actor);
                return true;
            }
            self.deflected |= take_deflection(actor);
            if self.deflected && self.begin(actor, 3) {
                melee::clear_hitstop(actor);
                return true;
            }
            if let Some(yaw) = self.counter_yaw {
                movement::set_facing(actor, yaw);
            }
            let c = self.cursor.as_mut().unwrap();
            let sample = MotionFrame::sample(actor);
            let frame = sample.frame;
            let last = c.time.frame;
            let wrapped = c.time.observe(frame, sample.blend * 0.5);
            sound::update(&mut self.audio, actor, Some(step.clip), frame, None);
            if matches!(state, 48 | 50 | 51 | 53) && read::<f32>(actor, 1268) <= 0. {
                // 824EDE3C/64: turn 1024 units per FZ tick for eight motion frames.
                let start = if state >= 51 { 12. } else { 0. };
                let ticks = |f: f32| ((f - start).clamp(0., 8.) * 512.) as u16;
                let angle = ticks(frame).saturating_sub(ticks(last));
                movement::turn(
                    actor,
                    if matches!(state, 48 | 51) {
                        angle
                    } else {
                        angle.wrapping_neg()
                    },
                );
            }
            self.events(actor);
            fx::motion_events(
                &mut self.motion_fx,
                actor,
                self.slot,
                &mut self.trail,
                step.clip,
                sample,
            );
            self.discharge_hits(actor, state, step.clip, frame);
            if self.poise {
                write(actor, 10288, read::<f32>(actor, 10288).max(8.));
            }
            let gauge = spirit(actor);
            let enough = read::<f32>(actor, 5088) >= 150.;
            let eligible = |id| match id {
                0 | 6 => true,
                2 => enough,
                3 => gauge >= 20,
                4 => gauge >= 25,
                5 => gauge >= 50,
                9 => cut(actor) > 0,
                _ => false,
            };
            self.dash_ground(actor, state, sample, dt);
            let c = self.cursor.as_mut().unwrap();
            if (is_sprinting(state) || state == BRAKE || c.art_window(eligible))
                && self.activate_art(actor)
            {
                return true;
            }
            if is_sprinting(state) && bits & (1 << CMD_RELEASE) != 0 && cut(actor) > 0 {
                return self.begin(actor, program::release(cut(actor)));
            }
            if matches!(state, 71 | 82) {
                if input.stick_strength < STICK_DEADZONE || read::<f32>(actor, 5088) <= 0. {
                    return self.begin(actor, 72);
                }
                if bits & (1 << 1) != 0 && motion::ROLL.enter(actor, 0) {
                    self.clear_action();
                    return true;
                }
                if bits & (1 << 19) != 0 {
                    return self.begin(actor, 72);
                }
            }
            let c = self.cursor.as_mut().unwrap();
            let next = c.branch(bits, eligible);
            if c.pending_action() == Some(85) {
                self.evade_yaw
                    .get_or_insert_with(|| relative(actor, input) as u16);
            } else {
                self.evade_yaw = None;
            }
            if let Some(next) = next
                && self.branch(actor, input, next)
            {
                return true;
            }
            if state == SPRINT {
                if bits & (1 << CMD_PARRY) != 0 {
                    return self.begin(actor, 78);
                }
                if input.command(27) {
                    return self.begin(actor, if gauge >= program::DASH_COST { 71 } else { 82 });
                }
                // 817D3974 calls the w07 sprint dispatcher (811FA7A2)
                // once clip 1409 passes the weapon's 817332DA gate.
                if frame >= 30. && read::<f32>(actor, 1268) <= 0. {
                    if bits & (1 << CMD_X) != 0 {
                        return self.begin(actor, 0);
                    }
                    if bits & (1 << CMD_A) != 0 {
                        return self.begin(actor, 20);
                    }
                }
                if input.command(13) {
                    return action::transition_to(actor, 1, 2);
                }
                if bits & (1 << 1) != 0 {
                    // The w07 sprint dispatcher (811FA7A2) selects the common forward roll.
                    return self.evade(actor, 0);
                }
            }
            if is_sprinting(state) {
                let has_direction = movement::steer(actor);
                if state == SPRINT
                    && sprint::can_brake(frame, self.cursor.as_ref().unwrap().time.cycles)
                    && (!has_direction || read::<f32>(actor, 5088) <= 0.)
                {
                    return self.begin(actor, BRAKE);
                }
                if dt > 0. {
                    movement::drain_running_stamina(actor);
                }
            }
            if state == 47 {
                self.thrust_released |=
                    !a_held(actor) || gauge < 100 || self.charge >= self.charge_limit;
                if self.thrust_released && frame >= 30. {
                    let direction = side(relative(actor, input)) + 1;
                    let base = if self.charge >= self.charge_limit {
                        51
                    } else {
                        48
                    };
                    return self.begin(actor, base + direction as u8);
                }
            }
            if !self.thrust_released {
                self.charge += dt;
            }
            self.blade_effects(actor, state, last, frame);
            self.dash_hit(actor, last, frame);
            if self.advance_step(actor, step, sample, wrapped) {
                if state == BRAKE
                    && bits & (1 << CMD_SPRINT) != 0
                    && self.cursor.is_none()
                    && sprint::can_restart(actor)
                {
                    self.begin(actor, SPRINT);
                }
            } else if matches!(state, 33 | 35 | 37 | 39 | 41 | 43 | 67 | 68) {
                let sample = side(relative(actor, input));
                if sample != self.side_sample {
                    self.side_turn = sample;
                    self.side_sample = sample;
                }
            }
            true
        }
    }

    unsafe fn after_roll(&mut self, actor: u32, input: &Input, bits: u32) -> bool {
        unsafe {
            let frame = read::<f32>(actor, 1280);
            let can_execute = frame >= ROLL_EXECUTE_FRAME;
            if self.roll_command.is_none() && frame >= ROLL_INPUT_FRAME {
                // All follow-ups share the first accepted input (FZ 811FA9FE).
                self.roll_command = [CMD_SPRINT, CMD_X, CMD_A, CMD_PARRY, CMD_RELEASE]
                    .into_iter()
                    .find(|&cmd| {
                        bits & (1 << cmd) != 0
                            && match cmd {
                                CMD_PARRY => can_execute,
                                CMD_RELEASE => cut(actor) > 0,
                                _ => true,
                            }
                    });
            }
            if can_execute {
                match self.roll_command {
                    Some(CMD_SPRINT) => return self.begin(actor, SPRINT),
                    Some(cmd @ (CMD_X | CMD_A)) => {
                        let offset = side(relative(actor, input)) * -4096;
                        let facing = read::<u16>(actor, 4076).wrapping_add_signed(offset);
                        let state = if cmd == CMD_X { 0 } else { 20 };
                        return self.begin_facing(actor, state, Some(facing));
                    }
                    Some(CMD_PARRY) => return self.begin(actor, 78),
                    Some(CMD_RELEASE) if cut(actor) > 0 => {
                        return self.begin(actor, program::release(cut(actor)));
                    }
                    _ => {}
                }
            }
            // GU handles movement and terrain.
            false
        }
    }

    unsafe fn tick(&mut self, actor: u32, input: &Input) -> bool {
        unsafe {
            clear_blade_color(actor);
            let dt = read::<f32>(actor, 28).max(0.);
            let clock = (f32::from_bits(HUD_CLOCK.load(Relaxed)) + dt) % 120.;
            HUD_CLOCK.store(clock.to_bits(), Relaxed);
            let flash = (f32::from_bits(CUT_FLASH.load(Relaxed)) - dt).max(0.);
            CUT_FLASH.store(flash.to_bits(), Relaxed);
            let left = (f32::from_bits(FULL_TIME.load(Relaxed)) - dt).max(0.);
            FULL_TIME.store(left.to_bits(), Relaxed);
            self.trail.tick(actor, dt);
            let current = action::current(actor);
            let rolling = current == (1, 6);
            let roll_active = rolling && read::<u8>(actor, 5) != 0;
            if !rolling {
                motion::ROLL.clear();
            }
            if !roll_active {
                self.roll_command = None;
            }
            let custom = action::custom_id(current.0, current.1);
            let drawn = native!(0x2a2444, actor) != 0;
            if read::<i16>(actor, 5078) <= 0 {
                CUT.store(0, Relaxed);
                CUT_FLASH.store(0, Relaxed);
            }
            if let Some(c) = &self.cursor
                && c.state == 78
            {
                if self.guard_follow.is_none()
                    && let Some(contact) = take_guard_block(actor)
                {
                    let frame = f32::from_bits(GUARD_FRAME.swap(0, Relaxed)).max(c.time.frame);
                    if frame < 36. {
                        crate::sound::PAD.play(actor, 0);
                        self.guard_follow = Some((
                            if matches!(contact, guard::Contact::Monster) {
                                80
                            } else {
                                79
                            },
                            (8. - frame).max(0.),
                        ));
                    }
                } else if let Some((_, wait)) = &mut self.guard_follow {
                    *wait = (*wait - dt).max(0.);
                }
                if let Some((dest, wait)) = self.guard_follow {
                    if current != (action::GROUP, action::slot(78)) {
                        self.guard_follow = None;
                    } else {
                        if wait <= 0. {
                            self.begin_parry_success(actor, dest, input);
                        }
                        return true;
                    }
                }
            }
            if matches!(current, (action::GROUP, 51..=62 | 90)) {
                // The retail art phases own input and their native contacts.
                if self.cursor.is_some() {
                    self.clear_action();
                }
                self.spirit_hold = None;
                self.sprint_buffer = 0.;
                self.sprint.set_resume(false);
                return false;
            }
            let bits = self.commands(actor, input, dt, custom == Some(BRAKE));
            if let Some(state) = custom {
                if self.cursor.as_ref().is_some_and(|c| c.state == state)
                    && read::<u16>(actor, 1204) == self.packed
                    && read::<u8>(actor, 5) != 0
                {
                    return self.advance(actor, input, bits, dt);
                }
                return self.begin(actor, state);
            }
            let was_sprinting = self.cursor.as_ref().is_some_and(|c| is_sprinting(c.state));
            if self.cursor.is_some() {
                self.clear_action();
            }
            let clip = motion::source_clip(actor, read(actor, 1204));
            let sample = MotionFrame::sample(actor);
            sound::update(&mut self.audio, actor, clip, sample.frame, None);
            if let Some(clip) = clip {
                fx::motion_events(
                    &mut self.motion_fx,
                    actor,
                    self.slot,
                    &mut self.trail,
                    clip,
                    sample,
                );
            } else {
                self.motion_fx.seek(0, 0.);
            }
            if roll_active && drawn {
                return self.after_roll(actor, input, bits);
            }
            if let Some(state) =
                mhfz_sdk::combat::knockback_recovery(actor, current, drawn, input, [75, 74])
            {
                return self.begin(actor, state);
            }
            let ground = movement::ground_idle(current)
                || (matches!(current.0, 1 | 2)
                    && read::<u8>(actor, 5) != 0
                    && matches!(native!(0x53a058, actor), 5001 | 5004));
            self.sprint
                .on_native(actor, current, ground, drawn, was_sprinting);
            if ground && self.activate_art(actor) {
                return true;
            }
            // FZ 811FA176 also accepts draw-parry from weapon-down movement.
            if bits & (1 << CMD_PARRY) != 0
                && (ground || (!drawn && movement::sheathed_movement(current)))
            {
                let facing = drawn.then(|| mhfz_sdk::weapon::ground_facing(actor));
                return self.begin_facing(actor, 78, facing);
            }
            if !drawn || !ground {
                return false;
            }
            let resume_sprint = self.sprint.ready(
                native!(0x27e608, actor, 0) > 0,
                read::<f32>(actor, 5088) > 0.,
            );
            let gauge = spirit(actor);
            let state = if bits & (1 << CMD_RELEASE) != 0 && cut(actor) > 0 {
                program::release(cut(actor))
            } else if bits & (1 << CMD_SPRINT) != 0 {
                SPRINT
            } else if bits & (1 << CMD_DISCHARGE) != 0 {
                discharge_state(gauge, 0)
            } else if bits & (1 << CMD_SPIRIT) != 0 {
                if gauge >= 15 { 7 } else { 18 }
            } else if bits & (1 << CMD_EVADE_SLASH) != 0 && enough_evade(actor) {
                32
            } else if bits & (1 << 11) != 0 {
                4
            } else if bits & (1 << CMD_A) != 0 {
                47
            } else if bits & (1 << CMD_X) != 0 {
                if bits & (1 << CMD_STEP_X) != 0 {
                    12
                } else {
                    0
                }
            } else if resume_sprint && bits & (1 << 1) == 0 && !input.command(13) {
                SPRINT
            } else {
                return false;
            };
            self.begin(actor, state)
        }
    }
}

unsafe fn enough_evade(actor: u32) -> bool {
    unsafe { read::<f32>(actor, 5088) >= 150. }
}
unsafe fn a_held(actor: u32) -> bool {
    unsafe { read::<u16>(actor, 5108) & 0x100 != 0 }
}
unsafe fn strike(slot: Slot, actor: u32, id: u16, frame: f32, late: f32) {
    unsafe {
        let Some(row) = program::strike(id) else {
            return;
        };
        let Some(HitWindow { delay, duration }) =
            HitWindow::new(row.start, row.duration, frame, late)
        else {
            return;
        };
        submit_blade(slot, actor, id, row, HitWindow { delay, duration });
    }
}

unsafe fn submit_blade(slot: Slot, actor: u32, id: u16, row: program::Strike, window: HitWindow) {
    let HitWindow { delay, duration } = window;
    unsafe {
        let shape = match row.shape {
            0 => &collision::BLADES[0],
            32 => &collision::BLADES[1],
            33 => &collision::BLADES[2],
            _ => return,
        };
        let Some(shape) = shape.load() else {
            return;
        };
        if shape.rows_in_first_group(3).is_none() {
            return;
        }
        let (group, action_slot) = action::current(actor);
        let state = action::custom_id(group, action_slot);
        let deflectable = matches!(
            state,
            Some(
                0..=2
                | 4
                | 5
                | 8
                | 10
                | 12
                | 17..=22
                | 24..=26
                | 29
                | 31
                | 32
                | 34
                | 38
                | 42
                | 66
                | 69
                | 70,
            )
        );
        let attack = Attack {
            template: collision::BLADE_TEMPLATE,
            power: row.power,
            delay,
            duration,
            flags: 7 | Attack::NO_MOUNT | if deflectable { Attack::DEFLECTABLE } else { 0 },
            shape: shape.as_raw(),
            no_sharpness_cost: 0,
        };
        if attack.submit_with_hitstop(actor, mhfz_sdk::combat::attacker_hitstop(row.source_hitstop)) {
            collision::clear_native_spirit(actor + BLADE_CONTACT);
            if slot == LOCAL {
                STRIKE.store(u32::from(id), Relaxed);
            }
        }
    }
}

static BATTLE: mhgu_sdk::sync::Shared<Option<Battle>> = mhgu_sdk::sync::Shared::new(None);

pub(super) unsafe fn submit_local_counter(actor: u32) {
    if actor == OWNER.load(Relaxed) {
        BATTLE.try_with(|state| {
            if let Some(battle) = state {
                unsafe { battle.submit_counter_strike(actor) };
            }
        });
    }
}

fn reset_session() {
    motion::ROLL.clear();
    release::reset(LOCAL);
    instant::reset(LOCAL);
    discharge::reset(LOCAL);
    fx::clear_impact();
    HUD_CLOCK.store(0, Relaxed);
    CUT_FLASH.store(0, Relaxed);
    FULL_TIME.store(0, Relaxed);
    CUT.store(0, Relaxed);
    STRIKE.store(0, Relaxed);
}

pub(super) unsafe extern "C" fn update(actor: u32, input: &Input) -> u32 {
    BATTLE
        .try_with(|state| unsafe {
            let equipment = read(actor, 5060);
            if state.as_ref().is_none_or(|s| s.equipment != equipment)
                || actor != OWNER.load(Relaxed)
            {
                *state = Some(Battle {
                    equipment,
                    ..Default::default()
                });
                reset_session();
                OWNER.store(actor, Relaxed);
            }
            if state.as_mut().unwrap().tick(actor, input) {
                0
            } else {
                PASS
            }
        })
        .unwrap_or(PASS)
}

pub(super) unsafe extern "C" fn suspend(_actor: u32) {
    BATTLE.try_with(|slot| {
        if let Some(b) = slot {
            b.clear_action();
            *b = Battle {
                equipment: b.equipment,
                ..Default::default()
            };
        }
    });
    motion::ROLL.clear();
    fx::clear_impact();
}

pub(super) unsafe extern "C" fn exit(_actor: u32, _reason: ExitReason) {
    BATTLE.try_with(|slot| *slot = None);
    clear_guard_block();
    reset_session();
    OWNER.store(0, Relaxed);
}

pub(super) unsafe extern "C" fn request(actor: u32, raw: *const ActionRequest) -> u32 {
    unsafe {
        let r = &*raw;
        match r.slot {
            32..=34 | 37..=40 | 42..=47 | 69..=81 => NATIVE_ACTION,
            3 if native!(0x2a2444, actor) == 0 => 19,
            16 | 17 | 20 | 21 if native!(0x2a2444, actor) == 0 => {
                if spirit(actor) >= 15 {
                    30
                } else {
                    31
                }
            }
            _ => PASS,
        }
    }
}

pub(super) unsafe extern "C" fn guard_policy(
    actor: u32,
    result: *mut guard::GuardResult,
) -> guard::Decision {
    unsafe {
        if action::current(actor) != (action::GROUP, action::slot(78)) {
            return guard::Decision::Native;
        }
        if read::<u32>(actor, 9488) & 16 == 0 {
            return guard::Decision::Reject;
        }
        fx::remember_impact(actor);
        result.write(guard::GuardResult {
            invulnerability: mhfz_sdk::combat::PRECISE_GUARD_IMPACT,
            on_block: Some(record_guard),
            ..guard::GuardResult::default()
        });
        guard::Decision::InPlace
    }
}

#[forge::hook(offset = 0x119ed98)]
unsafe fn change_color(actor: u32, delta: u32) -> u32 {
    if crate::local_actor() == Some(actor) {
        unsafe {
            // 119F574 asks for +1 only on Sakura's first qualifying contact.
            if delta == 1 && matches!(action::current(actor), (action::GROUP, 54 | 62)) {
                add_cut(program::CUT_MAX / 2);
            }
            clear_blade_color(actor);
        }
        return 0;
    }
    original!(actor, delta)
}

#[forge::hook(offset = 0x119ed8c)]
unsafe fn set_color(actor: u32, level: u32) -> u32 {
    if crate::local_actor() == Some(actor) {
        return original!(actor, 0);
    }
    original!(actor, level)
}

// w07's virtual at +148 receives the resolved contact after the monster hit.
#[forge::hook(offset = 0x119f574)]
unsafe fn contact(actor: u32, hit: u32, target: u32, kind: u32) -> u32 {
    let result = original!(actor, hit, target, kind);
    if actor == 0 || target == 0 || kind != 1 {
        return result;
    }
    let blade = hit == actor + BLADE_CONTACT;
    if actor != OWNER.load(Relaxed) {
        let slot = Slot::of(actor);
        if slot != LOCAL && blade {
            unsafe {
                release::mark(slot, actor, hit, target);
            }
        }
        return result;
    }

    unsafe {
        let instant_spirit = instant::hit_gain(LOCAL, actor, hit);
        if instant_spirit != 0 {
            gain_cut(actor, u32::from(program::instant().power));
        }
        let spirit = discharge::hit_gain(LOCAL, actor, hit) + instant_spirit;
        if spirit != 0 {
            change_spirit(actor, i32::from(spirit));
        }

        if !blade {
            return result;
        }
        let id = STRIKE.load(Relaxed) as u16;
        if id != 0
            && let Some(row) = program::strike(id)
        {
            if matches!(id, 250 | 263 | 264) {
                release::mark(LOCAL, actor, hit, target);
            } else {
                gain_cut(actor, u32::from(row.power));
            }
            if row.spirit != 0 {
                change_spirit(actor, i32::from(row.spirit));
            }
        }
    }
    result
}

// GU calls this virtual when either the native or style gauge reaches 100.
#[forge::hook(offset = 0x119ee7c)]
unsafe fn full(actor: u32) -> u32 {
    let result = original!(actor);
    if actor != 0 && actor == OWNER.load(Relaxed) {
        // Frontier 818472DE refreshes mhfdat[0x660]+240, in 30 Hz ticks.
        let previous = FULL_TIME.swap(program::FULL_DURATION.to_bits(), Relaxed);
        unsafe {
            write(actor, 13108, program::FULL_DURATION);
            if previous == 0 {
                fx::spirit_full(actor);
            }
        }
    }
    result
}

#[forge::hook(offset = 0x1198ab4)]
unsafe fn full_spirit_status(actor: u32) -> u32 {
    let result = original!(actor);
    if crate::local_actor() == Some(actor) {
        unsafe {
            // Keep GU's gauge timer. Its full-spirit flag changes the cutting
            // coefficient from 100 to 113 on top of Frontier's +10 raw.
            write(actor, 10336, read::<u32>(actor, 10336) & !0x200);
        }
    }
    result
}

unsafe extern "C" fn physical(actor: u32, raw: i32) -> i32 {
    if actor == OWNER.load(Relaxed) && FULL_TIME.load(Relaxed) != 0 {
        // FZ 818472DE adds +10 raw; 818300E4 then scales full-spirit attack by 99/80 (1.2375).
        (raw + 10) * 99 / 80
    } else {
        raw
    }
}
pub(super) fn install() {
    collision::install();
    fx::install();
    crate::trail::install();
    let base = forge::mem::text_addr();
    use mhgu_sdk::weapon::style::physical::{self as power, Rule, Scope};
    static POWER: Rule = Rule {
        scope: Scope::WeaponContacts,
        adjust: physical,
    };
    if !unsafe { power::bind(crate::STYLE_ID, &POWER) } {
        forge::log::prelude::warn!("Extreme LS: physical power service unavailable");
    }
    forge::install_hook!(base, full);
    forge::install_hook!(base, full_spirit_status);
    forge::install_hook!(base, change_color);
    forge::install_hook!(base, set_color);
    forge::install_hook!(base, contact);
}
