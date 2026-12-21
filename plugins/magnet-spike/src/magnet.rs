//! Magnetic shot and attached mark, updated on the GU scene clock.
use crate::{
    bind::{BindInput, METERS},
    fx::{BoostEffects, Effect, EvadeFlash, RepelEffect, Route},
    motion,
    program::{self, Mode},
};
use alloc::vec::Vec;
use mhgu_sdk::{
    character::Character,
    combat::{
        collision::{
            hurt::{HurtScene, MonsterSpawn, Target},
            scene_frames,
        },
        melee::StrikePower,
    },
    geometry::{Angle, Bearing},
    hunter,
    hunter::party::{self, HunterStates, Role},
    scene::camera,
    weapon::style::{
        Input, action,
        hud::{
            GaugePlate, MAX_METER_SEGMENTS, METER_SPRITES, Meter, MeterOverlay, MeterSprite,
            MeterTrack, Signal,
        },
        input::{Pad, PadButton},
        movement, remote,
    },
};

pub(super) mod network;

const SHOT_JOINT: u32 = 12; // FZ node 18 on the converted hunter skeleton.

struct Projectile {
    serial: u8,
    area: u8,
    position: [f32; 3],
    velocity: [f32; 3],
    remaining: f32,
    effect: Effect,
}

impl Projectile {
    fn new(serial: u8, area: u8, position: [f32; 3], direction: [f32; 3]) -> Self {
        let speed = f32::from(program::parameter(16)) / 2.;
        let mut effect = Effect::new(Route::Shot);
        effect.move_to(position);
        Self {
            serial,
            area,
            position,
            velocity: direction.map(|component| component * speed),
            remaining: program::SHOT.0,
            effect,
        }
    }

    fn end_at(&self, frames: f32) -> [f32; 3] {
        core::array::from_fn(|i| self.position[i] + frames * self.velocity[i])
    }

    fn advance(&mut self, position: [f32; 3], frames: f32) -> bool {
        self.remaining -= frames;
        self.position = position;
        if self.remaining <= 0. {
            return false;
        }
        self.effect.move_to(position);
        true
    }
}

struct Mark {
    target: Target,
    remaining: f32,
    effect: Option<Effect>,
}

#[derive(Clone, Copy)]
struct ShotAim {
    area: u8,
    forward: [f32; 3],
    target: Option<[f32; 3]>,
}

const MARK_FRAMES: f32 = 2. * program::parameter(14) as f32;

fn mark_clock_running(actor: u32) -> bool {
    let (group, slot) = unsafe { action::current(actor) };
    // FZ 8122880E / 8121FA3E pause the countdown during these actions.
    !action::custom_id(group, slot).is_some_and(|id| {
        program::is_attraction(id) || matches!(id, 63 | 69 | 73 | 94 | 97..=100 | 105 | 156 | 157)
    })
}

struct Gauge {
    units: u16,
    tick_fraction: f32,
    scene_tick: u16,
    refill_ticks: u32,
    spend_flash: u8,
    refill_flashes: [u8; MAX_METER_SEGMENTS],
}

const SEGMENT_UNITS: u16 = program::parameter(19);
const SEGMENTS: u8 = (program::parameter(17) / SEGMENT_UNITS) as u8;
// FZ includes tick zero in the draw window. Zero here means inactive.
const SPEND_FRAMES: u8 = 31;
const REFILL_FRAMES: u8 = 21;
static FLASH_ATLAS: GaugePlate =
    GaugePlate::new(0x465a4d53, c"GUI\\frontier_magnet_spike\\flash", [0.; 4])
        .with_cells(2, [36, 32]);

static PANEL_ATLAS: GaugePlate =
    GaugePlate::new(0x465a4d50, cr"GUI\frontier_magnet_spike\panel", [0.; 4])
        .with_cells(18, [192, 32]);

static RETICLE_ATLAS: GaugePlate =
    GaugePlate::new(0x465a4d52, cr"GUI\frontier_magnet_spike\reticle", [0.; 4])
        .with_cells(4, [48, 48]);

pub(super) unsafe fn preload() {
    unsafe {
        FLASH_ATLAS.preload();
        PANEL_ATLAS.preload();
        RETICLE_ATLAS.preload();
    };
}

