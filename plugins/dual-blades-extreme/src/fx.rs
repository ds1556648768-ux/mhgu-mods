//! Frontier effects played by GU's native particle manager.
use crate::read;
use mhfz_sdk::effects::MotionClock;
use mhgu_sdk::{
    character::Character,
    geometry::Angle,
    hunter,
    motion::MotionFrame,
    particle::{self, Anchor, Bank, TrackedUnits},
};
mod trail;

static PARTICLES: Bank = Bank::new(c"effect\\frontier_db\\particles", ROUTES);

pub(super) unsafe fn preload() {
    unsafe { PARTICLES.preload() };
}

static PEER_BANKS: [Bank; 4] = [
    Bank::new(c"effect\\frontier_db\\peer1", ROUTES),
    Bank::new(c"effect\\frontier_db\\peer2", ROUTES),
    Bank::new(c"effect\\frontier_db\\peer3", ROUTES),
    Bank::new(c"effect\\frontier_db\\peer4", ROUTES),
];
const ROUTES: &[u8] = include_bytes!("../target/assets/effects/routes.bin");
const MOTION_ROWS: &[[u8; 18]] = include_bytes!("../target/assets/effects/motion_fx.bin")
    .as_chunks::<18>()
    .0;
const BLADE_JOINTS: [u8; 2] = [8, 12];
const SHARPEN_SPARK: usize = 1;
const SHARPEN_FLASH: usize = 4;
const SHARPEN_SLASH: usize = 5;
const SHARPEN_FLASH_PERIOD: f32 = 30.;
const DEMON_GLOW: usize = 6;
const DEMON_TRAIL: usize = 9;
const DEMON_PHASES: usize = 3;
const DEMON_PERIOD: f32 = 12.;
const SLIDE_SELECTORS: [u16; 5] = [2, 5, 6, 12, 13];
const SLIDE_DRY: usize = 17;
const SLIDE_WET: usize = SLIDE_DRY + SLIDE_SELECTORS.len();
const SWING_ROUTE: usize = SLIDE_WET + SLIDE_SELECTORS.len();
const TRUE_DEMON_BURST: usize = SWING_ROUTE + 2;
const EXTREME_DEMON_BURST: usize = TRUE_DEMON_BURST + 1;
const EXTREME_DEMON_DRY: usize = EXTREME_DEMON_BURST + 1;
const EXTREME_DEMON_WET: usize = EXTREME_DEMON_DRY + 1;
const LEFT_DEMON_GLOW: usize = EXTREME_DEMON_WET + 1;
static SWINGS: TrackedUnits<10> = TrackedUnits::new();

unsafe fn stop_swings(slot: usize) {
    unsafe { SWINGS.stop_slots(2 * slot..2 * slot + 2) };
}

extern "C" fn release(unit: u32) {
    SWINGS.forget(unit);
}

pub(super) fn install(style: u32) {
    if !SWINGS.bind(style, release) {
        forge::log::prelude::warn!("Extreme DB: particle release service unavailable");
    }
    trail::install();
}

#[derive(Default)]
pub(super) struct Effects {
    phase: u8,
    flame_full: bool,
    until_demon: f32,
    sharpen_flash_in: f32,
    history: trail::History,
    motion: MotionClock,
}

