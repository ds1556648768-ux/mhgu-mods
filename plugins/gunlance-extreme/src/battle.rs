//! Drive the w09 table through GU input, playback and native contacts.
use crate::{
    ballistics::{self, Kind, Shot},
    fx, heat, motion, native, program, read, shell, sound, write,
};
use mhfz_sdk::{
    action::{Cursor, Time},
    combat::{
        GU_EVADE_BASE_FRAMES, HitWindow, PRECISE_GUARD_IMPACT, evade_bonus_frames,
        knockback_recovery,
    },
    effects::MotionClock,
    sound::Clock,
    sprint,
};
use mhgu_sdk::combat::hit::{HitPolicy, take_deflection};
use mhgu_sdk::weapon::controller::ExitReason;
use mhgu_sdk::{
    combat::melee,
    hunter,
    hunter::party::HunterStates,
    motion::MotionFrame,
    weapon::{
        Element,
        style::{
            ActionRequest, Input, NATIVE_ACTION, PASS,
            action::{self, Attack, command::CommandSet},
            input::{
                DeferredAttack, Pad, PadButton, attack_buttons_pressed, attack_chord_pressed,
                attack_chord_with_shoulder, attack_combo_pending,
            },
            movement,
            remote::{self, Roster},
        },
    },
};

pub(super) static IGNITION_SHAPE: mhgu_sdk::combat::collision::CachedHitShape =
    mhgu_sdk::combat::collision::CachedHitShape::new(cr"player\hit\frontier_gl\ignition");

const SHEATHE: u8 = 13;
// Neither ignition nor ordinary Wyvern Fire consumes a chamber. Seven marks its skill variant.
const SKILL_MOTION: u8 = 7;
const TERRAIN: CommandSet = CommandSet::new(&[]).retaining_native(1, movement::CLIMBS);
const TRANSITION_RETRY: f32 = 8.;

#[derive(Clone, Copy)]
struct AttackPress {
    button: u16,
    time: Time,
    yaw: Option<u16>,
}

impl AttackPress {
    fn commands(self) -> u32 {
        if self.button == PadButton::A as u16 {
            1 << 6
        } else {
            (1 << 3) | (u32::from(self.yaw.is_some()) << 4)
        }
    }
}

#[derive(Clone, Copy)]
struct PendingTransition {
    destination: u16,
    yaw: Option<u16>,
    remaining: f32,
}

#[derive(Default)]
struct Battle {
    actor: u32,
    equipment: u32,
    cursor: Option<Cursor>,
    packed: u16,
    source_clip: u16,
    short_recoil: bool,
    motion_fx: MotionClock,
    sound: Clock,
    sprint: mhfz_sdk::sprint::Sprint,
    controlled: bool,
    fx_owner: usize,
    flame: fx::Flame,
    alternate_blade_sound: bool,
    ignition_wait: f32,
    ignition_release: Option<u8>,
    ignition_blade_started: bool,
    muzzle: fx::Muzzle,
    next_chamber_flame: f32,
    next_vapour: f32,
    steam: f32,
    next_steam: f32,
    timer_sync_wait: f32,
    timer_flags: u8,
    timer_sequence: Option<u8>,
    reload_rounds: u8,
    received_state: Option<(u8, u8)>,
    received_windup: Option<(u8, u8)>,
    synced_ammo: bool,
    area: u8,
    rounds: u8,
    chambered: u8,
    burst: u8,
    burst_total: u8,
    burst_due: u8,
    burst_groups: u8,
    overchambered: bool,
    heat_blade: f32,
    breath_lock: f32,
    afterblasts: shell::Afterblasts,
    ignition_cooldown: f32,
    ignition_cooldown_total: f32,
    quick_reload: f32,
    poise: f32,
    guard_pair: Option<(u16, u16)>,
    attack_direction: DeferredAttack<bool>,
    attack_press: Option<AttackPress>,
    pending_transition: Option<PendingTransition>,
    hop_attack: Option<u16>,
    sprint_reload: bool,
    sprint_shot: bool,
    sprint_shot_elapsed: f32,
    release_strong_guard: bool,
    strong_guard_turn: Option<(u16, f32)>,
    windup: f32,
    aim: i8,
    aim_clock: f32,
    chamber_press: bool,
    fired: bool,
}

static BATTLES: HunterStates<Option<Battle>> = HunterStates::new(|| None);
static IGNITION_HUD: HunterStates<Option<IgnitionHud>> = HunterStates::new(|| None);
static DISCHARGE: HunterStates<Option<(u8, u8)>> = HunterStates::new(|| None);

#[derive(Clone, Copy)]
struct IgnitionHud {
    owner: (u32, u32),
    active: f32,
    cooldown: f32,
    cooldown_total: f32,
    quick_reload: f32,
}

pub(super) fn ignition_hud(actor: u32, equipment: u32) -> (bool, f32) {
    let Some(state) = IGNITION_HUD.with(actor, |state| {
        state.filter(|s| s.owner == (actor, equipment))
    }) else {
        return (false, 1.);
    };
    if state.active > 0. {
        let remaining = state.active / program::timer(program::IGNITION);
        (true, remaining.clamp(0., 1.))
    } else {
        let remaining = state.cooldown / state.cooldown_total.max(1.);
        (false, (1. - remaining).clamp(0., 1.))
    }
}

pub(super) fn quick_reload_hud(actor: u32, equipment: u32) -> f32 {
    IGNITION_HUD
        .with(actor, |state| {
            state.filter(|s| s.owner == (actor, equipment))
        })
        .map_or(0., |state| state.quick_reload)
}

pub unsafe extern "C" fn commands(actor: u32, table: u32) -> *const CommandSet {
    if table == 2000
        && unsafe { action::current(actor) } == (action::GROUP, action::slot(program::SPRINT))
    {
        &TERRAIN
    } else {
        core::ptr::null()
    }
}

impl Battle {
    fn replay_shells(&self) -> bool {
        self.controlled || self.synced_ammo
    }

    fn begin(&mut self, state: u8) -> bool {
        if !program::ACTIONS.contains(state) {
            return false;
        }
        let discharge = matches!(state, 48 | 50 | 73 | 74);
        let slot = if self.controlled
            && matches!(state, 48 | 50)
            && unsafe { shell::reduced_recoil(self.actor, false) }
        {
            if state == 48 {
                program::SHORT_CHAMBER_LEVEL
            } else {
                program::SHORT_CHAMBER_RAISED
            }
        } else {
            state
        };
        if discharge {
            DISCHARGE.with(self.actor, |slot| *slot = Some((state, self.chambered)));
        }
        if !unsafe { action::accept_custom_start(self.actor, slot) } {
            if discharge {
                DISCHARGE.remove(self.actor);
            }
            return false;
        }
        self.start(slot);
        true
    }

    // GU 29CF68 decrements this timer. 2F147C consults it separately from
    // ordinary poise (+10288) and evasion (+11072).
    fn resist_impact(&self, frames: f32) {
        if self.controlled {
            unsafe {
                write(
                    self.actor,
                    10296,
                    frames.max(read::<f32>(self.actor, 10296)),
                )
            };
        }
    }

    fn start(&mut self, slot: u8) {
        let state = program::source_state(slot);
        self.cursor = Some(program::cursor(state));
        self.guard_pair = None;
        self.attack_press = None;
        self.pending_transition = None;
        self.sprint_reload = false;
        self.sprint_shot = false;
        self.sprint_shot_elapsed = 0.;
        self.release_strong_guard = false;
        self.strong_guard_turn = None;
        self.hop_attack = None;
        let resumed = state == program::SPRINT && self.sprint.resume_pending();
        self.sprint.set_resume(false);
        self.rounds = 0;
        self.burst = 0;
        self.burst_total = 0;
        self.burst_due = 0;
        self.burst_groups = 0;
        self.overchambered = false;
        self.reload_rounds = 0;
        self.next_chamber_flame = 0.;
        self.next_vapour = 0.;
        if self.steam == 0. {
            self.muzzle.stop();
        }
        self.poise = 0.;
        self.windup = 0.;
        self.chamber_press = false;
        self.fired = false;
        if !matches!(state, 47..=50 | 73 | 74) {
            self.chambered = 0;
        }
        if matches!(state, 3 | 37 | 38) {
            self.aim = 0;
            self.aim_clock = 0.;
        }
        unsafe {
            let a = self.actor;
            let received = self
                .received_state
                .take()
                .filter(|&(action, _)| action == state);
            let fast_ignition = state == program::HEAT_BLADE
                && if self.controlled {
                    shell::artillery_expert(a)
                } else {
                    received == Some((state, SKILL_MOTION))
                };
            self.short_recoil = if matches!(state, 48 | 50) {
                slot != state || self.controlled && shell::reduced_recoil(a, false)
            } else {
                (state == 59 || program::high_wyvern(state))
                    && if self.controlled {
                        shell::reduced_recoil(a, false)
                    } else {
                        received == Some((state, SKILL_MOTION))
                    }
            };
            self.synced_ammo = received.is_some() && !fast_ignition;
            if let Some((_, value)) = received {
                if matches!(state, 48 | 50 | 73 | 74) {
                    self.chambered = value + 1;
                } else if !fast_ignition && !self.short_recoil {
                    shell::sync_ammo(a, value);
                }
            }
            write(a, 5, 1u8);
            native!(0x282fd8, a, 0, u32::from(state != program::SPRINT), 0);
            if state == program::BRAKE {
                movement::keep_upright(a);
            }
            self.ignition_release = None;
            if state == program::HEAT_BLADE {
                self.ignition_blade_started = false;
                self.ignition_wait = if fast_ignition { 54. } else { 82. };
                // FZ 81207560 sets the rate for both steps of ignition.
                action::set_motion_rate(a, if fast_ignition { 1.5 } else { 1. });
            }
            if native!(0x2a2444, a) == 0 {
                native!(0x2a264c, a, 1);
            }
            native!(0x2a2560, a, 1);
            if self.controlled && program::common_hop(state) {
                movement::stamina(a, -150., false);
                movement::defer_stamina_recovery(a);
                movement::set_evade_invulnerability(a, GU_EVADE_BASE_FRAMES + evade_bonus_frames(a));
                movement::record_drawn_evade(a, movement::DrawnEvade::LanceHop);
            }
            if self.replay_shells() && matches!(state, 47 | 49) {
                self.chambered = shell::consume(a, 1);
            }
            if self.replay_shells() && matches!(state, 30 | 31 | 42..=45) {
                let shell_type = match state {
                    42 | 44 => 1,
                    43 | 45 => 2,
                    _ => 0,
                };
                self.burst_total = shell::ammo(a).min(program::burst_limit(shell_type));
                self.burst = self.burst_total;
            }
            if self.controlled && state == program::SPRINT {
                native!(0x283238, a, 0, 0x1180, 0);
                native!(0x2e9b7c, a, 2000, 0);
                movement::steer(a);
            }
        }
        self.play_step_at(resumed.then_some(56));
        if matches!(state, 47 | 49) {
            self.resist_impact(16.); // 812031BA writes eight ticks on every update.
        }
        if matches!(state, 48 | 50) {
            self.resist_impact(32.); // 8120300A writes sixteen ticks on entry.
        }
    }

