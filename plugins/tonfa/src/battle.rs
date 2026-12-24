use crate::{
    media, motion,
    program::{self, eligible},
};
use mhfz_sdk::{
    action::{Cursor, Time, blend_ticks},
    combat::{GU_EVADE_BASE_FRAMES, evade_bonus_frames},
    effects::MotionClock,
};
use mhgu_sdk::combat::hit::take_deflection;
use mhgu_sdk::weapon::controller::ExitReason;
use mhgu_sdk::{
    character::Character,
    combat::melee,
    hunter,
    hunter::party::HunterStates,
    motion::MotionFrame,
    weapon::style::{
        Input, PASS, action,
        input::{self, Pad, PadButton},
        movement,
        remote::{self, Roster},
    },
};

#[derive(Default)]
struct Battle {
    actor: u32,
    cursor: Option<Cursor>,
    packed: u16,
    form: u8,
    charged: bool,
    charge_fx: crate::fx::Charge,
    hop_follow: Option<u8>,
    plume_in: f32,
    release_pending: bool,
    poise: bool,
    guard_point: bool,
    peer_tier: u8,
    peer_evade_bonus: bool,
    peer_evade_pulse: crate::fx::EvadeBonusLights,
    punch_count: u8,
    dance_lights: crate::fx::DanceLights,
    punch: mhfz_sdk::effects::MotionClock,
    audio: MotionClock,
    particles: crate::fx::Timeline,
    pistons: crate::piston::Pistons,
    flight: crate::flight::Flight,
    recovery: crate::recovery::Recovery,
    airborne: bool,
    sprint: mhfz_sdk::sprint::Sprint,
}
static BATTLES: HunterStates<Option<Battle>> = HunterStates::new(|| None);
pub static PLAYBACK: remote::Playback = remote::Playback {
    tick: peer,
    observe: Some(observe),
    action_state: Some(&remote::ActionState {
        encode: encode_tier,
        decode: decode_tier,
    }),
};

pub static POSITION: remote::PositionState = remote::PositionState {
    encode: encode_position,
    decode: decode_position,
};

unsafe extern "C" fn encode_tier(actor: u32) -> u8 {
    crate::gauge::sample(actor).action
}
unsafe extern "C" fn encode_position(actor: u32) -> remote::PositionSample {
    crate::gauge::sample(actor)
}
unsafe extern "C" fn decode_tier(actor: u32, tier: u8) {
    unsafe {
        decode_position(
            actor,
            remote::PositionSample {
                action: tier,
                weapon: u8::MAX,
            },
        )
    }
}
unsafe extern "C" fn decode_position(actor: u32, sample: remote::PositionSample) {
    let Some(index) = (unsafe { Roster::current() }).and_then(|r| r.peer_index(actor)) else {
        return;
    };
    BATTLES.update_peer(index, actor, |slot, _| {
        let b = slot.get_or_insert_with(|| Battle::new(actor));
        if sample.weapon <= 3 {
            b.form = sample.weapon & 2;
            let bonus = sample.weapon & 1 != 0;
            if bonus && !b.peer_evade_bonus && unsafe { hunter::in_displayed_area(actor) } {
                crate::fx::evade_bonus(actor);
                b.peer_evade_pulse.reset();
            }
            b.peer_evade_bonus = bonus;
        }
        if sample.action <= 5 {
            b.peer_tier = sample.action;
        }
    });
}
unsafe extern "C" fn observe(local: u32) {
    let roster = unsafe { Roster::current() };
    for index in 0..remote::PLAYER_COUNT {
        let actor = roster
            .as_ref()
            .and_then(|r| r.peer(index))
            .filter(|&a| {
                remote::is_position_event_peer(crate::STYLE.id, a)
                    && unsafe { hunter::visible_to(a, local) }
            })
            .unwrap_or(0);
        BATTLES.update_peer(index, actor, |slot, _| {
            if let Some(b) = slot {
                let (group, id) = unsafe { action::current(actor) };
                if !action::custom(group, id) {
                    unsafe { b.public(actor) };
                }
                if b.peer_evade_pulse.advance(
                    b.peer_evade_bonus && unsafe { action::weapon_drawn(actor) },
                    mhgu_sdk::combat::collision::scene_frames(),
                ) {
                    crate::fx::evade_bonus_pulse(actor);
                }
            }
        });
    }
}

fn commands(actor: u32, special: bool, dash: bool, stroke: Option<crate::controls::Stroke>) -> u32 {
    use PadButton::*;
    if stroke.is_some_and(|stroke| stroke.item_selector) {
        return 1 << 12;
    }
    let pad = unsafe { Pad::sample(actor) };
    let held = |key: PadButton| stroke.map_or_else(|| pad.held(key), |s| s.held & key as u16 != 0);
    let pressed =
        |key: PadButton| stroke.map_or_else(|| pad.pressed(key), |s| s.keys & key as u16 != 0);
    let down = |key: PadButton| stroke.map_or_else(|| pad.held(key), |s| s.down & key as u16 != 0);
    let modifier = held(R);
    let chord = held(X) && held(A) && (pressed(X) || pressed(A));
    let x = pressed(X);
    let a = pressed(A);
    let b = pressed(B);
    let special = special
        || chord
        || stroke.is_some_and(|s| {
            s.keys & (crate::controls::SPECIAL | unsafe { input::special_attack_mask() }) != 0
        });
    let ex_evade = modifier && pressed(Y);
    let direction = if ex_evade {
        1u32 << directional(actor, [13, 16, 14, 15])
    } else {
        0
    };
    let flags = [
        (0, b && !modifier),
        (1, b && modifier),
        (2, x && !modifier && !chord),
        (3, a && !modifier && !chord),
        (4, !down(X)),
        (5, special && !modifier),
        (6, x && modifier && !chord),
        (7, a && modifier && !chord),
        (11, dash),
        (12, true),
        (18, ex_evade),
        (19, modifier && special),
        (20, !down(R)),
        (21, !down(X)),
        (22, down(R)),
        (24, modifier && held(Y)),
        (25, modifier && pressed(Y)),
    ];
    flags
        .into_iter()
        .fold(direction, |mask, (id, on)| mask | (u32::from(on) << id))
}

