use mhfz_sdk::effects::{self, MotionClock};
use mhgu_sdk::geometry::Angle;
use mhgu_sdk::{
    character::Character,
    hunter,
    motion::MotionFrame,
    particle::{self, Anchor, Bank},
    scene::camera,
    weapon::style::guard::Feedback,
};

const ROUTES: &[u8] = include_bytes!("../target/assets/routes.bin");
pub(crate) static FX: Bank = Bank::new(cr"effect\frontier_tf\particles", ROUTES);
const ROWS: &[[u8; 18]] = include_bytes!("../target/assets/motion_fx.bin")
    .as_chunks()
    .0;
const PIERCE_OFFSETS: &[[u8; 12]] = include_bytes!("../target/assets/pierce_offsets.bin")
    .as_chunks()
    .0;
const JOINTS: [u8; 19] = [
    0, 14, 15, 16, 17, 18, 19, 1, 2, 5, 6, 7, 8, 9, 10, 11, 12, 3, 4,
];

pub unsafe fn preload() {
    unsafe { FX.preload() }
}

/// Suppress GU's Great Sword sharpen shine during Tonfa's whetstone clip 1210.
pub unsafe extern "C" fn allow_shell_effect(actor: u32, effect: u32) -> bool {
    !(effect == 5 && unsafe { crate::motion::current_clip(actor) } == Some(1210))
}
#[derive(Default)]
pub struct Timeline {
    pub clock: MotionClock,
    pub trails: crate::trail::Trails,
    area: Option<u8>,
    descent_delay: Option<(f32, u16)>,
}
pub unsafe fn sample(track: &mut Timeline, actor: u32, clip: u16, sample: MotionFrame, from: f32) {
    let area = unsafe { hunter::area(actor) };
    if track
        .area
        .replace(area)
        .is_some_and(|previous| previous != area)
        || !unsafe { hunter::in_displayed_area(actor) }
    {
        track.trails.clear();
        track.descent_delay = None;
        track.clock.seek(clip, from);
        return;
    }
    let Some(character) = (unsafe { Character::from_raw(actor) }) else {
        return;
    };
    if clip != 1463 {
        track.descent_delay = None;
    }
    if let Some((delay, roll)) = &mut track.descent_delay {
        *delay -= mhgu_sdk::combat::collision::scene_frames();
        if *delay <= 0. {
            let roll = *roll;
            track.descent_delay = None;
            unsafe { pierce_descent(actor, PIERCE_DESCENT_DELAYED, roll) };
        }
    }
    let dt = track.trails.time(clip, sample.frame);
    let window = track.clock.window(
        clip,
        MotionFrame {
            frame: from,
            ..sample
        },
    );
    if matches!(clip, 1022 | 1023)
        && window.contains(&8.)
        && hunter::party::member(actor).is_some_and(|m| m.role.controlled())
    {
        // 817BFD78 projects each wrist independently, then emits with zero rotation.
        for node in [14, 18] {
            let joint = u32::from(JOINTS[node - 2]);
            if let Some(mut point) = character.direct_joint_position(joint) {
                if let Some((floor, surface)) = character.ground_heights(point) {
                    point[1] = floor.max(surface.unwrap_or(floor));
                }
                unsafe { FX.emit(JUMP_GROUND, Anchor::World(point, 0)) };
            }
        }
    }
    if clip == 1210 {
        unsafe { effects::sharpen(&FX, actor, &window, SHARPEN_SPARKS) };
    }
    for event in effects::motion_events(ROWS, clip, window.start, window.end) {
        if event.kind == 0 {
            track.trails.enter(actor, event.bank, event.selector);
            continue;
        }
        let (owner, joint) = match event.node {
            0 | 1 => (actor, -1),
            2..=20 => (actor, i16::from(JOINTS[usize::from(event.node - 2)])),
            node => {
                // The hunter FSKL occupies 0..20, followed by the two weapon roots.
                let index = node - 21;
                let offset = if index < 9 { 9120 } else { 9124 };
                let part = unsafe { ((actor + offset) as *const u32).read() };
                (part, i16::from(index))
            }
        };
        // 817BD0F4 attaches type 3 directly. The engine resolves the
        // joint when the generator is created, including during model setup.
        if event.kind == 3 {
            if let Some(parent) =
                unsafe { Character::from_raw(owner).and_then(Character::particle_parent) }
            {
                let offset = Some(event.offset);
                let anchor = if event.mode == 0 {
                    Anchor::JointPose {
                        parent,
                        joint,
                        offset,
                    }
                } else if event.mode == 3 {
                    let yaw = unsafe { *((actor + 4076) as *const u16) };
                    Anchor::JointYaw {
                        parent,
                        joint,
                        offset,
                        yaw,
                    }
                } else {
                    Anchor::Joint {
                        parent,
                        joint,
                        offset,
                    }
                };
                unsafe { FX.emit(usize::from(event.selector), anchor) };
            }
            continue;
        }
        let (mut point, yaw) = character.model_world_offset(event.offset);
        let mut angles = [0, yaw, 0];
        if event.kind == 6 && event.node == 0 {
            // FSKL node 0 is the scene root. GU logical joint 0 carries
            // animated hip rotation and would turn or bury the dodge ring.
            let root = unsafe { ((actor + 176) as *const [f32; 16]).read_unaligned() };
            if root[15] == 1. {
                point = particle::transform_offset(&root, event.offset);
                if event.mode == 0 {
                    angles = effects::world_pose_angles(&root);
                } else if event.mode == 2 {
                    angles = effects::world_pose_angles_inverted(&root);
                }
            }
        } else if joint >= 0 {
            if let Some(pose) = unsafe {
                Character::from_raw(owner).and_then(|c| c.direct_joint_transform(joint as u32))
            } {
                point = particle::transform_offset(&pose, event.offset);
                if event.mode == 0 {
                    angles = effects::world_pose_angles(&pose);
                } else if event.mode == 2 {
                    angles = effects::world_pose_angles_inverted(&pose);
                }
            } else {
                continue;
            }
        }
        // FZ 817BD590 uses hunter yaw in mode 3 and adds a quarter turn
        // only in mode 4. Both snapshot the joint's position with the offset.
        if event.kind == 6 && event.mode == 4 {
            angles[1] = yaw.wrapping_add(0x4000);
        }
        let mut route = usize::from(event.selector);
        let anchor = match event.kind {
            1 => {
                let Some((floor, water)) = character.ground_heights_with_tolerance(point, 60.)
                else {
                    continue;
                };
                point[1] = water.unwrap_or(floor);
                route = if water.is_some() {
                    0
                } else if event.bank == 7 {
                    2
                } else {
                    1
                };
                Anchor::World(point, yaw)
            }
            // Type 4 samples a world pose once (817BD524).
            4 => Anchor::World(point, 0),
            6 if matches!(event.mode, 0 | 2) => Anchor::ScaledWorld {
                position: point,
                angles,
                scale: 1.,
            },
            _ => Anchor::RotatedWorld(point, angles),
        };
        unsafe { FX.emit(route, anchor) };
    }
    if matches!(clip, 1418 | 1463) && !window.is_empty() {
        unsafe { dragon_pierce(actor, clip, &window) };
        // 817C06F6 starts a provider on each original update from pose 32.
        if clip == 1463
            && libm::ceilf(window.start.max(sample.frame).max(32.) * 0.5) * 2. < window.end
            && track.descent_delay.is_none()
        {
            let roll = unsafe { *((actor + 4080) as *const u16) };
            unsafe { pierce_descent(actor, PIERCE_DESCENT, roll) };
            track.descent_delay = Some((2., roll));
        }
    }
    unsafe { track.trails.draw(actor, dt) };
}