impl Gauge {
    const fn new() -> Self {
        // FZ 81228740 initializes the hunt's charge and clears the regen timer.
        Self {
            units: program::parameter(18),
            tick_fraction: 0.,
            scene_tick: 0,
            refill_ticks: 0,
            spend_flash: 0,
            refill_flashes: [0; MAX_METER_SEGMENTS],
        }
    }

    fn add(&mut self, units: u32) {
        let previous = self.units / SEGMENT_UNITS;
        self.units = u32::from(self.units)
            .saturating_add(units)
            .min(u32::from(program::parameter(17))) as u16;
        let filled = self.units / SEGMENT_UNITS;
        // FZ 812281D4 starts each newly filled cell once while its flash is active.
        for flash in &mut self.refill_flashes[usize::from(previous)..usize::from(filled)] {
            if *flash == 0 {
                *flash = REFILL_FRAMES;
            }
        }
        if self.units == program::parameter(17) {
            self.refill_ticks = 0;
        }
    }

    fn advance_flashes(&mut self, ticks: u32) {
        let ticks = ticks.min(u32::from(SPEND_FRAMES)) as u8;
        self.spend_flash = self.spend_flash.saturating_sub(ticks);
        for flash in &mut self.refill_flashes {
            *flash = flash.saturating_sub(ticks);
        }
    }

    fn advance(&mut self, frames: f32) {
        let elapsed = self.tick_fraction + frames / 2.;
        let mut ticks = elapsed as u32;
        self.tick_fraction = elapsed % 1.;
        self.scene_tick = self.scene_tick.wrapping_add(ticks as u16);

        // FZ 8122880E grants charge before decrementing flashes on that tick.
        // Process due grants in order so old flashes expire even on a long step.
        let interval = u32::from(program::parameter(21));
        while self.units < program::parameter(17) {
            let until_refill = interval - self.refill_ticks;
            if ticks < until_refill {
                self.refill_ticks += ticks;
                break;
            }
            self.advance_flashes(until_refill - 1);
            self.add(u32::from(program::parameter(20)));
            self.advance_flashes(1);
            self.refill_ticks = 0;
            ticks -= until_refill;
        }
        self.advance_flashes(ticks);
    }

    fn overlay(&self) -> MeterOverlay {
        MeterOverlay {
            atlas: Some(&FLASH_ATLAS),
            spend: if self.spend_flash > 0 {
                1 + SPEND_FRAMES - self.spend_flash
            } else {
                0
            },
            refill: self.refill_flashes.map(|left| {
                if left > 0 {
                    1 + SPEND_FRAMES + REFILL_FRAMES - left
                } else {
                    0
                }
            }),
        }
    }
}

const BOOST_CAPACITY: u16 = program::parameter(56);
const BOOST_DURATION: f32 = program::parameter(60) as f32 * 2.;
const BOOST_COOLDOWN: f32 = program::parameter(59) as f32 * 2.;

#[derive(Clone, Copy)]
enum Boost {
    Charging(u16),
    Active(f32),
    Cooling(f32),
}

impl Boost {
    fn hit(&mut self, power: u16) {
        if let Self::Charging(units) = self {
            // FZ 812283D8 adds 80% of the effective motion power on contact.
            let gain = u32::from(power) * u32::from(program::parameter(58)) / 100;
            *units = (u32::from(*units) + gain).min(BOOST_CAPACITY.into()) as u16;
        }
    }

    fn ready(self) -> bool {
        matches!(self, Self::Charging(BOOST_CAPACITY))
    }

    fn advance(&mut self, frames: f32) {
        // FZ 8122880E advances both forms, including while the other is in use.
        *self = match *self {
            Self::Active(left) if left > frames => Self::Active(left - frames),
            Self::Active(left) if left + BOOST_COOLDOWN > frames => {
                Self::Cooling(left + BOOST_COOLDOWN - frames)
            }
            Self::Cooling(left) if left > frames => Self::Cooling(left - frames),
            Self::Active(_) | Self::Cooling(_) => Self::Charging(0),
            charging => charging,
        };
    }

    fn icon(self, mode: usize, bright: bool, tick: u32) -> u16 {
        let phase = match self {
            Self::Charging(value) if value >= BOOST_CAPACITY => 2 + tick % 35,
            Self::Charging(value) => u32::from(value >= BOOST_CAPACITY / 2),
            Self::Active(_) => 38 + tick % 13,
            Self::Cooling(_) => 37,
        };
        303 + (mode as u16 * 51) + u16::from(!bright) * 102 + phase as u16
    }