// FZ 81ED215E and the jump table at 81ED2218 select signed X/Z travel.
// Diagonal entries use sqrt(300² + 300²) on each requested axis.
unsafe fn extended_step(actor: u32, state: u8, sample: MotionFrame) {
    use mhfz_sdk::combat::{EvadeClock, EvadeDistance};
    let (side, forward) = match state {
        6 | 112 => (1, 0),
        7 | 113 => (-1, 0),
        100 | 106 => (1, 1),
        101 | 107 => (0, 1),
        102 | 108 => (-1, 1),
        103 | 109 => (-1, -1),
        104 | 110 => (0, -1),
        105 | 111 => (1, -1),
        _ => return,
    };
    let (start, end) = if state <= 7 { (10., 70.) } else { (0., 30.) };
    let distance = if side != 0 && forward != 0 {
        300. * core::f32::consts::SQRT_2
    } else {
        300.
    };
    if side != 0 {
        unsafe {
            EvadeDistance::side(side as f32 * distance, start, end).apply(
                actor,
                sample,
                EvadeClock::WeaponTick,
            )
        };
    }
    if forward != 0 {
        unsafe {
            EvadeDistance::forward(forward as f32 * distance, start, end).apply(
                actor,
                sample,
                EvadeClock::WeaponTick,
            )
        };
    }
}

fn directional(actor: u32, choices: [u8; 4]) -> u8 {
    direction_choice(unsafe { movement::command_stick_yaw(actor) }, choices)
}

fn direction_choice(yaw: Option<u16>, choices: [u8; 4]) -> u8 {
    let angle = yaw.unwrap_or(0);
    // 8183A826 and 81ECD1BE test rear first; 0xe000 still belongs to the side.
    choices[match angle {
        0x6000..=0xa000 => 2,
        0x2000..0x6000 => 1,
        0xa001..=0xe000 => 3,
        _ => 0,
    }]
}

fn hop_follow(actor: u32, keys: u32, frame: f32, receive: f32, stamina: bool) -> Option<u8> {
    // 81ECEBE4 buffers a weapon input or a dash. A weapon input can
    // replace a dash before the hop's execution gate.
    if frame >= receive {
        for (key, target) in [
            (1, 154),
            (18, 159),
            (6, 39),
            (2, 140),
            (7, 35),
            (3, 49),
            (19, 57),
            (5, 5),
        ] {
            if keys & (1 << key) != 0
                && (key != 1 || stamina)
                && (!matches!(key, 18 | 19) || crate::gauge::ready(actor))
            {
                return Some(target);
            }
        }
    }
    (keys & (1 << 11) != 0).then_some(158)
}

fn hop_window(clip: u16) -> (f32, f32) {
    // 817DC140/817DC19E use different gates for the back hop.
    if clip == 1014 { (10., 40.) } else { (0., 30.) }
}

// 81ECD078 chooses the follow-up from the current stick after a lateral dodge.
fn lateral_follow(actor: u32, left: bool) -> u8 {
    let Some(yaw) = (unsafe { movement::command_stick_yaw(actor) }) else {
        return if left { 6 } else { 7 };
    };
    let (l, r) = match yaw as i16 {
        -4004..=4004 => (107, 101),
        4005..=12379 => (108, 102),
        12380..=16384 => (108, 7),
        16385..=20388 => (109, 7),
        20389..=28763 => (109, 103),
        -28763..=-20389 => (111, 105),
        -20388..=-16385 => (6, 105),
        -16384..=-12380 => (6, 106),
        -12379..=-4005 => (106, 100),
        _ => (110, 104),
    };
    if left { l } else { r }
}

// 81ECD1BE gives the rear sector both 135-degree boundaries.
fn repeat_hop_direction(actor: u32) -> u8 {
    program::HOP + 4 + directional(actor, [0, 1, 2, 3])
}

unsafe fn start_airborne(actor: u32) {
    unsafe {
        action::start_airborne_weapon_state(actor);
        // GU 2F4EE0 treats this flag as persistent super armor.
        // Tonfa uses its authored armor and evade events during flight.
        let flags = (actor + 10057) as *mut u8;
        flags.write(flags.read() & !0x40);
    }
}

impl Battle {
    fn new(actor: u32) -> Self {
        Self {
            actor,
            form: program::INITIAL_FORM,
            ..Self::default()
        }
    }
    unsafe fn public(&mut self, actor: u32) {
        self.cursor = None;
        self.charge_fx.clear();
        self.airborne = false;
        let sample = unsafe { MotionFrame::sample(actor) };
        self.pistons
            .advance(actor, mhgu_sdk::combat::collision::scene_frames());
        let current = unsafe { action::current(actor) };
        let clip = unsafe { motion::current_clip(actor) };
        // 81ECF5CA updates each hand on every non-private action except whetstone:
        // guard/recoil actions use guard length (a3 = 2), and all other actions
        // retract or extend each hand independently as 819070E2 moves it to/from the back.
        if clip != Some(1210) {
            let drawn = unsafe { action::weapon_drawn(actor) };
            let guard = current.0 == 32 && matches!(current.1, 0 | 1 | 3..=6 | 9);
            for side in 0..2 {
                let target = if guard {
                    if self.form == 2 { 4 } else { 1 }
                } else if motion::on_back(clip, drawn, false, sample.frame, side == 1) {
                    0
                } else {
                    1 + self.form
                };
                self.pistons.change(actor, side, target, 0.);
            }
        }
        self.pistons.publish(actor);
        let Some(clip) = clip else {
            self.particles.trails.clear();
            return;
        };
        unsafe {
            media::sample(&mut self.audio, actor, clip, sample, self.form);
            crate::fx::sample(&mut self.particles, actor, clip, sample, sample.frame);
        }
    }