unsafe fn dragon_pierce(actor: u32, clip: u16, window: &core::ops::Range<f32>) {
    let air = clip == 1463;
    let (at, reach) = if air { (30., 100.) } else { (42., 250.) };
    if window.contains(&at) {
        // FZ 81DE2C28 submits the family-101 angle separately from the
        // local emitter rotation. 81F47FFE yaws the source offsets without pitch.
        let ([px, py, pz], yaw) = unsafe { hunter::world_offset(actor, [0., 75., reach]) };
        let pitch = if air {
            0x1555
        } else {
            unsafe { *((actor + 4072) as *const u16) }
        };
        let (sin, cos) = Angle::from_units(yaw).sin_cos();
        unsafe {
            FX.emit_with_anchors(PIERCE_WAVE, |layer| {
                let words = PIERCE_OFFSETS[layer].as_chunks::<4>().0;
                let [x, y, z] = [words[0], words[1], words[2]].map(f32::from_le_bytes);
                let origin = [px + cos * x + sin * z, py + y, pz - sin * x + cos * z];
                Anchor::RotatedWorld(origin, [pitch, yaw, 0])
            })
        };
    }
}

unsafe fn pierce_descent(actor: u32, route: usize, roll: u16) {
    const JOINT: u8 = JOINTS[9 - 2];
    let Some(character) = (unsafe { Character::from_raw(actor) }) else {
        return;
    };
    let Some(parent) = character.particle_parent() else {
        return;
    };
    let [pitch, yaw] = if route == PIERCE_DESCENT {
        // 81E6FD80 seeds the provider angles from the hunter.
        unsafe { ((actor + 4072) as *const [u32; 2]).read().map(|angle| angle as u16) }
    } else {
        let Some(joint) = character.direct_joint_transform(u32::from(JOINT)) else {
            return;
        };
        // 81E70430 takes pitch and yaw from the joint's Z axis on its first
        // update. The provider keeps those angles while the joint position follows.
        let [x, y, z] = [joint[8], joint[9], joint[10]];
        [libm::atan2f(y, libm::hypotf(x, z)), libm::atan2f(x, z)]
            .map(|angle| (angle * (65536. / core::f32::consts::TAU) + 0.5) as i32 as u16)
    };
    unsafe {
        FX.emit(
            route,
            Anchor::JointAngles {
                parent,
                joint: i16::from(JOINT),
                offset: Some([0., 100., 0.]),
                angles: [pitch, yaw, roll],
            },
        )
    };
}