    fn finish(&mut self) {
        self.cursor = None;
        self.poise = 0.;
        if self.controlled {
            unsafe { native!(0x2b6e5c, self.actor) };
        }
    }

    unsafe fn update_muzzle(&mut self, state: Option<u8>, dt: f32, visible: bool) {
        unsafe {
            if self.steam > 0. {
                self.steam = if self.controlled {
                    shell::cooldown(self.actor).max(0.)
                } else {
                    (self.steam - dt).max(0.)
                };
                self.next_steam = (self.next_steam - dt).max(0.);
                if self.steam > 0. && visible {
                    if self.next_steam == 0. {
                        self.muzzle.start_steam(self.fx_owner);
                        self.next_steam = 74.; // Four delayed layers, 37 FZ ticks in all.
                    }
                    self.muzzle.update(self.actor);
                    return;
                }
                self.next_steam = 0.;
                self.muzzle.stop();
            } else if visible && matches!(state, Some(3 | 37 | 38 | 47 | 49)) {
                self.muzzle.update(self.actor);
            } else {
                self.muzzle.stop();
            }
        }
    }

    unsafe fn cooldown_steam(&mut self) {
        // 31/6 or 31/8 follows the visible muzzle while Wyvern Fire cools.
        // A marked discharge runs the same cooldown calculation on both peers.
        self.steam = if self.replay_shells() {
            unsafe { shell::cooldown(self.actor) }.max(0.)
        } else {
            74.
        };
        self.next_steam = 0.;
        unsafe { self.update_muzzle(None, 0., true) };
    }

    fn play_step(&mut self) {
        self.play_step_at(None);
    }

    fn play_step_at(&mut self, start: Option<u16>) {
        let Some(cursor) = self.cursor.as_mut() else {
            return;
        };
        let Some(step) = program::step(cursor.state, cursor.time.step) else {
            self.finish();
            return;
        };
        if step.op == 2 {
            if !self.controlled {
                self.cursor = None;
            } else {
                // Stay on this step if GU defers the native transition.
                self.transition(step.clip, unsafe {
                    movement::command_stick_yaw(self.actor)
                });
            }
            return;
        }
        if step.op == 0 {
            self.finish();
            return;
        }
        if matches!(cursor.state, 47 | 49) && cursor.time.step == 1 {
            self.windup = program::timer(program::FIRST_CHAMBER);
        }
        let start = start.unwrap_or(step.start);
        let (clip, source) = program::wyvern_clips(cursor.state, step.clip, self.short_recoil);
        self.source_clip = source;
        let Some(packed) = (unsafe { motion::play(self.actor, clip, start, step.blend) })
        else {
            self.finish();
            return;
        };
        if matches!(cursor.state, 47 | 49) && cursor.time.step == 0 {
            self.muzzle.start_charge(self.fx_owner);
        }
        self.packed = packed;
        cursor.time.cycles = 0;
        cursor.time.frame = f32::from(start);
        cursor.time.blend = mhfz_sdk::action::blend_ticks(step.blend);
        self.motion_fx.seek(self.source_clip, cursor.time.frame);
        unsafe {
            sound::update(
                &mut self.sound,
                self.actor,
                Some(self.source_clip),
                cursor.time.frame,
                Some(cursor.time.frame),
            )
        };
        self.events();
    }

    fn wyvern_fire(&mut self, state: u8) {
        if self.fired {
            return;
        }
        let over = matches!(state, 73 | 74);
        unsafe {
            if self.replay_shells() {
                let angle = u8::from(state == 50 || program::high_wyvern(state));
                ballistics::fire(
                    self.actor,
                    Shot {
                        kind: if over { Kind::Overload } else { Kind::Wyvern },
                        angle,
                        chambers: self.chambered,
                        rounds: 1,
                        primed: false,
                        heat_blade: self.heat_blade > 0.,
                    },
                    self.controlled,
                    (Element::NONE, 0),
                    &mut self.afterblasts,
                );
                let duration =
                    program::fire_cooldown(shell::shell_type(self.actor), self.chambered, over);
                shell::set_wyvern_cooldown(self.actor, duration);
            }
            if self.controlled && !over {
                crate::sound::PAD.play(self.actor, 2);
                mhfz_sdk::feedback::camera(self.actor, 2);
            }
            if !over {
                fx::wyvern_fire(self.actor, self.chambered != 0);
            }
        }
        self.fired = true;
        self.chambered = 0;
        self.quick_reload = 0.;
    }

    fn native_step(&mut self, state: u8, bits: u32, yaw: Option<u16>, stick: u16, dt: f32) -> bool {
        let actor = self.actor;
        let phase = self.cursor.as_ref().unwrap().time.step;
        let load = bits & ((1 << 6) | (1 << 8)) != 0;
        if matches!(state, 3 | 37 | 38 | 47 | 49) {
            self.chamber_press |= load;
        }
        unsafe {
            match state {
                3 | 37 | 38 if phase == 1 => {
                    if core::mem::take(&mut self.chamber_press) && shell::ammo(actor) != 0 {
                        self.commit_transition(if state == 3 { 104 } else { 105 }, yaw);
                        return true;
                    }
                    let duration = program::timer(program::WYVERN_WINDUP);
                    let elapsed = dt.min((duration - self.windup).max(0.));
                    self.windup += elapsed;
                    // 81206EFE uses 8172C3D4 for horizontal aim, but reads
                    // the raw stick angle (8172C1A8) for both elevated poses.
                    let side = if state == 3 {
                        match movement::attack_turn_yaw(actor) {
                            Some(0x2001..=0x6000) => 1,
                            Some(0xa000..=0xdfff) => -1,
                            _ => 0,
                        }
                    } else {
                        match yaw.map(|_| stick) {
                            Some(0x2000..=0x6000) => -1,
                            Some(0xa000..=0xe000) => 1,
                            _ => 0,
                        }
                    };
                    self.aim_wyvern(state, side, elapsed);
                    if self.windup >= duration {
                        let next = program::wyvern_discharge(state, self.aim);
                        if self.begin_turned(next, if state == 3 { self.wyvern_turn() } else { 0 }) {
                            return true;
                        }
                    }
                }
                47 | 49 if phase == 1 => {
                    if core::mem::take(&mut self.chamber_press) && !self.overchambered {
                        if self.chambered < 8 && shell::consume(actor, 1) != 0 {
                            self.chambered += 1;
                            self.windup = program::timer(program::NEXT_CHAMBER);
                            fx::chamber(actor, true);
                            fx::casings(actor, 1);
                        } else {
                            self.overchambered = true;
                            self.windup = 0.;
                        }
                    }
                    self.windup = (self.windup - dt).max(0.);
                    if self.windup == 0. {
                        return self.begin(match (state, self.overchambered) {
                            (47, true) => 73,
                            (47, false) => 48,
                            (_, true) => 74,
                            (_, false) => 50,
                        });
                    }
                }
                _ => {}
            }
        }
        false
    }

    fn aim_wyvern(&mut self, state: u8, side: i32, dt: f32) {
        // FZ 81206EFE updates its pose weight by five on each 30 Hz tick.
        let elapsed = self.aim_clock + dt;
        self.aim_clock = elapsed % 2.;
        let (min, max) = match state {
            37 => (-100, 0),
            38 => (0, 100),
            _ => (-100, 100),
        };
        let aim = (i32::from(self.aim) + side * 5 * ((elapsed / 2.) as i32).min(40))
            .clamp(min, max) as i8;
        self.hold_wyvern_pose(state, aim);
    }

    fn hold_wyvern_pose(&mut self, state: u8, aim: i8) {
        if aim == 0 && self.aim == 0 {
            return;
        }
        let (clip, frame) = if aim == 0 {
            (program::step(state, 1).unwrap().clip, 0)
        } else {
            program::wyvern_pose(state, aim)
        };
        unsafe {
            if aim != self.aim {
                let Some(packed) = motion::play(self.actor, clip, frame, 0) else {
                    return;
                };
                self.packed = packed;
                self.aim = aim;
            }
            // Hold the selected sample while the native Wyvern windup clock runs.
            write(self.actor, 1276, f32::from(frame));
        }
    }