    unsafe fn play(&mut self, actor: u32, cursor: &mut Cursor) -> bool {
        let Some(step) = program::step(cursor.state, cursor.time.step) else {
            return false;
        };
        let Some(packed) = (unsafe { motion::play(actor, step) }) else {
            return false;
        };
        self.packed = packed;
        if matches!(cursor.state, 46 | 59 | 87 | 91..=94 | 140) {
            let rate = match unsafe { action::ChargeSkill::equipped(actor) } {
                action::ChargeSkill::Focus => 1.25,
                action::ChargeSkill::Slow => 5. / 6.,
                action::ChargeSkill::Normal => 1.,
            };
            unsafe { action::set_motion_rate(actor, rate) };
        }
        cursor.time.cycles = 0;
        cursor.time.frame = f32::from(step.start);
        cursor.time.blend = blend_ticks(step.blend);
        self.audio.seek(step.clip, cursor.time.frame);
        self.punch.seek(step.clip, cursor.time.frame);
        self.particles.clock.seek(step.clip, cursor.time.frame);
        true
    }

    unsafe fn events(&mut self, actor: u32, cursor: &mut Cursor, local: bool) {
        let mut piston_events = [None; 2];
        while let Some((event, value, late)) = cursor.next_event() {
            match event {
                1 if value & 2 != 0 => unsafe { start_airborne(actor) },
                2 => unsafe { action::set_weapon_drawn(actor, value != 0) },
                3 => {
                    if (105..=110).contains(&value) {
                        unsafe { crate::fx::muzzle(actor, value >= 108) };
                    }
                    let (tier, evade_bonus) = if local {
                        let sample = crate::gauge::sample(actor);
                        (sample.action, sample.weapon & 1 != 0)
                    } else {
                        (self.peer_tier, self.peer_evade_bonus)
                    };
                    unsafe {
                        media::strike(
                            actor,
                            value,
                            late,
                            tier,
                            evade_bonus,
                            self.form,
                            self.punch_count,
                        )
                    };
                    if (79..=90).contains(&value) {
                        self.punch_count = self.punch_count.saturating_add(1);
                        crate::fx::fist_progress(actor, self.punch_count);
                    }
                }
                11 if local => {
                    self.poise = false;
                    unsafe {
                        ((actor + 10288) as *mut f32).write((f32::from(value) * 2. - late).max(0.))
                    };
                }
                12 if local => self.poise = true,
                13 | 14 if local => {
                    // The sprint attack (1) and kick rebound (34) also use
                    // event 14 with seven ticks, but are not evades.
                    let base = if event == 14 && value == 7 && !matches!(cursor.state, 1 | 34) {
                        GU_EVADE_BASE_FRAMES
                    } else {
                        2. * f32::from(value)
                    };
                    let bonus = if event == 14 {
                        unsafe { evade_bonus_frames(actor) }
                    } else {
                        0.
                    };
                    // 136 starts its second clip at 6, 141/142 start at 40.
                    // Only elapsed playback can count against the evade.
                    let late = if late > 0. {
                        let step = program::step(cursor.state, cursor.time.step).unwrap();
                        late.min((cursor.time.frame - f32::from(step.start)).max(0.))
                    } else {
                        late
                    };
                    unsafe {
                        // 81ECB76C assigns the new evade clock, including on
                        // a cancel out of another evade with time remaining.
                        movement::set_evade_invulnerability(actor, (base + bonus - late).max(0.))
                    };
                }
                16 if local => {
                    // 81ECB76C. Values 2/4 test Guard +2, 3/5 either Guard tier.
                    match value {
                        0 | 1 => self.guard_point = value != 0,
                        2..=5 => {
                            let tier = unsafe { mhfz_sdk::combat::guard_bonus_frames(actor) };
                            let qualified = tier >= if value & 1 == 0 { 4 } else { 2 };
                            if qualified == (value >= 4) {
                                self.guard_point = qualified;
                            }
                        }
                        _ => {}
                    }
                }
                22 => {
                    let preset = if value & 1 == 0 {
                        program::param(1542) >> 8
                    } else {
                        program::param(1544) & 255
                    };
                    unsafe { mhfz_sdk::feedback::camera(actor, preset) };
                }
                17 if local => unsafe { movement::spend_stamina(actor, 150., 150.) },
                18 if local => {
                    crate::gauge::spend(actor, program::param(1418) * program::param(1420))
                }
                19 => {
                    self.form = value as u8;
                    if local {
                        crate::gauge::form(actor, self.form);
                    }
                }
                20 | 21 => {
                    // 81ECB55C maps the requested length through the current form.
                    let next = match value {
                        0 => 0,
                        1 => 1 + self.form,
                        2 => {
                            if self.form == 2 {
                                4
                            } else {
                                1
                            }
                        }
                        3 => 5,
                        4 => 6,
                        _ => continue,
                    };
                    piston_events[usize::from(event - 20)] = Some((next, late));
                }
                _ => {}
            }
        }
        for (side, event) in piston_events.into_iter().enumerate() {
            if let Some((next, late)) = event {
                self.pistons.change(actor, side, next, late);
            }
        }
        self.pistons.publish(actor);
    }