const RELEASE_ROUTE: usize = 35;

pub fn has_release(id: u8) -> bool {
    matches!(id, 47 | 50 | 51 | 88..=90 | 95..=97 | 127..=135)
}

pub unsafe fn start_release(actor: u32) {
    if !unsafe { hunter::in_displayed_area(actor) } {
        return;
    }
    if let Some(parent) = unsafe { Character::from_raw(actor).and_then(Character::particle_parent) }
    {
        unsafe {
            FX.emit(
                RELEASE_ROUTE,
                Anchor::JointPose {
                    parent,
                    joint: i16::from(JOINTS[0]),
                    offset: None,
                },
            );
        }
    }
    unsafe { crate::media::blade(actor, 22) };
}

pub unsafe fn ground_release(actor: u32, id: u8) {
    if !unsafe { hunter::in_displayed_area(actor) } {
        return;
    }
    let Some(character) = (unsafe { Character::from_raw(actor) }) else {
        return;
    };
    let Some(mut point) = character.direct_joint_position(u32::from(JOINTS[0])) else {
        return;
    };
    let Some((ground, water)) = character.ground_heights_with_tolerance(point, 300.) else {
        return;
    };
    point[1] = water.unwrap_or(ground);
    let variant = match id {
        47 | 89 | 128 => 1,
        50 | 90 | 129 => 2,
        51 => 3,
        _ => 0,
    };
    let route = RELEASE_ROUTE + 1 + variant + usize::from(water.is_some() && variant != 0) * 3;
    let yaw = character.model_yaw();
    unsafe {
        FX.emit(route, Anchor::World(point, yaw));
    }
    if id == 51 {
        unsafe { crate::media::blade(actor, 23) };
    }
}