    fn fire_burst(&mut self, state: u8, sample: MotionFrame) {
        let actor = self.actor;
        let simultaneous = matches!(state, 30 | 31);
        if sample.blend <= 0. {
            let reached = program::burst_frames(state, self.burst_total)
                .iter()
                .take_while(|&&frame| sample.frame >= f32::from(frame))
                .count() as u8;
            let due = if simultaneous && reached != 0 {
                if self.burst_due == 0 && state == 31 {
                    self.burst_groups = self.burst.min(4);
                }
                self.burst_total
            } else {
                reached
            };
            self.burst_due = self.burst_due.max(due);
        }
        unsafe {
            let ignited = matches!(state, 31 | 44 | 45);
            while self.burst_due > self.burst_total - self.burst {
                let rounds = if self.burst_groups != 0 {
                    self.burst.div_ceil(self.burst_groups)
                } else {
                    1
                };
                let rounds = shell::consume(actor, rounds);
                if rounds == 0 {
                    self.burst = 0;
                    break;
                }
                let element = if ignited {
                    ballistics::weapon_element(actor)
                } else {
                    (Element::NONE, 0)
                };
                ballistics::fire(
                    actor,
                    Shot {
                        kind: if ignited {
                            Kind::IgnitedBurst
                        } else {
                            Kind::Burst
                        },
                        angle: if ignited { 2 } else { 0 },
                        chambers: 0,
                        rounds,
                        primed: false,
                        heat_blade: self.heat_blade > 0.,
                    },
                    self.controlled,
                    element,
                    &mut self.afterblasts,
                );
                fx::shell_flash(actor, ignited.then_some(element.0));
                if !simultaneous || !self.fired {
                    if self.controlled {
                        crate::sound::PAD.play(actor, 1);
                    }
                    sound::full_burst(actor);
                    self.fired = true;
                }
                self.burst -= rounds;
                if self.burst == 0 {
                    fx::shell_smoke(actor, 0);
                }
                self.burst_groups = self.burst_groups.saturating_sub(1);
                self.quick_reload = 0.;
            }
        }
    }

    fn vent(&mut self) {
        if self.fired {
            return;
        }
        unsafe { fx::vent(self.actor) };
        self.fired = true;
    }

    fn events(&mut self) {
        let actor = self.actor;
        let replay_shells = self.replay_shells();
        while let Some(cursor) = self.cursor.as_mut()
            && let Some((kind, value, late)) = cursor.next_event()
        {
            let state = cursor.state;
            unsafe {
                let span = (2. * f32::from(value) - late).max(0.);
                match kind {
                    1 => {
                        native!(
                            0x282fd8,
                            actor,
                            u32::from(value & 2),
                            u32::from(value & 1),
                            0
                        );
                    }
                    2 => {
                        native!(0x2a2560, actor, u32::from(value != 0));
                    }
                    3 | 4 if self.controlled => {
                        self.poise = if kind == 3 { span } else { f32::INFINITY };
                        let initial = if kind == 3 { span } else { 4. };
                        write(actor, 10288, read::<f32>(actor, 10288).max(initial));
                    }
                    5 => self.resist_impact(span),
                    6 if self.controlled => movement::set_evade_invulnerability(actor, span),
                    7 if self.controlled => {
                        movement::set_evade_invulnerability(
                            actor,
                            (GU_EVADE_BASE_FRAMES + evade_bonus_frames(actor) - late).max(0.),
                        );
                        movement::record_drawn_evade(actor, movement::DrawnEvade::LanceHop);
                    }
                    9 if self.controlled => {
                        movement::stamina(actor, -150., false);
                        movement::defer_stamina_recovery(actor);
                    }
                    10 => {
                        if let Some(row) = program::strike(value)
                            && let Some(window) =
                                HitWindow::new(row.start, row.duration, cursor.time.frame, late)
                        {
                            let heat_blade = self.heat_blade > 0.;
                            let mut flags = Attack::WEAPON_MODIFIERS;
                            if !heat_blade && program::can_deflect(state) {
                                flags |= Attack::DEFLECTABLE;
                            }
                            if matches!(state, program::DRAW | program::DRAW_SWEEP) {
                                // GU w09 HDP 7 uses -30 KO for draw attacks.
                                flags |= Attack::AFFINITY | Attack::PUNISHING_DRAW;
                            }
                            let attack = Attack {
                                template: 1,
                                power: row.power,
                                delay: window.delay,
                                duration: window.duration,
                                flags,
                                shape: 0,
                                no_sharpness_cost: u32::from(heat_blade),
                            };
                            let policy = HitPolicy::DEFAULT
                                .hitstop(mhfz_sdk::combat::attacker_hitstop(row.source_hitstop));
                            if policy.submit(actor, &attack) && heat_blade {
                                // FZ 8192D78E floors Gunlance affinity to 100% during Heat Blade.
                                let contact = actor + melee::BLADE_CONTACT_OFFSETS[0];
                                if read::<i16>(contact, 144) < 100 {
                                    write(contact, 144, 100i16);
                                }
                            }
                        }
                        if self.heat_blade > 0. {
                            ignition_strike(actor, value, cursor.time.frame, late);
                        }
                    }
                    12 => {
                        self.reload_rounds = if replay_shells {
                            let missing = shell::capacity(actor).saturating_sub(shell::ammo(actor));
                            shell::reload(actor, true);
                            self.quick_reload = 0.;
                            missing
                        } else {
                            // Older peers still get the animation and its cue.
                            1
                        };
                    }
                    13 => {
                        self.reload_rounds = if replay_shells {
                            let missing = shell::can_reload(actor);
                            shell::reload(actor, false);
                            u8::from(missing)
                        } else {
                            1
                        };
                    }
                    14 if replay_shells => self.rounds = shell::consume(actor, 1),
                    15 if replay_shells => {
                        self.quick_reload = program::timer(program::QUICK_RELOAD)
                    }
                    16 => self.ignite(),
                    17 | 18 => {
                        let charged = kind == 18;
                        if replay_shells && self.rounds == 0 {
                            continue;
                        }
                        let element = if charged {
                            ballistics::weapon_element(actor)
                        } else {
                            (Element::NONE, 0)
                        };
                        if replay_shells {
                            ballistics::fire(
                                actor,
                                Shot {
                                    kind: if charged { Kind::Charged } else { Kind::Normal },
                                    angle: if charged { 2 } else { 0 },
                                    chambers: 0,
                                    rounds: 1,
                                    primed: self.quick_reload > 0.,
                                    heat_blade: self.heat_blade > 0.,
                                },
                                self.controlled,
                                element,
                                &mut self.afterblasts,
                            );
                            self.rounds = 0;
                            self.quick_reload = 0.;
                        }
                        self.fired = true;
                        if charged {
                            fx::shell_flash(actor, Some(element.0));
                        }
                    }
                    19 => self.vent(),
                    20 => self.wyvern_fire(state),
                    21 if self.controlled => mhfz_sdk::feedback::camera(actor, value),
                    22 if self.controlled => crate::sound::PAD.play(actor, value),
                    23 if self.heat_blade > 0. => {
                        let row = self.flame.start(actor, self.fx_owner);
                        sound::blade(actor, row, &mut self.alternate_blade_sound);
                    }
                    24 if self.fired => fx::shell_smoke(actor, value),
                    25 if self.fired => fx::shell_flash(actor, None),
                    26 => fx::casings(actor, core::mem::take(&mut self.reload_rounds)),
                    27 => self.cooldown_steam(),
                    _ => {}
                }
            }
        }
    }