    fn track(self, color: u32) -> MeterTrack {
        let (fraction, color) = match self {
            Self::Charging(units) => (f32::from(units) / f32::from(BOOST_CAPACITY), color),
            Self::Active(left) => (left / BOOST_DURATION, 0xffffc76b),
            Self::Cooling(left) => (left / BOOST_COOLDOWN, 0xff8d8d8d),
        };
        MeterTrack {
            percent: (100. * fraction) as u8,
            color,
        }
    }
}

struct Magnet {
    shots: Vec<Projectile>,
    shot_aim: Option<ShotAim>,
    mark: Option<Mark>,
    repel: Option<RepelEffect>,
    evade_flash: Option<EvadeFlash>,
    gauge: Gauge,
    range: Option<MarkRange>,
    boosts: [Boost; 2],
    boost_effects: BoostEffects,
}

impl Magnet {
    const fn new() -> Self {
        Self {
            shots: Vec::new(),
            shot_aim: None,
            mark: None,
            repel: None,
            evade_flash: None,
            gauge: Gauge::new(),
            range: None,
            boosts: [Boost::Charging(0); 2],
            boost_effects: BoostEffects::new(),
        }
    }

    fn active_boosts(&self) -> u8 {
        let [slash, impact] = self
            .boosts
            .map(|boost| u8::from(matches!(boost, Boost::Active(_))));
        slash | impact << 1
    }
}

static MAGNETS: HunterStates<Magnet> = HunterStates::new(Magnet::new);

pub(super) fn scene_tick(actor: u32) -> u16 {
    MAGNETS.with(actor, |state| state.gauge.scene_tick)
}

// A higher-priority group owns movement and contacts. Preserve the mark,
// boost charge and gauge, but stop travel, shots and the active bind.
pub(super) fn suspend(actor: u32) {
    MAGNETS.with(actor, |state| {
        state.shots.clear();
        state.shot_aim = None;
        state.repel = None;
        state.evade_flash = None;
        state.range = None;
    });
    METERS.with(|m| m.end_local(actor));
}

pub fn reset() {
    MAGNETS.clear();
}

pub fn remove(actor: u32) {
    MAGNETS.remove(actor);
    METERS.with(|m| m.end_local(actor));
}

pub(super) unsafe fn begin_bind(actor: u32, late: f32) {
    let area = unsafe { hunter::area(actor) };
    // FZ 81164FDE records the world origin. 811663F2 rotates an 80-unit
    // forward offset by the hunter's yaw when it initializes selector 3.
    let (center, _) = unsafe { hunter::world_offset(actor, [0., 0., 80.]) };
    METERS.with(|meters| meters.begin_landing(actor, area, center, late));
}

pub(super) fn marked_target(actor: u32, peer: Option<usize>) -> Option<Target> {
    if let Some(member) = peer {
        network::marked_target(actor, member)
    } else {
        MAGNETS.with(actor, |state| state.mark.as_ref().map(|mark| mark.target))
    }
}

pub(super) fn marked_row(actor: u32, peer: Option<usize>, spawn: MonsterSpawn) -> Option<u8> {
    let target = marked_target(actor, peer)?;
    (target.spawn() == spawn && unsafe { target.position_for(actor) }.is_some())
        .then(|| target.contact().row)
}

pub(super) fn bind_input(actor: u32, input: &Input, pad: &Pad) -> Option<BindInput> {
    METERS.with(|meters| meters.input(actor, input, pad, scene_frames()))
}

pub(super) fn begin_bind_finisher(actor: u32) {
    METERS.with(|m| m.begin_finisher(actor));
}

pub(super) fn bind_finisher_target(actor: u32) -> Option<[f32; 3]> {
    METERS.with(|meters| meters.finisher_target(actor))
}

pub(super) fn bind_finisher_owner(actor: u32) -> Option<bool> {
    METERS.with(|meters| meters.finisher_owner(actor, unsafe { hunter::area(actor) }))
}

pub(super) unsafe fn begin_repel(actor: u32, mode: Mode) {
    let area = unsafe { hunter::area(actor) };
    MAGNETS.with(actor, |state| {
        state.repel = Some(RepelEffect::new(area, mode));
    });
}

pub(super) unsafe fn flash_evade(actor: u32) {
    let area = unsafe { hunter::area(actor) };
    let flash = unsafe { EvadeFlash::emit(actor, area) };
    MAGNETS.with(actor, |state| {
        state.evade_flash = flash;
    });
    if unsafe { hunter::local() } == Some(actor) {
        network::evade(actor, area);
    }
}