/// FZ 81DE1B3C/81DE1B82 are the family-100 constructors for rows 105..110.
/// They rotate the forward offset by hunter yaw and add it to the piston tip.
pub unsafe fn muzzle(actor: u32, offhand: bool) {
    if !unsafe { hunter::in_displayed_area(actor) } {
        return;
    }
    let (slot, tip, x) = if offhand {
        (9124, 17, -2.)
    } else {
        (9120, 8, 0.)
    };
    let owner = unsafe { *((actor + slot) as *const u32) };
    if let Some(tip) =
        unsafe { Character::from_raw(owner).and_then(|c| c.direct_joint_position(tip)) }
    {
        let character = unsafe { Character::from_raw(actor) }.expect("live hunter");
        let origin = character.position();
        let (world, yaw) = character.model_world_offset([x, 0., 250.]);
        let position = core::array::from_fn(|i| tip[i] + (world[i] - origin[i]));
        unsafe {
            FX.emit(34, Anchor::World(position, yaw));
        }
    }
    unsafe { crate::media::blade(actor, 27) };
}

/// The EX charge plume is sampled at FZ hunter joint 14 (GU wrist 8).
pub unsafe fn charged_wrist(actor: u32) {
    if !unsafe { hunter::in_displayed_area(actor) } {
        return;
    }
    let Some(character) = (unsafe { Character::from_raw(actor) }) else {
        return;
    };
    let Some(pose) = character.direct_joint_transform(u32::from(JOINTS[12])) else {
        return;
    };
    let point = particle::transform_offset(&pose, [0., 0., -20.]);
    unsafe {
        FX.emit(33, Anchor::World(point, character.model_yaw()));
    }
}

// Last five routes are FZ 4010:52..56. The three sustained layers stop
// on tier change or when the hunter leaves the charging motion.
pub const TAIL_BLEED: usize = ROUTES.len() / 4 - 17;
pub const FULL_HALO: usize = ROUTES.len() / 4 - 7;
pub const ARMED_HALO: usize = FULL_HALO + 1;
const PISTON_ROUTE: usize = FULL_HALO - 5;
const FIST_PROGRESS: usize = PISTON_ROUTE - 4;
const PAIR_ROUTE: usize = TAIL_BLEED - 5;
const PIERCE_WAVE: usize = PAIR_ROUTE - 3;
const PIERCE_DESCENT: usize = PAIR_ROUTE - 2;
const PIERCE_DESCENT_DELAYED: usize = PAIR_ROUTE - 1;
const SHARPEN_SPARKS: usize = PIERCE_WAVE - 2;
const JUMP_GROUND: usize = SHARPEN_SPARKS - 1;
const GUARD_SPRAY: usize = JUMP_GROUND - 8;
const GUARD_GLOW: usize = GUARD_SPRAY + 1;

pub unsafe extern "C" fn guard_impact(actor: u32, point: &[f32; 3], yaw: u16) -> Feedback {
    let Some(hunter) = (unsafe { hunter::Hunter::from_raw(actor) }) else {
        return Feedback::default();
    };
    if !hunter.in_displayed_area() {
        return Feedback::default();
    }
    // 16:6 plays its cue when the central glow is created.
    let anchor = Anchor::World(*point, 0);
    let mut spawned = false;
    unsafe { FX.emit_tracked(GUARD_GLOW, anchor, |_| spawned = true) };
    if !spawned {
        return Feedback::default();
    }
    let sound = crate::media::guard_impact(hunter, *point);
    unsafe {
        // 81F9FA5A draws a fresh variant on each of the first two ticks.
        for first in [GUARD_GLOW + 1, GUARD_GLOW + 4] {
            FX.emit(first + (particle::random_u32() % 3) as usize, anchor);
        }
        FX.emit(GUARD_SPRAY, Anchor::World(*point, yaw));
    }
    Feedback {
        effect: true,
        sound,
    }
}