    fn advance(&mut self, input: Option<&Input>, mut bits: u32, yaw: Option<u16>, dt: f32) {
        let actor = self.actor;
        let Some(cursor) = self.cursor.as_mut() else {
            return;
        };
        let state = cursor.state;
        let Some(step) = program::step(state, cursor.time.step) else {
            self.finish();
            return;
        };
        if step.op == 2 {
            self.play_step();
            return;
        }
        let sample = unsafe { MotionFrame::sample(actor) };
        if matches!(state, program::STRONG_GUARD..=program::STRONG_GUARD_REAR) {
            unsafe {
                sound::update(&mut self.sound, actor, Some(step.clip), sample.frame, None);
                fx::update(&mut self.motion_fx, actor, step.clip, sample);
                if let Some(input) = input {
                    let guard = guard_held(actor, input.command(27))
                        || read::<u16>(actor, 5116) & guard_shoulder() != 0;
                    self.advance_strong_guard(state, sample, guard, yaw, dt);
                }
            }
            return;
        }
        if input.is_some() {
            use mhfz_sdk::combat::{EvadeClock, EvadeDistance as Travel};
            // 817DBF18/817DC0AC apply translation in addition to the clip root,
            // including during blend. 817332B0 tests the next source playhead.
            let (side, forward) = match state {
                program::LEFT_HOP if sample.blend > 0. || sample.next < 20. => (9., 0.),
                program::RIGHT_HOP if sample.blend > 0. || sample.next < 20. => (-9., 0.),
                // w09 parameter block +264 is 12 units per 30 Hz tick.
                program::LONG_BACK_HOP if sample.blend > 0. || sample.next < 28. => (0., -12.),
                _ => (0., 0.),
            };
            if side != 0. || forward != 0. {
                let ticks = unsafe { movement::motion_frames(actor) } * 0.5;
                unsafe { movement::displace_horizontal(actor, side * ticks, forward * ticks) };
            }
            let travel = match step.clip {
                1014 => Some(Travel::side(180., 0., 18.)),
                1015 => Some(Travel::side(-180., 0., 18.)),
                1016 => Some(Travel::forward(-180., 0., 24.)),
                1465 => Some(Travel::forward(-180., 0., 42.)),
                1466 => Some(Travel::side(180., 0., 42.)),
                1467 => Some(Travel::side(-180., 0., 42.)),
                _ => None,
            };
            if let Some(travel) = travel {
                unsafe { travel.apply(actor, sample, EvadeClock::Common) };
            }
        }
        if input.is_some() && matches!(state, 63..=66) {
            use mhfz_sdk::combat::{EvadeClock, EvadeDistance as Travel};
            let travel = match step.clip {
                1465 => Some(Travel::forward(-200., 10., 30.)),
                1466 => Some(Travel::side(200., 10., 30.)),
                1467 => Some(Travel::side(-200., 10., 30.)),
                1473 => Some(Travel::forward(300., 10., 40.)),
                _ => None,
            };
            if let Some(travel) = travel {
                unsafe { travel.apply(actor, sample, EvadeClock::WeaponMotion) };
            }
        }
        let previous = cursor.time.frame;
        let blend = sample.blend * 0.5;
        let wrapped = if sample.frame < previous
            && (blend > 0. || unsafe { read::<u32>(actor, 1212) } & 4 != 0)
        {
            cursor.time.frame = sample.frame;
            cursor.time.blend = blend;
            false
        } else {
            cursor.time.observe(sample.frame, blend)
        };
        let phase = cursor.time.step;
        unsafe {
            // 81207560 starts the blade at frame 100 on both cycles of 1427.
            if let Some(cue) = self.ignition_release {
                self.ignition_wait -= dt;
                if self.ignition_wait <= 0. {
                    sound::blade_release(actor, cue);
                    self.ignition_release = None;
                }
            }
            if step.clip == 1427 && previous < 100. && sample.frame >= 100. {
                let row = self.flame.start(actor, self.fx_owner);
                if !self.ignition_blade_started {
                    self.ignition_blade_started = true;
                    self.ignition_release = Some(sound::blade(actor, row, &mut self.alternate_blade_sound));
                }
            }
            match (state, phase) {
                (3 | 37 | 38, 0) => {
                    // FZ 81206EFE reads the three thresholds at 824F05AC + 8.
                    let at = if state == 3 { 42. } else { 22. };
                    if previous < at && sample.frame >= at {
                        self.muzzle.start_charge(self.fx_owner);
                        self.muzzle.update(actor);
                    }
                }
                (47 | 49, 0) if previous < 32. && sample.frame >= 32. => {
                    // 812031BA ejects a casing while the first shell is inserted.
                    fx::casings(actor, 1);
                    sound::first_chamber(actor);
                }
                (47 | 49, 1) => {
                    if dt > 0. {
                        // 812031BA refreshes 31/4 variant 0 every 20 FZ ticks.
                        self.next_chamber_flame -= dt;
                        if self.next_chamber_flame <= 0. {
                            self.muzzle.start_charge(self.fx_owner);
                            self.next_chamber_flame = 40.;
                        }
                        // Bank 4004 selector 8 runs every three FZ ticks.
                        self.next_vapour -= dt;
                        if self.next_vapour <= 0. {
                            fx::chamber(actor, false);
                            self.next_vapour = 6.;
                        }
                    }
                }
                _ if (matches!(state, 48 | 50 | 59) || program::high_wyvern(state))
                    && previous < 44. && sample.frame >= 44. =>
                {
                    self.cooldown_steam();
                }
                _ => {}
            }
            sound::update(&mut self.sound, actor, Some(self.source_clip), sample.frame, None);
            fx::update(&mut self.motion_fx, actor, self.source_clip, sample);
        }
        // The FZ hop/propulsion handler 81202F38 tests 8.0 before type 38/6.
        if state == 66 && sample.blend <= 0. && sample.frame >= 8. {
            self.vent();
        }
        if (matches!(state, 48 | 50 | 59) || program::high_wyvern(state))
            && sample.blend <= 0.
            && sample.frame >= 2.
        {
            self.wyvern_fire(state);
        }
        self.events();
        if self.burst != 0 {
            self.fire_burst(state, sample);
        }
        // FZ 81207560 advances the opening clip before resolving the branch table.
        let advanced_sweep = phase == 0
            && program::is_sweep(state)
            && state != program::PROPULSION_SWEEP
            && step.complete(self.cursor.as_ref().unwrap().time, sample, wrapped);
        if advanced_sweep {
            self.cursor.as_mut().unwrap().time.step += 1;
            self.play_step();
        }
        let Some(cursor) = self.cursor.as_ref() else {
            return;
        };
        let mut press = None;
        if input.is_some() {
            const SINGLE_ATTACKS: u32 = (1 << 3) | (1 << 4) | (1 << 6);
            if bits & SINGLE_ATTACKS != 0 {
                press = self
                    .attack_press
                    .take()
                    .filter(|press| press.commands() & bits != 0);
                if let Some(press) = press {
                    bits = (bits & !SINGLE_ATTACKS) | press.commands();
                }
            } else if bits & ((1 << 5) | (1 << 7) | (1 << 8)) == 0
                && unsafe { attack_combo_pending(actor) }
            {
                let button = unsafe { attack_buttons_pressed(actor) };
                if button.count_ones() == 1 {
                    self.attack_press = Some(AttackPress {
                        button,
                        time: cursor.time,
                        yaw,
                    });
                }
            } else {
                self.attack_press = None;
            }
        }
        let heat_blade = self.heat_blade > 0.;
        let eligible = |condition| {
            let recoil = matches!(condition, 2 | 3) && unsafe { shell::reduced_recoil(actor, true) };
            program::eligible(condition, heat_blade, recoil)
        };
        if let Some(input) = input {
            if matches!(state, 47 | 49) {
                self.resist_impact(16.);
            }
            let cursor = self.cursor.as_mut().unwrap();
            if (matches!(state, program::SPRINT | program::BRAKE) || cursor.art_window(eligible))
                && unsafe { action::activate_hunter_art(actor) }
            {
                self.cursor = None;
                return;
            }
            let queued_shell = cursor
                .pending_action()
                .or(self.pending_transition.map(|pending| pending.destination))
                .is_some_and(|dest| program::shell_cancels_recoil(state, dest));
            if unsafe { take_deflection(actor) } && !queued_shell && self.begin(program::RECOIL) {
                unsafe { melee::clear_hitstop(actor) };
                return;
            }
            if let Some(mut pending) = self.pending_transition.take() {
                if !program::is_sweep(state) || !unsafe { melee::hitstop_active(actor) } {
                    pending.remaining -= dt;
                }
                if pending.remaining >= 0. && self.transition(pending.destination, pending.yaw) {
                    return;
                }
                if pending.remaining > 0. {
                    self.pending_transition = Some(pending);
                    return;
                }
            }
            if self.native_step(state, bits, yaw, input.stick_angle, dt) {
                return;
            }
            // 817DBF74 receives the attack in the last 30 frames and
            // 817DBFB4 executes it in the last ten. Venting has its own gate.
            if program::common_hop(state) && sample.end > 0. && sample.blend <= 0.
                && sample.next >= sample.end - 30.
            {
                let direction = unsafe { movement::attack_turn_yaw(actor) };
                if let Some(dest) = Self::hop_attack_input(bits) {
                    self.hop_attack = Some(dest);
                } else if state != program::LONG_BACK_HOP && bits & 1 != 0
                    && sample.next >= sample.end - 24. && self.vent_hop(direction)
                {
                    return;
                }
                if sample.next >= sample.end - 10.
                    && let Some(dest) = self.hop_attack
                    && self.transition(dest, direction)
                {
                    return;
                }
            }
            let cursor = self.cursor.as_mut().unwrap();
            let branch = cursor
                .branch_at_press_time(bits, eligible, |command| {
                    press.filter(|press| press.commands() & (1 << command) != 0)
                        .map(|press| press.time)
                })
                .map(|dest| {
                    let direction = if dest == 82 {
                        unsafe { movement::attack_turn_yaw(actor) }
                    } else {
                        press.map_or(yaw, |press| press.yaw)
                    };
                    (dest, direction)
                });
            if let Some((dest, yaw)) = branch {
                cursor.consume_branch();
                self.commit_transition(dest, yaw);
                return;
            }
            if state == program::SPRINT {
                unsafe {
                    let can_reload = shell::can_reload(actor);
                    self.sprint_reload = can_reload && (self.sprint_reload || bits & (1 << 8) != 0);
                    self.sprint_shot = !self.sprint_reload
                        && (self.sprint_shot || bits & (1 << 6) != 0);
                    // Let the second key arrive through GU's two-poll chord resolver.
                    let shot_ready = self.sprint_shot && self.sprint_shot_elapsed >= 4.;
                    self.sprint_shot_elapsed = if self.sprint_shot {
                        self.sprint_shot_elapsed + dt
                    } else {
                        0.
                    };
                    if movement::step_off_ledge(actor, 0) {
                        self.sprint.set_resume(true);
                        return;
                    }
                    if input.command(SHEATHE) && action::transition_to(actor, 1, 2) {
                        return;
                    }
                    if sample.frame >= 30. && sample.blend <= 0. {
                        // FZ 81207FE8 handles the drawn run's own follow-ups.
                        let next = if bits & 3 != 0 {
                            Some(66)
                        } else if bits & (1 << 5) != 0 {
                            Some(76)
                        } else if bits & (1 << 3) != 0 {
                            Some(75)
                        } else if self.sprint_reload {
                            Some(67)
                        } else if shot_ready {
                            Some(if !self.can_fire() {
                                78
                            } else if self.heat_blade > 0. {
                                79
                            } else {
                                77
                            })
                        } else {
                            None
                        };
                        if let Some(next) = next
                            && self.begin(next)
                        {
                            return;
                        }
                    }
                    if (!movement::steer(actor) || read::<f32>(actor, 5088) <= 0.)
                        && !self.sprint_reload && !self.sprint_shot
                        && sprint::can_brake(
                            sample.frame,
                            self.cursor.as_ref().unwrap().time.cycles,
                        )
                        && self.begin(program::BRAKE)
                    {
                        return;
                    }
                    if dt > 0. {
                        movement::drain_running_stamina(actor);
                    }
                }
            }
        }
        let cursor = self.cursor.as_mut().unwrap();
        if self.controlled && self.poise > 0. {
            unsafe { write(actor, 10288, read::<f32>(actor, 10288).max(4.)) };
        }
        let awaiting_attack = self.attack_press.is_some_and(|press| {
            cursor.press_window(press.commands(), press.time, eligible)
        });
        if !advanced_sweep && step.complete(cursor.time, sample, wrapped)
            && self.burst == 0
            && !awaiting_attack
        {
            cursor.time.step += 1;
            self.play_step();
            if input.is_some()
                && state == program::BRAKE
                && bits & (1 << 2) != 0
                && self.cursor.is_none()
                && unsafe { sprint::can_restart(actor) }
            {
                self.begin(program::SPRINT);
            }
        }
    }