    unsafe fn enter(&mut self, actor: u32, id: u8) -> bool {
        unsafe { self.enter_with_evade_direction(actor, id, None) }
    }

    unsafe fn enter_with_evade_direction(
        &mut self,
        actor: u32,
        id: u8,
        pressed_yaw: Option<Option<u16>>,
    ) -> bool {
        if (matches!(id, 11 | 23 | 153 | 154) || program::hop_clip(id).is_some())
            && !unsafe { movement::has_evade_stamina(actor, 150.) }
        {
            return false;
        }
        let direction = |choices| {
            direction_choice(
                pressed_yaw.unwrap_or_else(|| unsafe { movement::command_stick_yaw(actor) }),
                choices,
            )
        };
        let Some(id) = (match id {
            6 | 7 | 160 | 161 => Some(lateral_follow(actor, matches!(id, 6 | 160))),
            153 => Some(program::HOP + direction([0, 1, 2, 3])),
            158 => Some(program::SPRINT),
            154 => Some(
                if pressed_yaw
                    .unwrap_or_else(|| unsafe { movement::command_stick_yaw(actor) })
                    .is_some_and(|a| (16385..49152).contains(&a))
                {
                    12
                } else {
                    11
                },
            ),
            155 => Some(direction([40, 42, 43, 41])),
            156 => Some(direction([114, 116, 117, 115])),
            157 => Some(direction([145, 147, 148, 146])),
            159 => Some(direction([77, 85, 80, 84])),
            162 => Some(direction([149, 151, 152, 150])),
            _ if program::ACTIONS.contains(id) => Some(id),
            _ => None,
        }) else {
            return false;
        };
        if !unsafe { action::enter(actor, id) } {
            return false;
        }
        unsafe { self.begin(actor, id, true) }
    }

    // FZ 81ECD1BE selects 81ECCED2 only for ordinary directed branches.
    // GU reports stick yaw as body minus aim, the same sign as the FZ input.
    unsafe fn branch(&mut self, actor: u32, id: u8) -> bool {
        let turn = if id < 153 && !matches!(id, 6 | 7 | 24 | 75 | 77 | 80 | 83..=85 | 87 | 98 | 136)
        {
            let current = unsafe { action::current(actor) };
            let step = if matches!(
                action::custom_id(current.0, current.1),
                Some(6 | 7 | 100..=113)
            ) {
                8192i16
            } else {
                4096
            };
            match unsafe { movement::command_stick_yaw(actor) } {
                Some(0x2000..=0x6000) => -step,
                Some(0xa000..=0xe000) => step,
                _ => 0,
            }
        } else {
            0
        };
        let entered = unsafe { self.enter(actor, id) };
        if entered && turn != 0 {
            unsafe { movement::turn(actor, turn as u16) };
        }
        entered
    }

    unsafe fn abort_motion(&mut self, actor: u32) {
        self.cursor = None;
        self.charge_fx.clear();
        self.release_pending = false;
        self.particles = crate::fx::Timeline::default();
        self.airborne = false;
        unsafe { action::abort_weapon_motion(actor) };
    }

    unsafe fn begin(&mut self, actor: u32, id: u8, local: bool) -> bool {
        let dance_start = matches!(id, 57 | 137 | 138);
        if dance_start {
            self.punch_count = 0;
            self.dance_lights.reset();
            crate::dragon::start_dance(actor);
        }
        if local {
            crate::gauge::take_hit(actor);
            if dance_start {
                crate::gauge::spend(actor, program::param(1468));
            }
            if !matches!(id, 46 | 59 | 87 | 91..=94 | 140) {
                self.charged = false;
            }
        }
        self.charge_fx.clear();
        self.hop_follow = None;
        if local && program::hop_clip(id).is_some() {
            unsafe {
                movement::spend_stamina(actor, 150., 150.);
                movement::grant_evade_invulnerability(
                    actor,
                    GU_EVADE_BASE_FRAMES + evade_bonus_frames(actor),
                );
            }
        }
        self.poise = false;
        self.guard_point = false;
        self.release_pending = crate::fx::has_release(id);
        if self.release_pending {
            unsafe { crate::fx::start_release(actor) };
        }
        self.airborne = self.flight.enter(id);
        if self.airborne && !matches!(id, 11 | 12 | 23) {
            unsafe { start_airborne(actor) }
        } else {
            unsafe {
                action::start_weapon_state(actor);
                if matches!(id, program::SPRINT | program::BRAKE) {
                    movement::keep_upright(actor);
                }
            }
        }
        let mut cursor = program::cursor(id);
        if local && id == program::SPRINT {
            unsafe { movement::bind_drawn_ground(actor) };
        }
        if !unsafe { self.play(actor, &mut cursor) } {
            if local {
                unsafe { self.abort_motion(actor) }
            }
            return false;
        }
        if local && dance_start {
            crate::gauge::start_dance(actor);
        }
        if local {
            if program::hop_clip(id).is_some()
                || matches!(
                    id,
                    6 | 7 | 11 | 12 | 23 | 26 | 27 | 29 | 77 | 80 | 84 | 85 | 100..=113 | 136 | 141 | 142
                )
            {
                unsafe { movement::record_drawn_evade(actor, movement::DrawnEvade::Step) };
            } else if matches!(id, 40..=43 | 114..=117 | 145..=152) {
                unsafe { movement::record_airborne_evade(actor, movement::DrawnEvade::Step) };
            }
        }
        if id >= program::SPRINT {
            // SPRINT, BRAKE and HOP are FZ group-0 common actions: 81ECF5CA returns
            // both pistons to normal drawn length (1 + form) even when chained from an attack.
            for side in 0..2 {
                self.pistons.change(actor, side, 1 + self.form, 0.);
            }
        }
        unsafe { self.events(actor, &mut cursor, local) };
        self.cursor = Some(cursor);
        true
    }