pub fn boost_ready(actor: u32, mode: Mode) -> bool {
    MAGNETS.with(actor, |state| state.boosts[mode as usize].ready())
}

pub fn activate_boost(actor: u32, mode: Mode) -> bool {
    MAGNETS.with(actor, |state| {
        if !state.boosts[mode as usize].ready() {
            return false;
        }
        state.boosts[mode as usize] = Boost::Active(BOOST_DURATION);
        true
    })
}

pub fn boosts(actor: u32) -> u8 {
    MAGNETS.with(actor, |state| state.active_boosts())
}

fn artwork(actor: u32, state: &Magnet) -> [MeterSprite; METER_SPRITES] {
    let mut sprites = [MeterSprite::default(); METER_SPRITES];
    let sprite = |atlas, frame, offset| MeterSprite {
        atlas: Some(atlas),
        frame,
        centered: false,
        offset,
        scale: [1.; 2],
    };
    let gauge = &state.gauge;
    let signal = match state.range {
        None => 0,
        Some(MarkRange::Repel) => 1,
        Some(MarkRange::Attract) => 2,
    };
    // Reserve the stock sharpness blade and the 18-unit overhang of the spend flash.
    let x = 120.;
    let y = 6.;
    let cells = (gauge.units / SEGMENT_UNITS) as u8;
    sprites[0] = sprite(
        &PANEL_ATLAS,
        gauge.units / (program::parameter(17) / 100) + 101 * signal,
        [x, y],
    );
    let drawn = unsafe { action::weapon_drawn(actor) };
    let mode = unsafe { motion::active_mode(actor, motion::local_pose(actor).unwrap_or_default().mode) };
    for i in 0..2 {
        let boost = state.boosts[i];
        let frame = boost.icon(i, drawn && mode as usize == i, u32::from(gauge.scene_tick));
        sprites[1 + i] = sprite(&PANEL_ATLAS, frame, [x + 17.6 + 28.8 * i as f32, y + 26.4]);
    }
    let overlay = gauge.overlay();
    if overlay.spend != 0 {
        sprites[3] = sprite(&FLASH_ATLAS, u16::from(overlay.spend), [x - 18., y - 16.]);
    }
    for (i, &frame) in overlay.refill.iter().take(usize::from(cells)).enumerate() {
        if frame != 0 {
            sprites[4 + i] = sprite(
                &FLASH_ATLAS,
                u16::from(frame),
                [x + 12.4 + 19.2 * i as f32, y - 0.4],
            );
        } else {
            let phase = gauge.scene_tick % 46;
            let frame = 531 + if phase < 16 { phase } else { 0 };
            sprites[4 + i] = sprite(&PANEL_ATLAS, frame, [x + 21.6 + 19.2 * i as f32, y + 11.2]);
        }
    }
    let (group, slot) = unsafe { action::current(actor) };
    // FZ 81226C80 requires a drawn, controllable hunter. 824F0F6C
    // excludes the grounded bind and finisher from the aiming sight.
    if drawn
        && unsafe { Pad::sample(actor) }.held(PadButton::Zl)
        && (movement::ground_idle((group, slot))
            || action::custom_id(group, slot)
                .is_some_and(|id| !matches!(id, 98..=100 | 105 | 156 | 157)))
    {
        let locked_target = state
            .shot_aim
            .filter(|aim| {
                matches!(action::custom_id(group, slot), Some(82 | 84))
                    && aim.area == unsafe { hunter::area(actor) }
            })
            .and_then(|aim| aim.target);
        let offset = match locked_target {
            Some(point) => unsafe { camera::hud_projection(point) },
            None => Some([0.; 2]),
        };
        if let Some([x, y]) = offset.filter(|[x, y]| x.abs() <= 640. && y.abs() <= 360.) {
            sprites[9] = MeterSprite {
                atlas: Some(&RETICLE_ATLAS),
                frame: u16::from(signal) + 1,
                centered: true,
                offset: [x - 24., y - 24.],
                scale: [1.; 2],
            };
        }
    }
    if let Some((travel, frame)) = METERS.with(|m| m.indicator(actor)) {
        // 81143BDE centers the 174×13 plate, then places the cursor one
        // source pixel below it. The converter samples both at 0.8 scale.
        let scale = [1.25; 2];
        sprites[10] = MeterSprite {
            atlas: Some(&PANEL_ATLAS),
            centered: true,
            frame: 508,
            scale,
            offset: [-87., -6.5],
        };
        sprites[11] = MeterSprite {
            atlas: Some(&PANEL_ATLAS),
            centered: true,
            frame,
            scale,
            offset: [-97. + travel as f32, -18.],
        };
    }
    sprites
}