fn wrist_pair(actor: u32, route: usize) {
    if !unsafe { hunter::in_displayed_area(actor) } {
        return;
    }
    if let Some(parent) = unsafe { Character::from_raw(actor).and_then(Character::particle_parent) }
    {
        // 81DE2726 takes hunter joints 14/18 for the unrotated pair.
        for source in [14, 18] {
            let joint = i16::from(JOINTS[source - 2]);
            unsafe {
                FX.emit(
                    route,
                    Anchor::JointYaw {
                        parent,
                        joint,
                        offset: None,
                        yaw: 0,
                    },
                )
            };
        }
    }
}

pub fn evade_bonus(actor: u32) {
    wrist_pair(actor, PAIR_ROUTE + 3);
}

pub fn evade_bonus_pulse(actor: u32) {
    wrist_pair(actor, PAIR_ROUTE + 4);
}

/// 81ECD848 emits 4012:31 on both wrists every 4 Frontier 30 Hz ticks (8 GU frames)
/// while the evade bonus remains active.
#[derive(Default)]
pub struct EvadeBonusLights(f32);

impl EvadeBonusLights {
    pub const fn new() -> Self {
        Self(0.)
    }

    pub fn reset(&mut self) {
        self.0 = 0.;
    }

    pub fn advance(&mut self, active: bool, elapsed: f32) -> bool {
        if !active {
            self.0 = 0.;
            return false;
        }
        self.0 += elapsed;
        if self.0 >= 8. {
            self.0 %= 2.;
            return true;
        }
        false
    }
}

/// 81ED0690 counts 30 Hz updates during the dance and its finisher.
#[derive(Default)]
pub struct DanceLights(f32);

impl DanceLights {
    pub fn reset(&mut self) {
        self.0 = 0.;
    }

    pub fn tick(&mut self, actor: u32, count: u8, elapsed: f32) {
        self.0 += elapsed;
        let tier = fist_tier(count);
        if tier == 0 {
            return;
        }
        let period = if tier == 3 { 6. } else { 8. };
        if self.0 >= period {
            // Reset the source tick count, retaining a half-tick sample.
            self.0 %= 2.;
            wrist_pair(actor, PAIR_ROUTE + tier - 1);
        }
    }
}

pub fn finishing_yaw() -> u16 {
    // 819374CA uses atan2(-view.z, view.x), in unsigned turn units.
    unsafe { camera::direction() }.map_or(0, |[x, _, z]| {
        (libm::atan2f(-z, x) * 65536. / core::f32::consts::TAU + 0.5) as i32 as u16
    })
}
const CHARGE_ROUTE: usize = ROUTES.len() / 4 - 5;
const CHARGE_SLOTS: usize = 32;
static AURAS: particle::TrackedUnits<{ 4 * CHARGE_SLOTS }> = particle::TrackedUnits::new();

fn fist_tier(count: u8) -> usize {
    [1476, 1478, 1480]
        .into_iter()
        .filter(|&at| u16::from(count) > crate::program::param(at))
        .count()
}

pub fn fist_progress(actor: u32, count: u8) {
    if !unsafe { hunter::in_displayed_area(actor) } {
        return;
    }
    // 81DE1BC8 increments on strike creation, even if the punch misses.
    // 81ED04A6 chooses the selector; 81ED04DC alternates FZ nodes 18 and 14.
    let tier = fist_tier(count);
    let source = if count & 1 == 0 { 14 } else { 18 };
    let joint = JOINTS[source - 2];
    if let Some(character) = unsafe { Character::from_raw(actor) }
        && let Some(point) = character.direct_joint_position(u32::from(joint))
    {
        unsafe {
            FX.emit(
                FIST_PROGRESS + tier,
                Anchor::World(point, character.model_yaw()),
            )
        };
    }
}