    unsafe fn advance_strong_guard(
        &mut self, state: u8, sample: MotionFrame, guard: bool, yaw: Option<u16>, dt: f32,
    ) {
        let actor = self.actor;
        if state == program::STRONG_GUARD_RELEASE {
            if sample.complete() {
                // FZ 2:96 exits through 8182BA5C with blend parameter 2.
                unsafe { action::finish_weapon_state_with_blend(actor, 2) };
            }
            return;
        }
        if state == program::STRONG_GUARD_REAR {
            if sample.complete() {
                unsafe { action::transition_to(actor, if guard { 32 } else { 1 }, 0) };
            }
            return;
        }
        let hold = guard && unsafe { strong_guard_stamina(actor) };
        self.release_strong_guard |= !hold;
        if dt > 0. && (state != program::STRONG_GUARD || sample.frame >= program::STRONG_GUARD_ACTIVE) {
            unsafe {
                movement::stamina(actor, -1., true);
                movement::defer_stamina_recovery(actor);
            }
        }
        match state {
            program::STRONG_GUARD_IMPACT if sample.complete() => {
                self.begin(program::STRONG_GUARD_RESUME);
            }
            program::STRONG_GUARD_WALK if dt > 0. => {
                unsafe { self.walk_strong_guard(hold, dt) };
            }
            program::STRONG_GUARD | program::STRONG_GUARD_RESUME
                // 817332B0 reads the playhead after advancing the pose.
                if sample.blend <= 0. && sample.next >= program::STRONG_GUARD_EXIT =>
            {
                if self.release_strong_guard {
                    self.begin(program::STRONG_GUARD_RELEASE);
                } else if yaw.is_some() {
                    self.begin(program::STRONG_GUARD_WALK);
                }
            }
            _ => {}
        }
    }

    unsafe fn walk_strong_guard(&mut self, hold: bool, mut dt: f32) {
        let actor = self.actor;
        let facing = unsafe { movement::yaw(actor) };
        let mut next = facing;
        let mut stopped = false;
        // Vita 0:185 resolves one absolute heading per 30 Hz tick.
        // Carry its shortest turn across GU's intermediate frames.
        while dt > 0. {
            let (target, remaining) = match self.strong_guard_turn {
                Some(turn) => turn,
                None => {
                    let relative = if hold { unsafe { movement::relative_stick_yaw(actor) } } else { None };
                    let Some(relative) = relative else {
                        stopped = true;
                        break;
                    };
                    (facing.wrapping_sub(relative), 2.)
                }
            };
            let elapsed = dt.min(remaining);
            let turn = target.wrapping_sub(next) as i16;
            let delta = (f32::from(turn) * (elapsed / remaining)) as i16;
            next = next.wrapping_add_signed(delta);
            self.strong_guard_turn = (elapsed < remaining).then_some((target, remaining - elapsed));
            dt -= elapsed;
        }
        if !stopped || next != facing {
            if unsafe { movement::step_off_ledge(actor, next.wrapping_sub(facing)) } {
                return;
            }
            unsafe { movement::set_facing(actor, next) };
        }
        if stopped {
            self.begin(program::STRONG_GUARD_RESUME);
        }
    }

    fn hop_followup(&mut self, bits: u32, yaw: Option<u16>) -> bool {
        if bits & 2 != 0 {
            return self.begin(66);
        }
        if let Some(dest) = Self::hop_attack_input(bits) {
            return self.transition(dest, yaw);
        }
        bits & 1 != 0 && self.vent_hop(yaw)
    }

    fn hop_attack_input(bits: u32) -> Option<u16> {
        if bits & (1 << 8) != 0 {
            Some(87)
        } else if bits & (1 << 3) != 0 {
            Some(85)
        } else if bits & (1 << 5) != 0 {
            Some(86)
        } else if bits & (1 << 6) != 0 {
            Some(87)
        } else {
            None
        }
    }

    fn vent_hop(&mut self, yaw: Option<u16>) -> bool {
        self.begin(match program::hop(yaw) {
            program::LEFT_HOP => 64,
            program::RIGHT_HOP => 65,
            _ => 63,
        })
    }

    unsafe fn can_fire(&self) -> bool {
        unsafe {
            shell::ammo(self.actor) != 0
                && (hunter::sharpness_grade(self.actor) > 0 || self.heat_blade > 0.)
        }
    }

    fn commit_transition(&mut self, destination: u16, yaw: Option<u16>) {
        if !self.transition(destination, yaw) {
            self.pending_transition = Some(PendingTransition {
                destination,
                yaw,
                remaining: TRANSITION_RETRY,
            });
        }
    }

    fn wyvern_turn(&self) -> i16 {
        (0.5 - 81.92 * f32::from(self.aim)) as i16
    }

    fn begin_turned(&mut self, state: u8, turn: i16) -> bool {
        if turn == 0 {
            return self.begin(state);
        }
        unsafe {
            // 1FED90 can sample both headings inside the accepted transition.
            let facing: u32 = read(self.actor, 4076);
            let target: u32 = read(self.actor, 5280);
            movement::turn(self.actor, turn as u16);
            if self.begin(state) {
                return true;
            }
            write(self.actor, 4076, facing);
            write(self.actor, 5280, target);
            false
        }
    }

    fn transition(&mut self, dest: u16, yaw: Option<u16>) -> bool {
        let actor = self.actor;
        unsafe {
            match dest {
                82 => return self.begin(program::hop(yaw)),
                83 => return self.begin(program::SPRINT),
                84 => {
                    let run = yaw.is_some() && read::<f32>(actor, 5088) > 0.;
                    return self.begin(if run { program::SPRINT } else { program::BRAKE });
                }
                88 | 89 => return action::transition_to(actor, 32, 0),
                90 => {
                    let guarding = guard_held(actor, read::<u32>(actor, 5140) & (1 << 27) != 0);
                    return action::transition_to(actor, if guarding { 32 } else { 1 }, 0);
                }
                _ => {}
            }
            let sharp = hunter::sharpness_grade(actor) > 0 || self.heat_blade > 0.;
            let state = program::destination(
                dest,
                self.can_fire(),
                shell::can_reload(actor),
                self.heat_blade > 0.,
                shell::shell_type(actor),
                sharp && shell::cooled(actor),
                sharp && self.ignition_cooldown == 0.,
            );
            if (85..=87).contains(&dest) {
                let turn: i16 = match yaw {
                    Some(1..=0x7fff) => -5461,
                    Some(0x8001..=0xffff) => 5461,
                    _ => 0,
                };
                return self.begin_turned(state, turn);
            }
            // 812063F8 applies the horizontal windup angle on entry to 47.
            let turn = if dest == 104 && state == 47 { self.wyvern_turn() } else { 0 };
            self.begin_turned(state, turn)
        }
    }

    // Position events are independent of private action changes and windup snapshots.
    // 11 + 10 bits at four GU frames cover the full 120 s flame and 64 s steam.
    fn sync_timers(&mut self, elapsed: f32) {
        if self.fx_owner != 0 {
            return;
        }
        let flags = u8::from(self.heat_blade > 0.) | (u8::from(self.steam > 0.) << 1);
        self.timer_sync_wait -= elapsed;
        if self.timer_flags == flags && (flags == 0 || self.timer_sync_wait > 0.) {
            return;
        }
        self.timer_flags = flags;
        self.timer_sync_wait = 60.;
        let sequence = self.timer_sequence.unwrap_or(0).wrapping_add(1) & 63;
        let units = |frames: f32| (frames.max(0.) as u32).div_ceil(4);
        let payload = (u32::from(sequence) << 21)
            | (units(self.steam).min(1023) << 11)
            | units(self.heat_blade).min(2047);
        if remote::send_position_event(crate::STYLE_ID, self.actor, payload) {
            self.timer_sequence = Some(sequence);
        }
    }

    fn ignite(&mut self) {
        self.heat_blade = program::timer(program::IGNITION);
        self.ignition_cooldown = 0.;
        unsafe {
            fx::ignition(self.actor);
            sound::ignition(self.actor);
            if self.controlled {
                heat::lock(self.actor);
                sound::PAD.play(self.actor, 0);
            }
        }
    }