pub extern "C" fn meter(actor: u32) -> Meter {
    if unsafe { hunter::local() } != Some(actor) {
        return Meter::default();
    }
    MAGNETS.with(actor, |state| {
        let [slash, impact] = state.boosts;
        Meter {
            charge: state.gauge.units,
            units_per_segment: SEGMENT_UNITS,
            segments: SEGMENTS,
            signal: match state.range {
                Some(MarkRange::Repel) => Signal::Near,
                Some(MarkRange::Attract) => Signal::Far,
                None => Signal::None,
            },
            tracks: [slash.track(0xfff26752), impact.track(0xff71b6ef)],
            overlay: state.gauge.overlay(),
            sprites: artwork(actor, state),
            panel: METERS.with(|meters| meters.panel(actor)),
        }
    })
}

const REPEL_LIMIT: f32 = 1400.;
pub(super) const ATTRACT_LIMIT: f32 = 4000.;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum MarkRange {
    Repel,
    Attract,
}

pub(super) struct AimedMark {
    pub target: Target,
    pub yaw: u16,
}

impl MarkRange {
    pub unsafe fn aim(self, actor: u32) -> Option<AimedMark> {
        let target = MAGNETS.with(actor, |state| state.mark.as_ref().map(|mark| mark.target))?;
        let origin = unsafe { Character::from_raw(actor).expect("live hunter").position() };
        let point = unsafe { target.position_for(actor) }?;
        if Self::between(origin, point) != Some(self) {
            return None;
        }
        let yaw = Bearing::between_xz((origin[0], origin[2]), (point[0], point[2])).yaw;
        Some(AimedMark {
            target,
            yaw: yaw.units(),
        })
    }

    fn between(origin: [f32; 3], point: [f32; 3]) -> Option<Self> {
        let squared = origin
            .into_iter()
            .zip(point)
            .map(|(a, b)| (a - b) * (a - b))
            .sum::<f32>();
        // FZ 8122052C and 81220584 test the 3D range from the hunter to the mark.
        match squared {
            d if 0. < d && d < REPEL_LIMIT * REPEL_LIMIT => Some(Self::Repel),
            d if REPEL_LIMIT * REPEL_LIMIT < d && d < ATTRACT_LIMIT * ATTRACT_LIMIT => {
                Some(Self::Attract)
            }
            _ => None,
        }
    }
}

fn cost(segments: u8) -> u16 {
    u16::from(segments).saturating_mul(SEGMENT_UNITS)
}

pub fn can_spend(actor: u32, segments: u8) -> bool {
    MAGNETS.with(actor, |state| state.gauge.units >= cost(segments))
}

pub fn spend(actor: u32, segments: u8) -> bool {
    MAGNETS.with(actor, |state| {
        let Some(remaining) = state.gauge.units.checked_sub(cost(segments)) else {
            return false;
        };
        state.gauge.units = remaining;
        if segments > 0 {
            // FZ 81227F04 restarts the spend flash after every accepted payment.
            state.gauge.spend_flash = SPEND_FRAMES;
        }
        true
    })
}

pub extern "C" fn strike_contact(
    actor: u32,
    power: StrikePower,
    affinity: f32,
    target: Option<&MonsterSpawn>,
) {
    if target.is_none() {
        return;
    }
    // FZ 81EC73F0 truncates motion power after affinity. 812281D4
    // applies the gauge rate and then the charge skill, truncating each step.
    let power = power.adjusted(affinity);
    let mode = unsafe { motion::active_mode(actor, motion::local_pose(actor).unwrap_or_default().mode) };
    let skill = match unsafe { action::ChargeSkill::equipped(actor) } {
        action::ChargeSkill::Focus => program::parameter(53),
        action::ChargeSkill::Slow => program::parameter(55),
        action::ChargeSkill::Normal => 100,
    };
    let gain = u32::from(power) * u32::from(program::parameter(37)) / 100;
    MAGNETS.with(actor, |state| {
        state.gauge.add(gain * u32::from(skill) / 100);
        state.boosts[mode as usize].hit(power);
    });
}