    unsafe fn run(
        &mut self,
        actor: u32,
        id: u8,
        keys: u32,
        local: bool,
        stroke: Option<crate::controls::Stroke>,
    ) {
        let Some(character) = (unsafe { Character::from_raw(actor) }) else {
            return;
        };
        let press = stroke.and_then(|s| s.time);
        let mut cursor = match self.cursor.take() {
            Some(c)
                if c.state == id
                    && !unsafe { action::waiting_to_start(actor) }
                    && character.packed_motion() == self.packed =>
            {
                c
            }
            _ => {
                unsafe { self.begin(actor, id, local) };
                return;
            }
        };
        let mut step = program::step(id, cursor.time.step).unwrap();
        let mut sample = character.motion_frame();
        self.pistons
            .advance(actor, mhgu_sdk::combat::collision::scene_frames());
        // The first GU dispatch after play or hitstop can be several frames
        // later. Scan from the last evaluated pose; the clocks deduplicate it.
        let mut from = cursor.time.frame.min(sample.frame);
        let wrapped = cursor.time.observe(sample.frame, sample.blend * 0.5);
        let mut complete = step.complete(cursor.time, sample, wrapped);
        // The w11 update runs 81815D60 before physics, events and 81815F30.
        // On an intermediate boundary the new clip owns this tick.
        if complete && let Some(next) = program::step(id, cursor.time.step + 1) {
            cursor.time.step += 1;
            if !unsafe { self.play(actor, &mut cursor) } {
                if local {
                    unsafe { self.abort_motion(actor) };
                } else {
                    cursor.time.step -= 1;
                    self.cursor = Some(cursor);
                }
                return;
            }
            step = next;
            sample = unsafe { MotionFrame::sample(actor) };
            from = cursor.time.frame;
            complete = false;
        }
        unsafe {
            self.charge_fx
                .update(actor, id, step.clip, cursor.time, local)
        };
        if self.release_pending
            && sample.blend <= 0.
            && (matches!(id, 130..=132)
                || step.clip == 1417 && sample.frame >= 48.
                || step.clip == 1407 && sample.frame >= 26.)
        {
            self.release_pending = false;
            unsafe { crate::fx::ground_release(actor, id) };
        }
        unsafe {
            self.events(actor, &mut cursor, local);
            media::sample(
                &mut self.audio,
                actor,
                step.clip,
                MotionFrame {
                    frame: from,
                    ..sample
                },
                self.form,
            );
            crate::fx::sample(&mut self.particles, actor, step.clip, sample, from);
        }
        if matches!(id, 57 | 118..=126 | 137 | 138) || id == 58 && !complete {
            self.dance_lights.tick(
                actor,
                self.punch_count,
                mhgu_sdk::combat::collision::scene_frames(),
            );
        }
        if local {
            if let Some(clip) = program::hop_clip(id) {
                use mhfz_sdk::combat::{EvadeClock, EvadeDistance};
                let distance = match clip {
                    1011 => EvadeDistance::forward(180., 0., 14.),
                    1012 => EvadeDistance::side(180., 0., 26.),
                    1013 => EvadeDistance::side(-180., 0., 26.),
                    _ => EvadeDistance::forward(-180., 0., 42.),
                };
                unsafe { distance.apply(actor, sample, EvadeClock::Common) };
                if sample.blend <= 0. {
                    let (receive, execute) = hop_window(clip);
                    let stamina = unsafe { movement::has_evade_stamina(actor, 150.) };
                    if matches!(self.hop_follow, None | Some(158))
                        && let Some(target) = hop_follow(
                            actor,
                            keys,
                            press.map_or(sample.frame, |time| time.frame),
                            receive,
                            stamina,
                        )
                    {
                        self.hop_follow = Some(target);
                    }
                    if sample.frame >= execute {
                        let next = self.hop_follow.or_else(|| {
                            (id < program::HOP + 4 && stamina && keys & 1 != 0)
                                .then(|| repeat_hop_direction(actor))
                        });
                        if next.is_some_and(|next| unsafe { self.branch(actor, next) }) {
                            return;
                        }
                    }
                }
            }
            unsafe { extended_step(actor, id, sample) };
            // 81ED1426 branches to w11:18 on a hard first contact only
            // for this group of ordinary ground punches.
            if unsafe { take_deflection(actor) }
                && matches!(id,
                    14..=16 | 20 | 24 | 28 | 30 | 48 | 60 | 61 | 64 | 65 | 71..=74 | 82 | 83
                )
                && unsafe { self.enter(actor, 18) }
            {
                unsafe { melee::clear_hitstop(actor) };
                return;
            }
            if self.poise {
                let timer = (actor + 10288) as *mut f32;
                unsafe { timer.write(timer.read().max(8.)) };
            }
            if self.airborne
                && let Some(next) = unsafe {
                    self.flight
                        .update(actor, id, step.clip, sample, crate::gauge::take_hit(actor))
                }
            {
                unsafe { self.enter(actor, next) };
                return;
            }
            // 81ED1F1C checks the twelve authored strike frames independently
            // of contact. A miss still spends EX. Hold-stop samples cost once.
            if matches!(id, 118..=126) && step.clip == 1428 {
                let window = self.punch.window(step.clip, sample);
                for frame in [70, 86, 108, 130, 148, 170, 192, 214, 232, 254, 274, 296] {
                    if window.contains(&(frame as f32)) {
                        crate::gauge::spend(actor, program::param(1468));
                    }
                }
                // 827ACF74 contains steering windows, centered on eight
                // animation frames. 81817490 turns and advances the hunter
                // only while directional input is held.
                if [88., 124., 160., 196., 232., 268., 304., 340.]
                    .into_iter()
                    .any(|center| (center - 10. ..center + 10.).contains(&sample.frame))
                    && let Some(yaw) = unsafe { movement::attack_turn_yaw(actor) }
                {
                    let ticks = mhgu_sdk::combat::collision::scene_frames() * 0.5;
                    let max_turn = (ticks * f32::from(program::param(1496))) as i32;
                    let delta = yaw.wrapping_neg();
                    if delta >= 182 {
                        let delta = i32::from(delta as i16);
                        unsafe { movement::turn(actor, delta.clamp(-max_turn, max_turn) as u16) };
                    }
                    unsafe { movement::displace_forward(actor, ticks * program::real_param(1492)) };
                }
            }
            if matches!(id, 57 | 118..=126 | 137 | 138)
                && !crate::gauge::has_ex(actor)
                && unsafe { self.enter(actor, 58) }
            {
                return;
            }
            // 81ECC7F8 latches the shoulder during the charging actions.
            if !self.charged
                && keys & (1 << 22) != 0
                && crate::gauge::ready(actor)
                && (cursor.accepts_command(22, |c| c == 16)
                    || id == 46 && cursor.accepts_command(21, |c| c == 16))
            {
                crate::gauge::spend(actor, program::param(1470) * program::param(1420));
                self.charged = true;
                self.plume_in = 0.;
            }
            if self.charged {
                self.plume_in -= mhgu_sdk::combat::collision::scene_frames();
                if self.plume_in <= 0. {
                    unsafe { crate::fx::charged_wrist(actor) };
                    self.plume_in = 10. + self.plume_in % 10.;
                }
            }
            let stamina = unsafe { movement::has_evade_stamina(actor, 150.) };
            let mut keys = keys & !(1 << 22);
            if self.charged {
                keys |= 1 << 23;
            } else {
                keys &= !(1 << 21);
            }
            if !stamina {
                keys &= !1;
            }
            // The 1416 short-form rows gate EX release on condition 16.
            // A round charged with the last blue segment has already paid.
            let ex = crate::gauge::ready(actor) || id == 46 && self.charged;
            if !self.airborne
                && cursor.art_window(|c| eligible(c, self.form, stamina, ex, self.charged))
                && unsafe { action::activate_hunter_art(actor) }
            {
                return;
            }
            if let Some(next) = cursor.branch_at_press_time(
                keys,
                |c| eligible(c, self.form, stamina, ex, self.charged),
                |cmd| {
                    matches!(cmd, 0..=3 | 5..=7 | 13..=16 | 18 | 19 | 25)
                        .then_some(press)
                        .flatten()
                },
            ) {
                let entered = if matches!(next, 153 | 155 | 156)
                    && keys & 1 != 0
                    && let Some(stroke) = stroke.filter(|s| s.keys & PadButton::B as u16 != 0)
                {
                    unsafe {
                        self.enter_with_evade_direction(actor, next as u8, Some(stroke.evade_yaw))
                    }
                } else {
                    unsafe { self.branch(actor, next as u8) }
                };
                if entered {
                    return;
                }
            }
        }
        if complete {
            // A final-pose press belongs to this motion even if GU confirms
            // the chord on its next poll. Only wait for a live authored row.
            if local
                && let Some(stroke) = crate::controls::pending(actor)
                && let Some(time) = stroke.time
                && {
                    let keys = commands(actor, false, false, Some(stroke));
                    let stamina = unsafe { movement::has_evade_stamina(actor, 150.) };
                    if let Some(clip) = program::hop_clip(id) {
                        let (receive, execute) = hop_window(clip);
                        time.blend <= 0.
                            && (hop_follow(actor, keys, time.frame, receive, stamina).is_some()
                                || id < program::HOP + 4
                                    && stamina
                                    && keys & 1 != 0
                                    && time.frame >= execute)
                    } else {
                        cursor.press_window(keys, time, |c| {
                            eligible(
                                c,
                                self.form,
                                stamina,
                                crate::gauge::ready(actor),
                                self.charged,
                            )
                        })
                    }
                }
            {
                self.cursor = Some(cursor);
                return;
            }
            if local {
                if program::hop_clip(id).is_some() {
                    // 817DBCF4 hands all eight common hops to 8182BA5C with blend 8.
                    unsafe { action::finish_weapon_state_with_blend(actor, 8) };
                } else {
                    unsafe { action::finish_weapon_state(actor) };
                    // FZ runs 81ECE95A after 0:201 has returned to ground idle.
                    if id == program::BRAKE
                        && keys & (1 << 11) != 0
                        && unsafe {
                            movement::ground_idle(action::current(actor))
                                && action::weapon_drawn(actor)
                                && movement::has_stamina(actor)
                        }
                    {
                        unsafe { self.enter(actor, program::SPRINT) };
                    }
                }
            } else {
                self.cursor = Some(cursor);
            }
            return;
        }
        self.cursor = Some(cursor);
    }
}