impl Effects {
    pub(super) fn set_slot(&mut self, slot: usize) {
        self.history.slot = slot;
    }
    fn bank(&self) -> &'static Bank {
        match self.history.slot.checked_sub(1) {
            Some(index) => &PEER_BANKS[index],
            None => &PARTICLES,
        }
    }

    pub(super) fn seek(&mut self, clip: u16, frame: f32) {
        self.motion.seek(clip, frame);
    }

    pub(super) fn clear_action(&mut self) {
        self.motion = MotionClock::default();
        self.history.clear_action();
    }

    pub(super) unsafe fn motion_events(&mut self, actor: u32, clip: u16, sample: MotionFrame) {
        if !unsafe { hunter::in_displayed_area(actor) } {
            return;
        }
        unsafe {
            let Some(character) = Character::from_raw(actor) else {
                return;
            };
            for e in self.motion.advance(MOTION_ROWS, clip, sample) {
                match (e.kind, e.bank) {
                    // Each swing window has paired type-2 and type-1 rows.
                    (0, 2) => {
                        let duration = 2. * f32::from(e.selector + 2);
                        stop_swings(self.history.slot);
                        self.history.swing(actor, self.phase, duration);
                        let anchor = Anchor::World(read(actor, 64), 0);
                        // FZ 81F89FAC suppresses the type-2 white strip in demon modes.
                        for hand in 0..1 + usize::from(self.phase == 0) {
                            SWINGS.emit_layers(
                                self.bank(),
                                SWING_ROUTE + hand,
                                anchor,
                                1,
                                2 * self.history.slot + hand,
                            );
                        }
                    }
                    (2, 4002 | 4021) => {
                        // FZ kind 2, mode 3 snapshots the joint position and hunter yaw.
                        let (route, position) = match (e.bank, e.selector, e.node) {
                            (4002, 2, 0) => (TRUE_DEMON_BURST, read(actor, 64)),
                            (4021, 0, 10) => {
                                let Some(position) = character.direct_joint_position(2) else {
                                    continue;
                                };
                                (EXTREME_DEMON_BURST, position)
                            }
                            _ => continue,
                        };
                        PARTICLES.emit(route, Anchor::World(position, read(actor, 4076)));
                    }
                    (3, 4021) => {
                        let joint = match e.node {
                            2 => 0,
                            10 => 2,
                            _ => continue,
                        };
                        if let Some(parent) = character.particle_parent() {
                            // FZ 817BD0F4 follows joint position, with hunter yaw
                            // from 81FD3B8E or a quarter turn added by 81FD3BC4.
                            let yaw = read::<u16>(actor, 4076);
                            PARTICLES.emit(
                                if e.selector == 1 {
                                    0
                                } else {
                                    13 + usize::from(e.selector)
                                },
                                Anchor::JointYaw {
                                    parent,
                                    joint,
                                    offset: Some(e.offset),
                                    yaw: yaw.wrapping_add(if e.mode == 4 { 0x4000 } else { 0 }),
                                },
                            );
                        }
                    }
                    (5, 4035) => {
                        let (dry, wet) = if e.selector == 4 {
                            (EXTREME_DEMON_DRY, EXTREME_DEMON_WET)
                        } else if let Some(i) =
                            SLIDE_SELECTORS.iter().position(|s| *s == e.selector)
                        {
                            (SLIDE_DRY + i, SLIDE_WET + i)
                        } else {
                            continue;
                        };
                        let (mut position, yaw) = character.model_world_offset(e.offset);
                        if let Some((floor, water)) = character.ground_heights(position) {
                            position[1] = water.unwrap_or(floor);
                            // FZ 817BD21C rebuilds ground orientation from the
                            // root's projected forward X. 817BCBE8 negates it
                            // for mode 2, while mode 4 uses a quarter-turn yaw.
                            let (sin, _) = Angle::from_units(yaw).sin_cos();
                            let rotation = match e.mode {
                                2 => Angle::from_radians(-libm::sinf(sin)).units(),
                                4 => yaw.wrapping_add(0x4000),
                                _ => Angle::from_radians(libm::sinf(sin)).units(),
                            };
                            PARTICLES.emit(
                                if water.is_some() { wet } else { dry },
                                Anchor::World(position, rotation),
                            );
                        }
                    }
                    (7, 4021) => {
                        if let Some(parent) = character.particle_parent() {
                            let yaw = read(actor, 4076);
                            // FZ 817BC960 follows the root with a local offset.
                            // 817BCA7C uses its negated forward X as yaw in radians.
                            let rotation = if e.mode == 2 {
                                let (sin, _) = Angle::from_units(yaw).sin_cos();
                                Angle::from_radians(-sin).units()
                            } else {
                                yaw
                            };
                            PARTICLES.emit(
                                0,
                                Anchor::JointYaw {
                                    parent,
                                    joint: -1,
                                    offset: Some(e.offset),
                                    yaw: rotation,
                                },
                            );
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    pub(super) unsafe fn demon(&mut self, actor: u32, phase: u8, full: bool, dt: f32) {
        unsafe {
            self.history.sample(actor, phase, dt);
        }
        let full = phase >= 2 && full;
        if phase != self.phase || full != self.flame_full {
            self.phase = phase;
            self.flame_full = full;
            self.until_demon = 0.;
        } else if dt <= 0. {
            return;
        }
        self.until_demon = (self.until_demon - dt).max(0.);
        if phase == 0 || self.until_demon > 0. {
            return;
        }
        // FZ 81F87696 checks the True Demon flag for the blade glow.
        // 81F8B4F8 also accepts Extreme Demon for the orange trail.
        let (glow, trail) = if full {
            (2, 2)
        } else {
            (usize::from(phase == 2), usize::from(phase >= 2))
        };
        unsafe {
            let Some(parent) = Character::from_raw(actor).and_then(Character::particle_parent)
            else {
                return;
            };
            for (hand, joint) in BLADE_JOINTS.into_iter().enumerate() {
                PARTICLES.emit(
                    [DEMON_GLOW, LEFT_DEMON_GLOW][hand] + glow,
                    Anchor::Joint {
                        parent,
                        joint: i16::from(joint),
                        offset: None,
                    },
                );
                let route = DEMON_TRAIL + hand * DEMON_PHASES + trail;
                self.bank().emit(route, Anchor::World(read(actor, 64), 0));
            }
        }
        // The final two 30 Hz keys overlap the next emission as they fade out.
        self.until_demon = DEMON_PERIOD;
    }

    pub(super) unsafe fn sharpen_slash(&mut self, actor: u32, ticks: u16) {
        if !unsafe { hunter::in_displayed_area(actor) } {
            return;
        }
        unsafe {
            self.history.sharpen(actor, self.phase, ticks);
            self.bank()
                .emit(SHARPEN_SLASH, Anchor::World(read(actor, 64), 0));
        }
    }

    pub(super) unsafe fn sharpen(&mut self, actor: u32) {
        if !unsafe { hunter::in_displayed_area(actor) } {
            return;
        }
        unsafe {
            if let Some(position) = Character::from_raw(actor)
                .and_then(|c| c.direct_joint_position(u32::from(BLADE_JOINTS[0])))
            {
                self.bank().emit(
                    SHARPEN_SPARK + (particle::random_u32() % 3) as usize,
                    Anchor::World(position, read(actor, 4076)),
                );
            }
        }
    }

    pub(super) unsafe fn sharpen_glint(&mut self, actor: u32, active: bool, elapsed: f32) {
        if !active {
            self.sharpen_flash_in = 0.;
            return;
        }
        self.sharpen_flash_in -= elapsed;
        if self.sharpen_flash_in > 0. {
            return;
        }
        unsafe {
            let Some(parent) = Character::from_raw(actor).and_then(Character::particle_parent)
            else {
                return;
            };
            // FZ type 18 alternates nodes 14/18 over its four subparticles
            // and repeats the 0..14 timeline while the blade polish is live.
            for (joint, mask) in BLADE_JOINTS.into_iter().zip([0b0101, 0b1010]) {
                self.bank().emit_layers(
                    SHARPEN_FLASH,
                    Anchor::Joint {
                        parent,
                        joint: i16::from(joint),
                        offset: None,
                    },
                    mask,
                    |_, _| {},
                );
            }
        }
        self.sharpen_flash_in = SHARPEN_FLASH_PERIOD + self.sharpen_flash_in % SHARPEN_FLASH_PERIOD;
    }
}

pub(super) unsafe fn evade(actor: u32) {
    if !unsafe { hunter::in_displayed_area(actor) } {
        return;
    }
    unsafe {
        // FZ 811EE130 follows the scene root with an offset in its local pose.
        if let Some(parent) = Character::from_raw(actor).and_then(Character::particle_parent) {
            PARTICLES.emit(
                0,
                Anchor::JointYaw {
                    parent,
                    joint: -1,
                    offset: Some([0., 90., 130.]),
                    yaw: read(actor, 4076),
                },
            );
        }
    }
}