pub(super) unsafe fn lock_shot_aim(actor: u32) {
    let Some(character) = (unsafe { Character::from_raw(actor) }) else {
        return;
    };
    let ray = match party::member(actor) {
        Some(key) if key.role == Role::Simulated => key.aim().and_then(|point| {
            let origin = unsafe { shot_origin(actor) }.unwrap_or_else(|| character.position());
            let delta: [f32; 3] = core::array::from_fn(|i| point[i] - origin[i]);
            let length = libm::sqrtf(delta.into_iter().map(|v| v * v).sum());
            (length.is_finite() && length > 0.).then(|| (origin, delta.map(|v| v / length)))
        }),
        _ => unsafe { camera::center_ray() },
    };
    let forward = ray.map_or_else(
        || {
            let yaw = character.model_yaw();
            let (sin, cos) = Angle::from_units(yaw).sin_cos();
            [sin, 0., cos]
        },
        |(_, direction)| direction,
    );
    let bearing = Bearing::between_xz((0., 0.), (forward[0], forward[2]));
    if bearing.distance > 0. {
        unsafe { movement::set_facing(actor, bearing.yaw.units()) };
    }
    let target = ray.and_then(|(eye, _)| {
        let muzzle = unsafe { shot_origin(actor) }.unwrap_or_else(|| character.position());
        let scene = unsafe { HurtScene::from_raw(actor) }?;
        let depth = |point: [f32; 3]| {
            (0..3)
                .map(|i| (point[i] - eye[i]) * forward[i])
                .sum::<f32>()
        };
        let point_at = |distance: f32| core::array::from_fn(|i| eye[i] + distance * forward[i]);
        // Ignore geometry behind the muzzle. The nearest hit selects the
        // convergence depth, so even a close mark stays on the camera ray.
        let near = depth(muzzle).max(0.) + 1.;
        let far = near + f32::from(program::parameter(16)) * program::SHOT.0 / 2.;
        let start = point_at(near);
        let end = point_at(far);
        let terrain = scene.terrain(start, end).map(depth);
        let limit = terrain.filter(|d| (near..=far).contains(d)).unwrap_or(far);
        let monster = scene
            .sweep(start, point_at(limit), 1.)
            .and_then(|hit| scene.position(&hit))
            .map(depth);
        Some(point_at(
            monster
                .filter(|d| (near..=limit).contains(d))
                .unwrap_or(limit),
        ))
    });
    let area = unsafe { hunter::area(actor) };
    MAGNETS.with(actor, |state| {
        state.shot_aim = Some(ShotAim {
            area,
            forward,
            target,
        });
    });
}

fn offset_shot_origin([x, y, z]: [f32; 3], yaw: u16) -> [f32; 3] {
    // FZ 8116587C reads [22, 20, 0] from 8122750C and rotates by hunter yaw.
    let (sin, cos) = Angle::from_units(yaw).sin_cos();
    [x + 22. * cos, y + 20., z - 22. * sin]
}

pub(super) unsafe fn shot_origin(actor: u32) -> Option<[f32; 3]> {
    let character = unsafe { Character::from_raw(actor) }?;
    let joint = character.direct_joint_position(SHOT_JOINT)?;
    Some(offset_shot_origin(joint, character.model_yaw()))
}

pub unsafe fn launch(actor: u32) {
    let Some(position) = (unsafe { shot_origin(actor) }) else {
        return;
    };
    let area = unsafe { hunter::area(actor) };
    let aim = MAGNETS.with(actor, |state| {
        state.shot_aim.take().filter(|aim| aim.area == area)
    });
    let Some(aim) = aim else {
        return;
    };
    let direction = aim
        .target
        .and_then(|target| {
            let delta: [f32; 3] = core::array::from_fn(|i| target[i] - position[i]);
            let length = libm::sqrtf(delta.into_iter().map(|x| x * x).sum());
            let forward: f32 = (0..3).map(|i| delta[i] * aim.forward[i]).sum();
            (length.is_finite() && forward > 0.).then(|| delta.map(|x| x / length))
        })
        .unwrap_or(aim.forward);
    let player = unsafe { hunter::local() } == Some(actor);
    let serial = if player { network::next_serial() } else { 0 };
    MAGNETS.with(actor, |state| {
        state
            .shots
            .push(Projectile::new(serial, area, position, direction));
    });
    if player {
        network::launch(actor, serial, direction);
    }
}