pub(super) unsafe extern "C" fn update(actor: u32, input: &Input) -> u32 {
    let result = BATTLES.try_with(actor, |slot| {
        if slot.as_ref().is_none_or(|b| b.actor != actor) {
            crate::gauge::reset(actor);
            *slot = Some(Battle::new(actor));
        }
        let b = slot.as_mut().unwrap();
        let elapsed = mhgu_sdk::combat::collision::scene_frames();
        let current = unsafe { action::current(actor) };
        let extra_recovery = unsafe { b.recovery.sample(actor, current, input.command(3)) };
        let state = action::custom_id(current.0, current.1);
        let clip = b
            .cursor
            .as_ref()
            .and_then(|c| program::step(c.state, c.time.step))
            .map_or(0, |s| s.clip);
        // 81ED2022 clears the fist-dance HUD at frame 110 of the exit.
        let dance = matches!(state, Some(57 | 118..=126 | 137 | 138))
            || state == Some(58) && unsafe { MotionFrame::sample(actor) }.frame < 110.;
        crate::gauge::tick(
            actor,
            elapsed,
            state,
            clip,
            state.is_some() && b.airborne,
            // GU 2F4B20 selects guard recoil 32:3/4/5. The equivalent
            // FZ guard reactions 2:10/11/60 use the quarter-speed clock.
            matches!(current, (1, 6) | (32, 3..=5))
                || state.is_some_and(|id| program::hop_clip(id).is_some()),
            dance.then(|| crate::dragon::dance_hits(actor)),
        );
        let dash = b.sprint.update(input, elapsed);
        let resumed = unsafe {
            b.sprint.after_terrain(
                actor,
                current,
                b.cursor
                    .as_ref()
                    .is_some_and(|cursor| cursor.state == program::SPRINT),
                input.stick_strength,
            )
        };
        let stroke = crate::controls::take(actor);
        let keys = commands(actor, input.command(8), dash || resumed, stroke);
        if let Some(id) = state {
            if matches!(id, program::SPRINT | program::BRAKE) {
                if unsafe { action::activate_hunter_art(actor) } {
                    return 0;
                }
                let sample = unsafe { MotionFrame::sample(actor) };
                let sprint = id == program::SPRINT;
                // 817E71CA reads the brake's own command frame (w11 +0x0a).
                let open = sample.blend <= 0. && sample.frame >= if sprint { 30. } else { 42. };
                if sprint {
                    if unsafe { movement::step_off_ledge(actor, 0) } {
                        return 0;
                    }
                    let direction = unsafe { movement::steer(actor) };
                    if open {
                        unsafe { movement::drain_running_stamina(actor) };
                        if (!direction || !unsafe { movement::has_stamina(actor) })
                            && unsafe { b.enter(actor, program::BRAKE) }
                        {
                            return 0;
                        }
                    }
                }
                // 817D9902 checks w11's 81ECF422 separately from normal
                // sprint attacks. The brake calls 81ECF348 on every update.
                if (!sprint || sample.blend > 0. || sample.frame >= 24.)
                    && keys & (1 << 18) != 0
                    && crate::gauge::ready(actor)
                    && unsafe { b.enter(actor, 159) }
                {
                    return 0;
                }
                if open {
                    if sprint
                        && stroke.map_or(input.command(13), |s| {
                            s.keys & PadButton::Y as u16 != 0 && s.held & PadButton::R as u16 == 0
                        })
                        && unsafe { action::transition_to(actor, 1, 2) }
                    {
                        return 0;
                    }
                    // Both 81ECF050 and 81ECE738 use 81ECC7F8: the jump
                    // takes priority, then X, A and the special attack.
                    if keys & (1 << 1) != 0
                        && unsafe { b.enter(actor, if sprint { 23 } else { 11 }) }
                    {
                        return 0;
                    }
                    let follow = if keys & (1 << 6) != 0 {
                        Some(39)
                    } else if keys & (1 << 2) != 0 {
                        Some(if sprint { 2 + b.form / 2 } else { 14 })
                    } else if keys & (1 << 7) != 0 {
                        Some(35)
                    } else if keys & (1 << 3) != 0 {
                        Some(if sprint { 1 } else { 19 })
                    } else if keys & (1 << 19) != 0 && crate::gauge::ready(actor) {
                        Some(57)
                    } else if keys & (1 << 5) != 0 {
                        Some(5)
                    } else if keys & 1 != 0 {
                        Some(program::HOP)
                    } else {
                        None
                    };
                    if follow.is_some_and(|id| unsafe {
                        if matches!(id, 14 | 19) {
                            b.branch(actor, id)
                        } else {
                            b.enter(actor, id)
                        }
                    }) {
                        return 0;
                    }
                }
            }
            unsafe { b.run(actor, id, keys, true, stroke) };
            return 0;
        }
        unsafe { b.public(actor) };
        let drawn = unsafe { action::weapon_drawn(actor) };
        // FZ 81ECF2A8 selects the common air recovery when 150 units
        // above the floor. The two grounded reactions differ by direction.
        let recovery = unsafe {
            mhfz_sdk::combat::knockback_recovery_with_air(
                actor,
                current,
                drawn,
                input,
                [27, 29],
                Some(26),
            )
        };
        if let Some(id) = recovery.or_else(|| {
            (extra_recovery && drawn && unsafe { movement::has_evade_stamina(actor, 150.) })
                .then_some(26)
        }) && unsafe { b.enter(actor, id) }
        {
            return 0;
        }
        let guarding = crate::controls::guard_stance(current);
        if !guarding
            && !movement::ground_idle(current)
            && (drawn || !movement::sheathed_movement(current))
        {
            return PASS;
        }
        if unsafe { action::activate_hunter_art(actor) } {
            return 0;
        }
        // Vita 81808C2A routes guard to 81ECE9FC. Its jump uses 81ECD1BE
        // selector 154, before any of the switch-form or sprint commands.
        if drawn && guarding && keys & (1 << 1) != 0 {
            let yaw = stroke.map(|stroke| stroke.evade_yaw);
            if unsafe { b.enter_with_evade_direction(actor, 154, yaw) } {
                return 0;
            }
        }
        let next = if !drawn {
            let moving = current.0 == 2 || input.stick_strength >= mhfz_sdk::sprint::STICK_DEADZONE;
            let short_draw = keys & (1 << 5) != 0;
            let long_draw = keys & (1 << 2) != 0 || (moving && keys & (1 << 6) != 0);
            // GU uses held R to sprint while sheathed. R+X+A enters draw-guard;
            // moving X+A draws short, moving X/R+X draws long, and standing X / X+A enter 1:1.
            if keys & (1 << 19) != 0 {
                if unsafe { action::transition_to(actor, 32, 0) } {
                    return 0;
                }
                None
            } else if !long_draw && !short_draw {
                None
            } else if moving {
                if unsafe { action::enter_draw_attack(actor, 0) } {
                    // 81ECE132 sets short form on v3 == 10 (0x5B, X+A) and long form on v3 == 2 (X).
                    let form = if short_draw { 0 } else { 2 };
                    b.form = form;
                    crate::gauge::form(actor, form);
                    if unsafe { b.begin(actor, 0, true) } {
                        return 0;
                    }
                }
                None
            } else {
                if unsafe { action::transition_to(actor, 1, 1) } {
                    return 0;
                }
                None
            }
        } else {
            [
                (11, 158),
                (1, 11),
                (18, 159),
                (6, 39),
                (2, 14),
                (7, 35),
                (3, 19),
                (19, 57),
                (5, 5),
                // Free stance goes through 81ECE738: common 107 and w11:11.
                // The directional dispatchers 153/154 are used in combos.
                (0, program::HOP),
            ]
            .into_iter()
            .find_map(|(key, id)| {
                (keys & (1 << key) != 0
                    && !(guarding && key == 1)
                    && (!matches!(key, 18 | 19) || crate::gauge::ready(actor)))
                .then_some(id)
            })
        };
        if next.is_some_and(|id| unsafe { b.enter(actor, id) }) {
            return 0;
        }
        if drawn
            && current.0 != 32
            && keys & (1 << 22) != 0
            && crate::controls::pending(actor).is_none()
            && unsafe { action::transition_to(actor, 32, 0) }
        {
            return 0;
        }
        PASS
    });
    result.unwrap_or(PASS)
}