    fn publish_hud(&self) {
        if self.fx_owner != 0 {
            return;
        }
        let hud = IgnitionHud {
            owner: (self.actor, self.equipment),
            active: self.heat_blade,
            cooldown: self.ignition_cooldown,
            cooldown_total: self.ignition_cooldown_total,
            quick_reload: self.quick_reload,
        };
        IGNITION_HUD.with(self.actor, |current| *current = Some(hud));
    }

    fn tick_ignition(&mut self, dt: f32) {
        let held = dt.min(self.breath_lock);
        if held > 0. {
            self.breath_lock -= held;
            unsafe { heat::set_breath(self.actor, self.breath_lock) };
        }
        let dt = dt - held;
        let cooling_time = (dt - self.heat_blade).max(0.);
        if self.heat_blade > 0. && dt >= self.heat_blade {
            self.ignition_cooldown = program::timer(program::IGNITION_COOLDOWN);
            if self.controlled {
                unsafe {
                    heat::unlock(self.actor, true);
                    if shell::artillery_expert(self.actor) {
                        self.ignition_cooldown *= 0.5;
                    }
                }
            }
            self.ignition_cooldown_total = self.ignition_cooldown;
            self.flame.stop();
        }
        self.heat_blade = (self.heat_blade - dt).max(0.);
        self.ignition_cooldown = (self.ignition_cooldown - cooling_time).max(0.);
    }

    fn tick(&mut self, input: &Input) -> bool {
        let actor = self.actor;
        unsafe {
            let dt = read::<f32>(actor, 28).max(0.);
            let yaw = movement::command_stick_yaw(actor);
            self.afterblasts.advance(actor, dt);
            self.tick_ignition(dt);
            self.quick_reload = (self.quick_reload - dt).max(0.);
            self.poise = (self.poise - dt).max(0.);
            let sprint = self.sprint.update(input, dt);
            let current = action::current(actor);
            if current == (32, 0) {
                motion::finish_guard_raise(actor);
            }
            let (group, slot) = current;
            let state = action::custom_id(group, slot);
            let guarding = matches!(current, (32, 0 | 1 | 6 | 9));
            // 27CA28 resolves R+X (0x80) and R+A (0x100) before seeing a
            // third key on the next poll. Keep that poll available if the
            // pair did not already start a move or leave this action.
            let completing_guard_pair =
                self.guard_pair == Some(current) && attack_chord_pressed(actor);
            self.guard_pair = (read::<u32>(actor, 5188) & 0x180 != 0).then_some(current);
            let x = input.weapon_command(0) || input.weapon_command(1);
            let directed_x = self.attack_direction.sample(
                actor,
                if x { PadButton::X as u16 } else { 0 },
                yaw.is_some(),
            );
            let guard_down = guard_held(actor, input.command(27))
                || state == Some(program::SPRINT)
                    && read::<u16>(actor, 5116) & guard_shoulder() != 0;
            let buttons = commands_pressed(
                actor,
                input,
                guard_down,
                if movement::ground_idle(current) {
                    directed_x
                } else {
                    yaw.is_some()
                },
                sprint,
                completing_guard_pair,
                state,
            );
            let area = read(actor, 4180);
            let same_area = self.area == area;
            if !same_area {
                self.pending_transition = None;
                self.sprint_reload = false;
                self.sprint_shot = false;
                self.chamber_press = false;
            }
            if !same_area || state.is_none() {
                self.flame.stop();
            } else {
                self.flame.update(actor, dt);
            }
            self.area = area;
            self.update_muzzle(state, dt, same_area && read::<u8>(actor, 10057) & 1 != 0);
            if let Some(state) = state {
                if self.cursor.as_ref().is_none_or(|c| c.state != program::source_state(state))
                    || read::<u8>(actor, 5) == 0
                {
                    self.start(state);
                    if state == program::SPRINT {
                        self.sprint_reload = buttons & (1 << 8) != 0 && shell::can_reload(actor);
                    }
                } else if read::<u16>(actor, 1204) == self.packed {
                    self.advance(Some(input), buttons, yaw, dt);
                } else {
                    self.finish();
                }
                return true;
            }
            let was_sprint = self
                .cursor
                .take()
                .is_some_and(|c| c.state == program::SPRINT);
            let drawn = native!(0x2a2444, actor) != 0;
            let ground = movement::ground_idle((group, slot));
            self.sprint
                .on_native(actor, (group, slot), ground, drawn, was_sprint);
            let clip = motion::source(actor, read(actor, 1204));
            let sample = MotionFrame::sample(actor);
            sound::update(&mut self.sound, actor, clip, sample.frame, None);
            if let Some(clip) = clip {
                fx::update(&mut self.motion_fx, actor, clip, sample);
            }
            // FZ w09 states 68 / 69 use the landed launch direction.
            if let Some(state) = knockback_recovery(actor, current, drawn, input, [69, 68]) {
                return self.begin(state);
            }
            // Preserve follow-ups if a native action forces a GU evade.
            if drawn && (group, slot) == (1, 6) && sample.frame >= 30.
                && self.hop_followup(buttons, yaw)
            {
                return true;
            }
            if !drawn && (ground || movement::sheathed_movement(current)) {
                // GU's sheathed sprint can mask the filtered face-button edge.
                let running_chord = movement::sheathed_movement(current)
                    && motion::ground_draw(actor) == program::DRAW_SWEEP
                    && {
                        let pad = Pad::sample(actor);
                        pad.pressed(PadButton::X) || pad.pressed(PadButton::A)
                    };
                if (buttons & (1 << 5) != 0
                    || buttons & (1 << 7) == 0 && (attack_chord_pressed(actor) || running_chord))
                    && action::enter_draw_attack(actor, program::DRAW_SWEEP)
                {
                    self.start(program::DRAW_SWEEP);
                    return true;
                }
            }
            if !(ground || guarding) || !drawn {
                return false;
            }
            if action::activate_hunter_art(actor) {
                return true;
            }
            if buttons & (1 << 13) != 0
                && matches!(current, (32, 0 | 1 | 9))
                && !action::waiting_to_start(actor)
                && strong_guard_stamina(actor)
            {
                return self.begin(program::STRONG_GUARD);
            }
            if buttons & 2 != 0 {
                return self.begin(66);
            }
            if buttons & (1 << 8) != 0 && shell::can_reload(actor) {
                return self.begin(5);
            }
            if (guarding || guard_down) && buttons & (1 << 3) != 0 {
                return self.begin(2);
            }
            if buttons & (1 << 7) != 0 {
                return self.transition(101, yaw);
            }
            if buttons & 1 != 0 {
                return self.begin(program::BACK_HOP);
            }
            if buttons & (1 << 12) != 0 {
                return self.transition(106, yaw);
            }
            if buttons & (1 << 6) != 0 {
                // 81207D84 uses the full entry from an idle drawn stance.
                return self.begin(if !self.can_fire() {
                    program::EMPTY
                } else if self.heat_blade > 0. {
                    33
                } else {
                    23
                });
            }
            if sprint && read::<f32>(actor, 5088) > 0.
                || self
                    .sprint
                    .ready(yaw.is_some(), read::<f32>(actor, 5088) > 0.)
            {
                return self.begin(program::SPRINT);
            }
            if buttons & (1 << 5) != 0 {
                return self.begin(4);
            }
            if buttons & (1 << 4) != 0 {
                return self.begin(6);
            }
            if buttons & (1 << 3) != 0 {
                return self.begin(0);
            }
            false
        }
    }
}

unsafe fn ignition_strike(actor: u32, id: u16, frame: f32, late: f32) {
    let Some((row, element_base)) = program::ignition_strike(id) else {
        return;
    };
    let Some(window) = HitWindow::new(row.start, row.duration, frame, late) else {
        return;
    };
    unsafe {
        let Some(shape) = IGNITION_SHAPE.load() else { return };
        let attribute = match ballistics::weapon_element(actor).0 {
            Element::FIRE => 0x10,
            Element::WATER => 0x20,
            Element::THUNDER => 0x40,
            Element::DRAGON => 0x80,
            Element::ICE => 0x200,
            _ => 0,
        };
        // 81DBE87E uses w09 parameters +292 for a weapon without an element.
        let power = row.power + if attribute == 0 { 4 } else { 0 };
        let followup = Attack {
            template: 1,
            power,
            delay: window.delay,
            duration: window.duration,
            flags: Attack::SECONDARY | (Attack::WEAPON_MODIFIERS & !(1 << 1)),
            shape: shape.as_raw(),
            no_sharpness_cost: 1,
        };
        if HitPolicy::DEFAULT
            .hitstop(mhfz_sdk::combat::attacker_hitstop(row.source_hitstop))
            .submit(actor, &followup)
        {
            let contact = actor + melee::BLADE_CONTACT_OFFSETS[1];
            if read::<i16>(contact, 144) < 100 {
                write(contact, 144, 100i16);
            }
            if attribute != 0 {
                let level = native!(0x27c708, actor, 28).clamp(1, 9) as u16;
                // Fill the GU element fields after 2B72D4 initializes the blade.
                write(contact, 72, read::<u32>(contact, 72) | attribute);
                write(contact, 80, element_base + 2 * (level - 1));
            }
        }
    }
}

fn guard_shoulder() -> u16 {
    if unsafe { mhgu_sdk::weapon::style::input::auxiliary_shoulder_mask() } == 0x40 {
        PadButton::Zr as u16
    } else {
        PadButton::R as u16
    }
}

fn guard_held(actor: u32, guard_command: bool) -> bool {
    guard_command || unsafe { read::<u16>(actor, 5108) & guard_shoulder() != 0 }
}

unsafe fn strong_guard_stamina(actor: u32) -> bool {
    unsafe { read::<f32>(actor, 5088) > 150. }
}