pub fn piston_flash(actor: u32, side: usize, clip: u8) {
    if !unsafe { hunter::in_displayed_area(actor) } {
        return;
    }
    // 817BDD04 dispatches bank 4010 from each hand's secondary MOT.
    let route = match clip {
        7 => 0,
        8 | 18 => 1,
        9 | 10 | 19 | 28 => 2,
        14 | 22 => 3,
        15 | 16 | 23..=26 => 4,
        _ => return,
    };
    let owner = unsafe { ((actor + 9120 + 4 * side as u32) as *const u32).read() };
    if let Some(parent) = unsafe { Character::from_raw(owner).and_then(Character::particle_parent) }
    {
        unsafe {
            FX.emit(
                PISTON_ROUTE + route,
                Anchor::JointPose {
                    parent,
                    joint: if side == 0 { 3 } else { 12 },
                    offset: None,
                },
            );
        }
    }
}

pub fn bind_charge(style: u32) -> bool {
    extern "C" fn released(unit: u32) {
        AURAS.forget(unit);
        crate::trail::released(unit);
    }
    AURAS.bind(style, released)
}

#[derive(Default)]
pub struct Charge {
    stage: u8,
    slot: Option<usize>,
    aura_pending: u32,
    flash_pending: u32,
    sound_in: f32,
}

impl Charge {
    pub fn clear(&mut self) {
        if let Some(slot) = self.slot.take() {
            unsafe { AURAS.stop_slots(slot..slot + CHARGE_SLOTS) };
        }
        self.stage = 0;
    }

    pub unsafe fn update(
        &mut self,
        actor: u32,
        id: u8,
        clip: u16,
        time: mhfz_sdk::action::Time,
        local: bool,
    ) {
        if !unsafe { hunter::in_displayed_area(actor) } {
            self.clear();
            return;
        }
        // 81ED37F8 supplies the three rows to 81ED18A4. Clip 1409
        // reaches its third stage on frame 60 of the second pass.
        let (first, second, last, cycle, period) = match (id, clip) {
            (46 | 59, 1416) => (14., 94., 154., 0, 50.),
            (87, 1403) => (0., 30., 64., 0, 24.),
            (94, 1409) => (40., 100., 60., 1, 50.),
            _ => {
                self.clear();
                return;
            }
        };
        if time.blend > 0. {
            return;
        }
        let stage = if time.cycles > cycle || time.cycles == cycle && time.frame >= last {
            3
        } else if time.cycles > 0 || time.frame >= second {
            2
        } else if time.frame >= first {
            1
        } else {
            0
        };
        if stage == 0 {
            self.clear();
            return;
        }
        if stage > self.stage {
            if self.stage == 0 {
                self.sound_in = 0.;
            }
            self.clear();
            let Some(member) = mhgu_sdk::hunter::party::member(actor) else {
                return;
            };
            let player = member.index();
            self.slot = Some(player * CHARGE_SLOTS);
            self.stage = stage;
            self.aura_pending = u32::MAX;
            self.flash_pending = if stage > 1 { u32::MAX } else { 0 };
            if local && stage > 1 {
                unsafe { crate::media::blade(actor, 21) };
            }
        }
        if local {
            self.sound_in -= mhgu_sdk::combat::collision::scene_frames();
            if self.sound_in <= 0. {
                unsafe { crate::media::blade(actor, if self.stage == 3 { 20 } else { 19 }) };
                self.sound_in = period + self.sound_in % period;
            }
        }
        if self.aura_pending == 0 && self.flash_pending == 0 {
            return;
        }
        let Some(parent) =
            (unsafe { Character::from_raw(actor).and_then(Character::particle_parent) })
        else {
            return;
        };
        let anchor = Anchor::JointPose {
            parent,
            joint: 0,
            offset: None,
        };
        let aura = CHARGE_ROUTE + 2 * usize::from(self.stage - 1);
        if self.flash_pending != 0 {
            self.flash_pending =
                unsafe { FX.emit_layers(aura - 1, anchor, self.flash_pending, |_, _| {}) };
        }
        if let Some(slot) = self.slot
            && self.aura_pending != 0
        {
            self.aura_pending =
                unsafe { AURAS.emit_layers(&FX, aura, anchor, self.aura_pending, slot) };
        }
    }
}

impl Drop for Charge {
    fn drop(&mut self) {
        self.clear();
    }
}