pub(super) unsafe extern "C" fn suspend(actor: u32) {
    BATTLES.try_with(actor, |slot| {
        if let Some(b) = slot {
            b.charge_fx.clear();
            *b = Battle {
                form: b.form,
                ..Battle::new(actor)
            };
        }
    });
    crate::controls::reset(actor);
}

pub(super) unsafe extern "C" fn exit(actor: u32, _reason: ExitReason) {
    BATTLES.remove(actor);
    crate::controls::reset(actor);
    crate::gauge::remove(actor);
    crate::piston::remove(actor);
}

unsafe extern "C" fn peer(actor: u32, id: u8) {
    let Some(index) = (unsafe { Roster::current() }).and_then(|r| r.peer_index(actor)) else {
        return;
    };
    if !unsafe { hunter::local().is_some_and(|h| hunter::visible_to(actor, h)) } {
        return;
    }
    BATTLES.update_peer(index, actor, |slot, _| unsafe {
        slot.get_or_insert_with(|| Battle::new(actor))
            .run(actor, id, 0, false, None)
    });
}

pub fn press_time(actor: u32, id: u8) -> Option<mhfz_sdk::action::Time> {
    BATTLES.with(actor, |b| {
        let state = b.as_ref().filter(|b| b.actor == actor)?;
        let c = state.cursor.as_ref().filter(|c| c.state == id)?;
        let mut t = c.time;
        let sample = unsafe { MotionFrame::sample(actor) };
        let wrapped = t.observe(sample.frame, sample.blend * 0.5);
        if program::step(id, t.step)?.complete(t, sample, wrapped)
            && let Some(step) = program::step(id, t.step + 1)
        {
            t = Time {
                step: t.step + 1,
                cycles: 0,
                frame: f32::from(step.start),
                blend: blend_ticks(step.blend),
            };
        }
        Some(t)
    })
}