pub extern "C" fn update(scene: &HurtScene<'_>) {
    let actor = scene.owner();
    let player = unsafe { hunter::local() } == Some(actor);
    let mut ended = Vec::new();
    MAGNETS.with(actor, |state| {
        let frames = scene.frames();
        if let Some(flash) = &state.evade_flash
            && !unsafe { flash.advance(scene.owner(), scene.area()) }
        {
            state.evade_flash = None;
        }
        for boost in &mut state.boosts {
            boost.advance(frames);
        }
        let mode = unsafe { motion::active_mode(scene.owner(), motion::local_pose(scene.owner()).unwrap_or_default().mode) };
        let active = state.active_boosts();
        unsafe {
            state
                .boost_effects
                .advance(scene.owner(), scene.area(), frames, mode, active, player)
        };
        if frames == 0. {
            return;
        }
        state.gauge.advance(frames);
        let mark = &mut state.mark;
        if let Some(current) = mark {
            if mark_clock_running(scene.owner()) {
                current.remaining -= frames;
            }
            if current.remaining <= 0. {
                *mark = None;
            }
        }
        let (_, radius) = program::SHOT;
        state.shots.retain_mut(|shot| {
            if shot.area != scene.area() {
                ended.push((shot.serial, None));
                return false;
            }
            let step = frames.min(shot.remaining);
            let end = shot.end_at(step);
            // Sweep only the portion of this tick that the projectile can
            // reach. A wall at the far end must not discard a nearer part.
            let terrain = scene.terrain(shot.position, end);
            let surface = scene.surface_height(end).filter(|height| end[1] <= *height);
            let blocked = terrain.is_some() || surface.is_some();
            let delta: [f32; 3] = core::array::from_fn(|i| end[i] - shot.position[i]);
            let length_squared = delta.into_iter().map(|component| component * component).sum::<f32>();
            let along = |point: [f32; 3]| {
                let dot = (0..3).map(|i| (point[i] - shot.position[i]) * delta[i]).sum::<f32>();
                (dot / length_squared).clamp(0., 1.)
            };
            let surface_limit = surface.map_or(1., |height| {
                if delta[1] < 0. {
                    ((height - shot.position[1]) / delta[1]).clamp(0., 1.)
                } else {
                    0.
                }
            });
            let limit = terrain.map_or(1., along).min(surface_limit);
            let reachable = core::array::from_fn(|i| shot.position[i] + delta[i] * limit);
            if limit > 0.
                && let Some(target) = scene.sweep(shot.position, reachable, radius)
                && (!blocked || scene.position(&target).is_some_and(|point| along(point) < limit))
            {
                // FZ 81227846 has one mark per owner. Parameter 14 counts
                // native simulation ticks (30 Hz), while GU time is 60 Hz.
                *mark = Some(Mark {
                    target,
                    remaining: MARK_FRAMES,
                    effect: None,
                });
                ended.push((shot.serial, Some(target)));
                return false;
            }
            if blocked {
                ended.push((shot.serial, None));
                return false;
            }
            let active = shot.advance(end, step);
            if !active {
                ended.push((shot.serial, None));
            }
            active
        });
        // Publish only the range category for the HUD. The scene callback
        // owns the live monster and bone handles used to compute it.
        let point = match mark.as_mut() {
            Some(current) => match scene.refresh_mark(&mut current.target) {
                Ok(Some(point)) => {
                    if player {
                        current
                            .effect
                            .get_or_insert_with(|| Effect::new(Route::Mark))
                            .move_to(point);
                    }
                    Some(point)
                }
                Ok(None) => {
                    current.effect = None;
                    None
                }
                Err(_) => {
                    *mark = None;
                    None
                }
            },
            None => None,
        };
        state.range = point.and_then(|point| {
            MarkRange::between(scene.hunter().character().position(), point)
        });
        if let Some(repel) = &mut state.repel
            && !unsafe { repel.advance(scene.owner(), scene.area(), frames, point) }
        {
            state.repel = None;
        }
    });
    if !player {
        return;
    }
    for (serial, target) in ended {
        network::stop(scene.owner(), serial);
        if let Some(target) = target {
            remote::send_target_event(crate::STYLE.id, scene.owner(), serial, &target);
        }
    }
}