fn commands_pressed(
    actor: u32,
    input: &Input,
    r: bool,
    directed_x: bool,
    sprint: bool,
    completing_guard_pair: bool,
    state: Option<u8>,
) -> u32 {
    let evade = input.command(3) && unsafe { read::<f32>(actor, 5088) >= 150. };
    let pair = unsafe { read::<u32>(actor, 5188) };
    let x = input.weapon_command(0) || input.weapon_command(1);
    let a = input.weapon_command(2);
    // 2A79CC saves the current and previous physical edges before filtering.
    // Recover a sprint chord even when the first key was released on the next poll.
    let run_reload = state == Some(program::SPRINT) && unsafe {
        let chord = PadButton::A as u16 | guard_shoulder();
        let held = read::<u16>(actor, 5108) | read::<u16>(actor, 5116);
        let pressed = read::<u16>(actor, 5112) | read::<u16>(actor, 5124);
        let recent = pressed | read::<u16>(actor, 5128);
        pair & 0x100 != 0
            || pressed & chord != 0 && (held | recent) & chord == chord
                && (held | pressed) & PadButton::X as u16 == 0
    };
    let guard_shot = input.weapon_command(3)
        || (r && (pair & 0x100 != 0 || input.weapon_command(24)))
        || run_reload;
    let guard_thrust = r && (input.weapon_command(7) || input.command(16));
    let rising = input.weapon_command(5);
    // GU may emit ordinary X+A when the guard shoulder is already held.
    let wyvern_fire =
        (r && (rising || completing_guard_pair)) || unsafe { attack_chord_with_shoulder(actor) };
    let shoulder_x = r && (pair & 0x80 != 0 || guard_thrust || x);
    let propulsion = !wyvern_fire
        && !guard_shot
        && r
        && (evade || unsafe { read::<u16>(actor, 5112) } & PadButton::B as u16 != 0)
        && unsafe { read::<f32>(actor, 5088) >= 150. };
    let mut bits = u32::from(evade && !propulsion)
        | (u32::from(propulsion) << 1) | (u32::from(sprint) << 2);
    if wyvern_fire {
        bits |= 1 << 7;
    } else if guard_shot {
        // FZ w09 accepts command 6 from guard thrusts, propulsion and sweeps.
        // GU reports the same face edge as its shoulder+A command.
        bits |= if state.is_some_and(program::is_sweep)
            || matches!(state, Some(2 | 15 | 16 | 21 | 22 | 66))
        {
            1 << 6
        } else {
            1 << 8
        };
    } else if rising {
        bits |= 1 << 5;
    } else if a {
        bits |= 1 << 6;
    } else if !propulsion && (x || shoulder_x) {
        bits |= 1 << 3;
        if directed_x {
            bits |= 1 << 4;
        }
    }
    if r && !wyvern_fire && !guard_thrust && !guard_shot && !propulsion {
        bits |= 1 << 9;
    }
    let strong_guard = r && bits & ((1 << 1) | (1 << 3) | (1 << 5) | (1 << 7) | (1 << 8)) == 0
        && unsafe {
            let mask = mhgu_sdk::weapon::style::input::special_attack_mask()
                | 0x1000
                | PadButton::Y as u16;
            (read::<u16>(actor, 5108) | read::<u16>(actor, 5116)) & mask != 0
        };
    // Command 8 is an edge. Strong guard needs the held special input.
    if strong_guard {
        bits |= 1 << 13;
    } else if input.command(8) {
        bits |= 1 << 12;
    }
    bits
}

pub(super) unsafe extern "C" fn strong_guard(
    actor: u32,
) -> *const mhgu_sdk::weapon::style::guard::InPlaceGuard {
    use mhgu_sdk::weapon::style::guard::InPlaceGuard;
    static RULE: InPlaceGuard = InPlaceGuard {
        half_angle: 0x8000,
        settle: settle_strong_guard,
    };
    static FRONT: InPlaceGuard = InPlaceGuard {
        half_angle: 20025, // mhfdat +0x65c, w09 base half-angle of 110 degrees.
        settle: settle_guard_startup,
    };
    let (group, slot) = unsafe { action::current(actor) };
    if unsafe { action::waiting_to_start(actor) || !strong_guard_stamina(actor) } {
        return core::ptr::null();
    }
    match action::custom_id(group, slot) {
        Some(program::STRONG_GUARD) => {
            let sample = unsafe { MotionFrame::sample(actor) };
            if sample.blend > 0. || sample.next < program::STRONG_GUARD_FRONT {
                core::ptr::null()
            } else if sample.next < program::STRONG_GUARD_ACTIVE {
                &FRONT
            } else {
                &RULE
            }
        }
        Some(program::STRONG_GUARD_IMPACT | program::STRONG_GUARD_RESUME | program::STRONG_GUARD_WALK) =>
            &RULE,
        _ => core::ptr::null(),
    }
}

unsafe extern "C" fn settle_guard_startup(actor: u32, _: u16, _: u32, damage: i32) -> i32 {
    // 81744DA0 selects ordinary recoil 2:10 before the full stance opens.
    unsafe { native!(0x2ab670, actor, 32, 5, 0) };
    damage / 4
}

unsafe extern "C" fn settle_strong_guard(actor: u32, angle: u16, power: u32, damage: i32) -> i32 {
    // FZ 81742486 adds a guard tier up to the higher Guard skill's cap.
    // 81744DA0 uses 2:97 for strong frontal hits and 2:6 for rear hits.
    unsafe {
        let guard_two = [168, 279, 297].into_iter().any(|skill| hunter::has_skill(actor, skill));
        let heavy = (if guard_two { power } else { power.saturating_sub(10) }) >= 40;
        if angle > 0x4000 {
            action::enter(actor, program::STRONG_GUARD_REAR);
        } else if heavy {
            action::enter(actor, program::STRONG_GUARD_IMPACT);
        }
        if heavy || angle > 0x4000 {
            if guard_two {
                damage / 8
            } else if hunter::has_skill(actor, 169) {
                damage.saturating_mul(3) / 16
            } else {
                damage / 4
            }
        } else {
            0
        }
    }
}

pub(super) unsafe extern "C" fn guard_policy(
    actor: u32,
    result: *mut mhgu_sdk::weapon::style::guard::GuardResult,
) -> mhgu_sdk::weapon::style::guard::Decision {
    use mhgu_sdk::weapon::style::guard::{Decision, GuardResult};
    let current = unsafe { action::current(actor) };
    let Some(state) = action::custom_id(current.0, current.1) else {
        return Decision::Native;
    };
    let open = BATTLES.try_with(actor, |saved| {
        saved
            .as_ref()
            .filter(|b| b.actor == actor)
            .and_then(|b| b.cursor.as_ref())
            .is_some_and(|c| {
                c.state == state
                    && matches!(state, 3 | 37 | 38 | 47 | 49)
                    && c.time.step == 1
            })
    });
    if open != Some(true) || unsafe { action::waiting_to_start(actor) } {
        return Decision::Reject;
    }
    unsafe {
        result.write(GuardResult {
            invulnerability: PRECISE_GUARD_IMPACT,
            ..GuardResult::default()
        });
    }
    Decision::InPlace
}

unsafe fn with_controlled<T>(actor: u32, visit: impl FnOnce(&mut Battle) -> T) -> Option<T> {
    BATTLES.try_with(actor, |saved| unsafe {
        let equipment = read(actor, 5060);
        if saved
            .as_ref()
            .is_none_or(|b| (b.actor, b.equipment) != (actor, equipment))
        {
            if let Some(old) = saved.as_ref() {
                heat::unlock(if old.actor == actor { actor } else { 0 }, false);
            }
            *saved = Some(Battle {
                actor,
                equipment,
                controlled: true,
                fx_owner: mhfz_sdk::weapon::effect_bank(actor),
                ..Battle::default()
            });
        }
        let battle = saved.as_mut().unwrap();
        let result = visit(battle);
        battle.publish_hud();
        result
    })
}

pub(super) unsafe fn dragon_breath(actor: u32, duration: f32) {
    unsafe {
        with_controlled(actor, |battle| {
            battle.breath_lock = duration;
            heat::set_breath(actor, duration);
            battle.ignite();
            // Refresh a peer's flame even when we were already ignited.
            battle.timer_sync_wait = 0.;
            battle.sync_timers(0.);
        });
    }
}

pub(super) unsafe extern "C" fn update(actor: u32, input: &Input) -> u32 {
    let handled = unsafe {
        with_controlled(actor, |battle| {
            let handled = battle.tick(input);
            battle.sync_timers(read::<f32>(actor, 28));
            handled
        })
    }.unwrap_or(false);
    if handled { 0 } else { PASS }
}

pub(super) unsafe extern "C" fn suspend(actor: u32) {
    BATTLES.try_with(actor, |saved| {
        if let Some(b) = saved {
            b.flame.stop();
            b.muzzle.stop();
            *b = Battle {
                actor: b.actor,
                equipment: b.equipment,
                fx_owner: b.fx_owner,
                controlled: true,
                area: b.area,
                heat_blade: b.heat_blade,
                breath_lock: b.breath_lock,
                ignition_cooldown: b.ignition_cooldown,
                ignition_cooldown_total: b.ignition_cooldown_total,
                quick_reload: b.quick_reload,
                rounds: b.rounds,
                chambered: b.chambered,
                overchambered: b.overchambered,
                synced_ammo: b.synced_ammo,
                timer_sequence: b.timer_sequence,
                ..Battle::default()
            };
        }
    });
    DISCHARGE.remove(actor);
    unsafe { heat::unlock(actor, false) };
}