pub fn begin_hunt(actor: u32) {
    BATTLES.with(actor, |slot| *slot = Some(Battle::new(actor)));
    crate::controls::reset(actor);
    crate::gauge::reset(actor);
    if unsafe { hunter::local() } == Some(actor) {
        for index in 0..remote::PLAYER_COUNT {
            BATTLES.update_peer(index, 0, |_, _| {});
        }
    }
}

pub unsafe extern "C" fn guard(
    actor: u32,
    result: *mut mhgu_sdk::weapon::style::guard::GuardResult,
) -> mhgu_sdk::weapon::style::guard::Decision {
    use mhgu_sdk::weapon::style::guard::{Decision, GuardResult};
    let current = unsafe { action::current(actor) };
    let Some(id) = action::custom_id(current.0, current.1) else {
        return Decision::Native;
    };
    if !BATTLES.with(actor, |state| {
        state.as_ref().is_some_and(|b| {
            b.actor == actor && b.guard_point && b.cursor.as_ref().is_some_and(|c| c.state == id)
        })
    }) {
        return Decision::Reject;
    }
    unsafe {
        result.write(GuardResult {
            invulnerability: mhfz_sdk::combat::PRECISE_GUARD_IMPACT,
            ..GuardResult::default()
        })
    };
    Decision::InPlace
}