pub(super) unsafe extern "C" fn resume(actor: u32, _peer: bool, _value: u16) -> bool {
    // A suspended ignition leaves sharpness available to the next owner.
    // Reacquire it only for the same weapon, using its current edge as the baseline.
    let equipment = unsafe { read(actor, 5060) };
    BATTLES.try_with(actor, |saved| {
        if let Some(b) = saved
            .as_ref()
            .filter(|b| b.actor == actor && b.equipment == equipment)
        {
            if b.heat_blade > 0. {
                unsafe { heat::lock(actor) };
            }
            if b.breath_lock > 0. {
                unsafe { heat::set_breath(actor, b.breath_lock) };
            }
        }
    });
    true
}

pub(super) unsafe extern "C" fn exit(actor: u32, reason: ExitReason) {
    BATTLES.remove(actor);
    if reason == ExitReason::Retired {
        heat::retire(actor);
    } else {
        unsafe { heat::unlock(actor, false) };
    }
    IGNITION_HUD.remove(actor);
    DISCHARGE.remove(actor);
}

pub unsafe extern "C" fn request(actor: u32, raw: *const ActionRequest) -> u32 {
    let request = unsafe { &*raw };
    let (group, current) = unsafe { action::current(actor) };
    if request.draw_route {
        return if request.slot == 3 {
            u32::from(unsafe { motion::ground_draw(actor) })
        } else {
            PASS
        };
    }
    if unsafe { native!(0x2a2444, actor) } == 0 && request.slot == 3 {
        return u32::from(unsafe { motion::ground_draw(actor) });
    }
    // GU 11AFFE4 requests the tier's Wyvern Fire at the end of the
    // AA Flare lift. 11B0244 owns firing, barrel feedback and recovery.
    if group == action::GROUP && matches!(current, 98..=100) && request.slot == current + 37 {
        return NATIVE_ACTION;
    }
    if matches!(request.slot, 50 | 58 | 94 | 65..=67 | 77..=82 | 95..=97)
        || (group == action::GROUP
            && matches!(current, 65..=89 | 95..=103)
            && matches!(request.slot, 65..=89 | 95..=103))
    {
        NATIVE_ACTION
    } else {
        PASS
    }
}

// GU sends its action before the first animation event consumes or reloads shells.
unsafe extern "C" fn encode_state(actor: u32) -> u8 {
    let (group, slot) = unsafe { action::current(actor) };
    match action::custom_id(group, slot).map(program::source_state) {
        Some(program::HEAT_BLADE) if unsafe { shell::artillery_expert(actor) } => SKILL_MOTION,
        Some(state)
            if (state == 59 || program::high_wyvern(state))
                && unsafe { shell::reduced_recoil(actor, false) } =>
        {
            SKILL_MOTION
        }
        Some(state @ (48 | 50 | 73 | 74)) => DISCHARGE.with(actor, |slot| {
            slot.filter(|&(action, _)| action == state)
                .map_or(u8::MAX, |(_, count)| count.saturating_sub(1))
        }),
        Some(_) => unsafe { shell::ammo(actor) },
        None => u8::MAX,
    }
}

unsafe extern "C" fn decode_state(actor: u32, value: u8) {
    unsafe {
        if read::<u8>(actor, 5) != 0 {
            return;
        }
        let (group, slot) = action::current(actor);
        let Some(state) = action::custom_id(group, slot) else {
            return;
        };
        let Some(index) = Roster::current().and_then(|r| r.peer_index(actor)) else {
            return;
        };
        BATTLES.update_peer(index, actor, |saved, _| {
            let battle = saved.get_or_insert_with(|| Battle {
                actor,
                fx_owner: index + 1,
                ..Battle::default()
            });
            battle.received_state = (value != u8::MAX).then_some((program::source_state(state), value));
            battle.received_windup = None;
        });
    }
}

pub(super) extern "C" fn receive_timers(event: &remote::PositionEvent) {
    let actor = event.actor;
    let Some(index) = (unsafe { Roster::current() }).and_then(|r| r.peer_index(actor)) else {
        return;
    };
    let sequence = (event.payload >> 21) as u8;
    BATTLES.update_peer(index, actor, |saved, _| {
        let battle = saved.get_or_insert_with(|| Battle {
            actor,
            fx_owner: index + 1,
            ..Battle::default()
        });
        if battle.timer_sync_wait > 0.
            && battle
                .timer_sequence
                .is_some_and(|last| !matches!(sequence.wrapping_sub(last) & 63, 1..=31))
        {
            return;
        }
        battle.timer_sequence = Some(sequence);
        battle.timer_sync_wait = 240.;
        let heat = 4. * (event.payload & 2047) as f32;
        let steam = 4. * ((event.payload >> 11) & 1023) as f32;
        if battle.heat_blade > 0. && heat == 0. {
            battle.flame.stop();
        }
        if battle.steam > 0. && steam == 0. {
            battle.muzzle.stop();
        }
        battle.heat_blade = heat;
        battle.steam = steam;
    });
}

pub(super) static POSITION: remote::PositionState = remote::PositionState {
    encode: encode_windup,
    decode: decode_windup,
};

unsafe extern "C" fn encode_windup(actor: u32) -> remote::PositionSample {
    let value = BATTLES
        .try_with(actor, |saved| {
            let battle = saved.as_ref().filter(|b| b.actor == actor)?;
            let cursor = battle.cursor.as_ref()?;
            if cursor.time.step != 1 {
                return None;
            }
            match cursor.state {
                3 | 37 | 38 => Some((20 + battle.aim / 5) as u8),
                47 | 49 => battle.chambered.checked_sub(1),
                _ => None,
            }
        })
        .flatten();
    remote::PositionSample {
        action: value.unwrap_or(u8::MAX),
        weapon: u8::MAX,
    }
}

unsafe extern "C" fn decode_windup(actor: u32, sample: remote::PositionSample) {
    let (group, slot) = unsafe { action::current(actor) };
    let Some(state) = action::custom_id(group, slot) else {
        return;
    };
    let valid = match state {
        3 => sample.action <= 40,
        37 => sample.action <= 20,
        38 => (20..=40).contains(&sample.action),
        47 | 49 => sample.action <= 7,
        _ => false,
    };
    if valid && let Some(index) = unsafe { Roster::current() }.and_then(|r| r.peer_index(actor)) {
        BATTLES.update_peer(index, actor, |saved, _| {
            if let Some(battle) = saved {
                battle.received_windup = Some((state, sample.action));
            }
        });
    }
}

pub(super) static PLAYBACK: remote::Playback = remote::Playback {
    tick: peer,
    observe: Some(observe),
    action_state: Some(&remote::ActionState {
        encode: encode_state,
        decode: decode_state,
    }),
};

pub(super) fn reset_peers() {
    // A new quest can reuse both the roster slot and actor address while
    // the previous hunter still had a delayed blast pending.
    for index in 0..remote::PLAYER_COUNT {
        BATTLES.update_peer(index, 0, |_, _| {});
    }
}

unsafe extern "C" fn peer(actor: u32, state: u8) {
    unsafe {
        let Some(index) = Roster::current().and_then(|r| r.peer_index(actor)) else {
            return;
        };
        if !program::ACTIONS.contains(state)
            || hunter::equipped_weapon(actor) != Some(crate::WEAPON)
            || !hunter::local()
                .is_some_and(|local| hunter::visible_to(actor, local))
        {
            return;
        }
        BATTLES.update_peer(index, actor, |state_slot, _| {
            let battle = state_slot.get_or_insert_with(|| Battle {
                actor,
                fx_owner: index + 1,
                ..Battle::default()
            });
            if action::waiting_to_start(actor) {
                battle.start(state);
            } else if battle.cursor.as_ref().is_some_and(|cursor| cursor.state == program::source_state(state))
                && read::<u16>(actor, 1204) == battle.packed
            {
                let dt = read::<f32>(actor, 28).max(0.);
                battle.advance(None, 0, None, dt);
                if let Some((_, value)) = battle.received_windup.filter(|&(id, _)| id == state)
                    && battle.cursor.as_ref().is_some_and(|c| c.time.step == 1)
                {
                    if matches!(state, 3 | 37 | 38) {
                        battle.hold_wyvern_pose(state, (value as i8 - 20) * 5);
                    } else if battle.synced_ammo && value + 1 > battle.chambered {
                        let added = value + 1 - battle.chambered;
                        shell::consume(actor, added);
                        battle.chambered += added;
                        fx::chamber(actor, true);
                        fx::casings(actor, added);
                    }
                }
            }
        });
    }
}

unsafe extern "C" fn observe(local: u32) {
    unsafe {
        BATTLES.visit_peers(crate::WEAPON, |_, actor, battle| {
            let elapsed = read::<f32>(actor, 28).max(0.);
            battle.timer_sync_wait -= elapsed;
            battle.tick_ignition(elapsed);
            battle.quick_reload = (battle.quick_reload - elapsed).max(0.);
            let (group, slot) = action::current(actor);
            if (group, slot) == (32, 0) { motion::finish_guard_raise(actor); }
            let state = action::custom_id(group, slot);
            let same_area = hunter::visible_to(actor, local);
            if same_area {
                battle.afterblasts.advance(actor, elapsed);
            } else {
                battle.afterblasts = shell::Afterblasts::default();
            }
            battle.update_muzzle(
                state,
                elapsed,
                same_area && read::<u8>(actor, 10057) & 1 != 0,
            );
            if state.is_none() || !same_area {
                battle.flame.stop();
                battle.cursor = None;
                if !same_area {
                    battle.quick_reload = 0.;
                }
            } else {
                battle.flame.update(actor, elapsed);
            }
        });
    }
}
