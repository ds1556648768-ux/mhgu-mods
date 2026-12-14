use crate::{native, read};
use mhfz_sdk::effects::{MotionClock, world_pose_angles, world_pose_angles_inverted};
use mhgu_sdk::{
    character::Character,
    hunter,
    motion::MotionFrame,
    particle::{self, Anchor, Bank, TrackedUnits},
    scene::camera,
    weapon::style::remote::PLAYER_COUNT,
};

static BANK: Bank = Bank::new(
    cr"effect\frontier_gl\particles",
    include_bytes!("../target/assets/effects/routes.bin"),
);
const TRACKS: &[[u8; 18]] = include_bytes!("../target/assets/effects/motion_fx.bin")
    .as_chunks()
    .0;
const BARREL: &[u16] = &[
    0, 1, 2, 3, 4, 5, 6, 7, 11, 13, 14, 15, 16, 17, 18, 22, 23, 24, 25,
];
const GROUND: &[u16] = &[2, 4, 11, 16];
const FLASH: usize = BARREL.len() + 2 * GROUND.len() + 3;
const BLADE: usize = FLASH + 8;
const CASING: usize = BLADE + 12;
const WINDUP: usize = CASING + 1;
const CHAMBER: usize = CASING + 2;
const VAPOUR: usize = CASING + 3;
const STEAM: usize = CASING + 4;
const UPWARD_SHELL: usize = STEAM + 1;
const WYVERN_BLAST: usize = UPWARD_SHELL + 3;
const WYVERN_SMOKE: usize = WYVERN_BLAST + 1;
const CHAMBER_BLAST: usize = WYVERN_SMOKE + 1;
const ELEMENT_SHELL: usize = CHAMBER_BLAST + 1;
const IMPACT_BURST: usize = ELEMENT_SHELL + 5;
const NORMAL_BURST: usize = IMPACT_BURST + 1;
const LONG_BURST: usize = NORMAL_BURST + 1;
const CORE_LAYERS: usize = 2;
const FLAME_LAYERS: usize = CORE_LAYERS + 7;
const SHELL_SMOKE: usize = LONG_BURST + 1;
const HIGH_SHELL_SMOKE: usize = SHELL_SMOKE + 1;
const VENT: usize = HIGH_SHELL_SMOKE + 1;
const IMPACT_HIT: usize = VENT + 1;
const STRONG_GUARD_FLASH: usize = IMPACT_HIT + 1;
const BARREL_ATTACHMENTS: u32 = 0x188ff10;
const BARREL_ATTACHMENT_COUNT: u32 = 26;
// Vita 81FBE17C's [128, 25, 201] and the accessory origin [105, 15, 167],
// expressed in the blade basis of 81FBE3D4 (pitch -5 degrees, yaw 0.546288).
const FZ_BLADE: [f32; 3] = [4.947385, 4.140475, 239.51697];
const FZ_ACCESSORY: [f32; 3] = [2.958482, -2.248039, 197.80089];
static FLAMES: TrackedUnits<{ FLAME_LAYERS * (1 + PLAYER_COUNT) }> = TrackedUnits::new();
const BARREL_LAYERS: usize = 4;
static MUZZLES: TrackedUnits<{ BARREL_LAYERS * (1 + PLAYER_COUNT) }> = TrackedUnits::new();

pub fn install() {
    extern "C" fn released(unit: u32) {
        FLAMES.forget(unit);
        MUZZLES.forget(unit);
    }
    FLAMES.bind(crate::STYLE_ID, released);
    MUZZLES.bind(crate::STYLE_ID, released);
}

#[derive(Default)]
pub struct Muzzle {
    owner: Option<usize>,
    pending: u32,
    route: usize,
}

impl Muzzle {
    pub fn stop(&mut self) {
        if let Some(owner) = self.owner.take() {
            let first = owner * BARREL_LAYERS;
            unsafe { MUZZLES.stop_slots(first..first + BARREL_LAYERS) };
        }
    }

    pub fn start_charge(&mut self, owner: usize) {
        self.start(owner, WINDUP);
    }

    pub fn start_steam(&mut self, owner: usize) {
        self.start(owner, STEAM);
    }

    fn start(&mut self, owner: usize, route: usize) {
        self.stop();
        self.owner = Some(owner);
        self.route = route;
        self.pending = (1 << BANK.layer_count(route).unwrap_or(0)) - 1;
    }

    pub unsafe fn update(&mut self, actor: u32) {
        if let Some(owner) = self.owner
            && self.pending != 0
            && let Some(anchor) = unsafe {
                if self.route == WINDUP {
                    Barrel::equipped(actor).map(|barrel| barrel.frontier_anchor(FZ_BLADE))
                } else {
                    muzzle(actor)
                }
            }
        {
            self.pending = unsafe {
                MUZZLES.emit_layers(
                    &BANK,
                    self.route,
                    anchor,
                    self.pending,
                    owner * BARREL_LAYERS,
                )
            };
        }
    }
}

impl Drop for Muzzle {
    fn drop(&mut self) {
        self.stop();
    }
}

unsafe fn muzzle(actor: u32) -> Option<Anchor> {
    unsafe {
        let barrel = Barrel::equipped(actor)?;
        Some(barrel.anchor(barrel.muzzle_point()?))
    }
}

pub unsafe fn chamber(actor: u32, inserted: bool) {
    if let Some(anchor) = unsafe { muzzle(actor) } {
        unsafe { BANK.emit(if inserted { CHAMBER } else { VAPOUR }, anchor) };
    }
}

/// FZ type 38 takes a snapshot of hunter node 14, which maps to GU joint 8.
pub(super) unsafe fn shell_pose(actor: u32) -> [f32; 16] {
    unsafe {
        if let Some(matrix) = Character::from_raw(actor).and_then(|c| c.direct_joint_transform(8)) {
            return matrix;
        }
        // A model change can temporarily leave joint 8 unmapped. Keep the
        // same authored shot, using the held weapon's current basis then.
        if let Some(barrel) = Barrel::equipped(actor)
            && let Some(weapon_pose) = hunter::weapon_joint_pose(actor, barrel.joint as u8)
        {
            return weapon_pose;
        }
        let ([x, y, z], yaw) = hunter::world_offset(actor, [0.; 3]);
        let (sin, cos) = mhgu_sdk::geometry::Angle::from_units(yaw).sin_cos();
        [
            cos, 0., -sin, 0., 0., 1., 0., 0., sin, 0., cos, 0., x, y, z, 1.,
        ]
    }
}

#[derive(Clone, Copy)]
pub enum Flash {
    Shell,
    LargeShell,
    Wyvern,
}

impl Flash {
    pub fn shell(large: bool) -> Self {
        if large { Self::LargeShell } else { Self::Shell }
    }
}

// 81FC250A snapshots the wrist once for both 31/0 and 31/1.
fn blast_origin(pose: &[f32; 16]) -> [f32; 3] {
    particle::transform_offset(pose, [105., 15., 167.])
}

pub unsafe fn shell_flash(actor: u32, charge: Option<mhgu_sdk::weapon::Element>) {
    let charged = charge.is_some();
    let element = charge.map_or(0, |element| element.id());
    if element != 0 {
        let selector = [0, 1, 2, 4, 3][usize::from(element - 1)];
        unsafe { emit_muzzle(actor, ELEMENT_SHELL + selector) };
        return;
    }
    unsafe {
        // 81202C5E reads 824F02FC: normal, wide and long use variants 0, 2 and 1.
        let family = if charged { 0 } else { crate::shell::shell_type(actor) };
        let pose = shell_pose(actor);
        let point = blast_origin(&pose);
        let flash = Flash::shell(charged || family != 0);
        BANK.emit(UPWARD_SHELL + flash as usize, Anchor::ScaledWorld { position: point, angles: world_pose_angles(&pose), scale: 1. });
        let route = if charged { IMPACT_BURST } else { [NORMAL_BURST, IMPACT_BURST, LONG_BURST][family as usize] };
        emit_blast(actor, route, point, pose);
    }
}

unsafe fn emit_blast(actor: u32, route: usize, point: [f32; 3], mut pose: [f32; 16]) {
    unsafe {
        pose[12..15].copy_from_slice(&point);
        let angles = world_pose_angles(&pose);
        let (sin, cos) = (0.51951915, 0.8544588); // 8100C160, yaw 0x3f0bd989 radians.
        let world = |[x, y, z]: [f32; 3]| particle::transform_offset(&pose, [x*cos + z*sin, y, z*cos - x*sin]);
        if route == IMPACT_BURST {
            // 81FC250A samples three offsets and reuses each for both particle groups.
            let points: [[f32; 3]; 3] = core::array::from_fn(|_| world(core::array::from_fn(|_| {
                (particle::random_u32() % 201) as f32 - 150.
            })));
            for i in 0..6 {
                BANK.emit_layers(route, Anchor::ScaledWorld { position: points[i % 3], angles, scale: 1. }, 1 << i, |_, _| {});
            }
            for (ticks, pos) in [4, 8, 13].into_iter().zip(points) { crate::sound::blast(actor, ticks, 134, pos); }
        } else {
            BANK.emit(route, Anchor::ScaledWorld { position: point, angles, scale: 1. });
            if route == LONG_BURST {
                crate::sound::blast(actor, 4, 133, world([0., 0., 80.]));
            } else if route == WYVERN_BLAST {
                for (ticks, distance) in [(5, 160.), (8, 320.), (11, 480.), (14, 640.)] {
                    crate::sound::blast(actor, ticks, 135, world([0., 0., distance]));
                }
            }
        }
    }
}

unsafe fn emit_muzzle(actor: u32, route: usize) {
    unsafe {
        let anchor = muzzle(actor).unwrap_or_else(|| {
            let pose = shell_pose(actor);
            Anchor::RotatedWorld(
                particle::transform_offset(&pose, [0., 0., 150.]),
                world_pose_angles(&pose),
            )
        });
        BANK.emit(route, anchor);
    }
}

pub unsafe fn wyvern_fire(actor: u32, chambered: bool) {
    unsafe {
        let pose = shell_pose(actor);
        let angles = world_pose_angles(&pose);
        if chambered {
            BANK.emit(CHAMBER_BLAST, chamber_anchor(&pose, 0.));
        } else {
            let point = blast_origin(&pose);
            let origin = Anchor::ScaledWorld { position: point, angles, scale: 1. };
            BANK.emit(UPWARD_SHELL + Flash::Wyvern as usize, origin);
            emit_blast(actor, WYVERN_BLAST, point, pose);
        }
        shell_smoke(actor, 3);
    }
}

pub unsafe fn shell_smoke(actor: u32, variant: u16) {
    let route = match variant {
        0 | 1 => SHELL_SMOKE,
        2 => HIGH_SHELL_SMOKE,
        3 => WYVERN_SMOKE,
        _ => return,
    };
    unsafe {
        let anchor = muzzle(actor).unwrap_or_else(|| {
            let pose = shell_pose(actor);
            Anchor::RotatedWorld(
                particle::transform_offset(&pose, [110., 16., 170.]),
                world_pose_angles(&pose),
            )
        });
        BANK.emit(route, anchor);
    }
}

fn chamber_anchor(pose: &[f32; 16], forward_offset: f32) -> Anchor {
    let mut local = crate::ballistics::chamber_effect();
    // 81202C5E uses 150 units along the same local axis as 812025C2's 200.
    for i in 0..3 {
        local[12 + i] += local[8 + i] * forward_offset;
    }
    let world = core::array::from_fn(|i| {
        let row = i % 4;
        let col = i / 4 * 4;
        pose[row] * local[col] + pose[4 + row] * local[col + 1]
            + pose[8 + row] * local[col + 2] + pose[12 + row] * local[col + 3]
    });
    Anchor::RotatedWorld([world[12], world[13], world[14]], world_pose_angles(&world))
}

pub unsafe fn vent(actor: u32) {
    unsafe { BANK.emit(VENT, chamber_anchor(&shell_pose(actor), -50.)) };
}

pub unsafe fn impact(point: [f32; 3]) {
    unsafe {
        let forward = camera::direction().unwrap_or([0., 0., 1.]);
        let (sin, cos) = mhgu_sdk::geometry::Bearing::between_xz((0., 0.), (forward[0], forward[2])).yaw.sin_cos();
        let right = [cos, 0., -sin];
        let up = [-sin * forward[1], sin * forward[0] + cos * forward[2], -cos * forward[1]];
        let sample = || ((particle::random_u32() & 1023) as i32 - 512) as f32;
        let offset = |x, y, depth| core::array::from_fn(|i| {
            point[i] + right[i] * x + up[i] * y - forward[i] * depth
        });
        BANK.emit_layers(IMPACT_HIT, Anchor::World(point, 0), 7, |_, _| {});
        // 81F9C16C gives each of the two satellite flashes an independent 50% chance.
        for _ in 0..2 {
            if particle::random_u32() & 1 == 0 {
                let mask = 1 << (3 + (particle::random_u32() & 3));
                BANK.emit_layers(IMPACT_HIT, Anchor::World(offset(sample()*0.2, sample()*0.2, 0.), 0),
                    mask, |_, _| {});
            }
        }
        for i in 0..3 {
            let kind = particle::random_u32() & 3;
            let scale = 0.7 + (particle::random_u32() & 1023) as f32 * 0.0008;
            let position = offset(sample()*0.2, sample()*0.1, -30. - i as f32 * 5.);
            BANK.emit_layers(IMPACT_HIT, Anchor::ScaledWorld { position, angles: [0; 3], scale },
                1 << (7 + kind), |_, _| {});
        }
    }
}

pub unsafe fn casings(actor: u32, count: u8) {
    if count == 0 {
        return;
    }
    unsafe {
        let Some(pose) = Character::from_raw(actor).and_then(|c| c.direct_joint_transform(8))
        else {
            return;
        };
        let angles = world_pose_angles(&pose);
        for index in 0..count {
            let offset = [
                12. + 8. * f32::from(index % 3),
                8.,
                42. + 7. * f32::from(index),
            ];
            BANK.emit(
                CASING,
                Anchor::RotatedWorld(particle::transform_offset(&pose, offset), angles),
            );
        }
    }
}

#[derive(Default)]
pub struct Flame {
    owner: Option<usize>,
    core_route: usize,
    pending: [u32; 3],
    remaining: f32,
}

struct Barrel {
    weapon: u32,
    data: u32,
    parent: u32,
    joint: i16,
    bind: [f32; 16],
    min: [f32; 3],
    span: f32,
    tip: f32,
}

impl Barrel {
    unsafe fn muzzle_point(&self) -> Option<[f32; 3]> {
        // GU 11B0C38 uses the third w09 equipment parameter.
        let variant = unsafe { self.variant(2) };
        (variant < 4).then(|| unsafe { read(forge::mem::text_addr(), 0x1890250 + 16 * variant) })
    }

    unsafe fn variant(&self, field: u32) -> u32 {
        unsafe {
            native!(
                0x13f614,
                self.data,
                u32::from(crate::WEAPON),
                read(self.weapon, 4992),
                field
            )
        }
    }

    fn anchor(&self, point: [f32; 3]) -> Anchor {
        let offset = self.bind_offset(point);
        Anchor::JointPose {
            parent: self.parent,
            joint: self.joint,
            offset: Some(offset),
        }
    }

    fn bind_offset(&self, point: [f32; 3]) -> [f32; 3] {
        let position = core::array::from_fn(|axis| (point[axis] - self.min[axis]) / self.span);
        particle::transform_offset(&self.bind, position)
    }

    fn frontier_point(&self, point: [f32; 3]) -> [f32; 3] {
        point.map(|v| v * (self.tip / FZ_BLADE[2]))
    }

    fn frontier_anchor(&self, point: [f32; 3]) -> Anchor {
        self.anchor(self.frontier_point(point))
    }

    unsafe fn equipped(actor: u32) -> Option<Self> {
        unsafe {
            let weapon = read(actor, 9120);
            let parent = Character::from_raw(weapon)?.particle_parent()?;
            let model: u32 = read(weapon, 240);
            if model == 0 {
                return None;
            }
            let base = forge::mem::text_addr();
            let data: u32 = read(base, 0x1856b18);
            if data == 0 {
                return None;
            }
            // GU 455EB8 selects the animated barrel attachment for each weapon variant.
            let variant = native!(
                0x13f614,
                data,
                u32::from(crate::WEAPON),
                read(weapon, 4992),
                1
            );
            if variant >= BARREL_ATTACHMENT_COUNT {
                return None;
            }
            let joint: i16 = read(base, BARREL_ATTACHMENTS + 32 * variant);
            let logical = u8::try_from(joint).ok()?;
            let remap = read(weapon, 1176);
            if remap == 0 {
                return None;
            }
            let bone = u32::from(read::<u8>(remap, u32::from(logical)));
            let inverse_binds: u32 = read(model, 112);
            if bone == 255 || bone >= read(model, 104) || inverse_binds == 0 {
                return None;
            }
            // B490CC loads the MOD's quantization span, bounds and inverse binds.
            // The inverse bind expects normalized mesh coordinates, not model units.
            let span: f32 = read(model, 168);
            let min: [f32; 3] = read(model, 192);
            let tip: f32 = read(model, 216);
            if !span.is_finite() || span <= 0. || !tip.is_finite() || tip <= 0. {
                return None;
            }
            Some(Self {
                weapon,
                data,
                parent,
                joint,
                bind: read(inverse_binds, 64 * bone),
                min,
                span,
                tip,
            })
        }
    }
}

unsafe fn blade_anchors(actor: u32, fire: bool) -> Option<[Anchor; 3]> {
    unsafe {
        let barrel = Barrel::equipped(actor)?;
        // 827BF144 uses separate main and halo offsets for non-fire elements.
        // Map the source forward reference to the GU model's tip.
        let [main, halo] = if fire { [1., 1.] } else { [0.86, 0.98] };
        Some(
            [(FZ_BLADE, main), (FZ_BLADE, halo), (FZ_ACCESSORY, 1.)]
                .map(|(point, ratio)| barrel.frontier_anchor(point.map(|v| v * ratio))),
        )
    }
}

impl Flame {
    pub fn stop(&mut self) {
        if let Some(owner) = self.owner.take() {
            let first = FLAME_LAYERS * owner;
            unsafe { FLAMES.stop_slots(first..first + FLAME_LAYERS) };
        }
    }

    pub unsafe fn start(&mut self, actor: u32, owner: usize) -> u8 {
        self.stop();
        self.owner = Some(owner);
        self.remaining = 100.; // Type 31/4 lives for 50 FZ logic ticks.
        unsafe {
            let (element, _) = crate::ballistics::weapon_element(actor);
            let row = if element != mhgu_sdk::weapon::Element::NONE {
                usize::from(element.id() - 1)
            } else {
                5 // FZ 81202256 selects row 7 for a weapon without an element.
            };
            self.core_route = BLADE + 2 * row;
            let accessory_count = BANK.layer_count(self.core_route + 1).unwrap_or(0);
            self.pending = [0b01, 0b10, (1 << accessory_count) - 1];
            self.update(actor, 0.);
            if element.id() == 0 { 7 } else { element.id() }
        }
    }

    pub unsafe fn update(&mut self, actor: u32, elapsed: f32) {
        let Some(owner) = self.owner else { return };
        self.remaining -= elapsed;
        if self.remaining <= 0. {
            self.stop();
            return;
        }
        if self.pending == [0; 3] {
            return;
        }
        unsafe {
            let Some([main, halo, accessories]) = blade_anchors(actor, self.core_route == BLADE)
            else {
                return;
            };
            // Main and halo share a PEL route but use separate attachment offsets.
            let first_slot = FLAME_LAYERS * owner;
            let layers = [
                (self.core_route, first_slot, main),
                (self.core_route, first_slot, halo),
                (self.core_route + 1, first_slot + CORE_LAYERS, accessories),
            ];
            for ((route, slot, anchor), pending) in layers.into_iter().zip(&mut self.pending) {
                if *pending != 0 {
                    *pending = FLAMES.emit_layers(&BANK, route, anchor, *pending, slot);
                }
            }
        }
    }
}

impl Drop for Flame {
    fn drop(&mut self) {
        self.stop();
    }
}

pub unsafe fn ignition(actor: u32) {
    unsafe { mhfz_sdk::effects::sword_flash(&BANK, actor, FLASH) };
}

pub unsafe fn preload() {
    unsafe { BANK.preload() };
}

fn route(bank: u16, selector: u16) -> Option<usize> {
    let (first, ids) = match bank {
        4006 if selector == 3 => return Some(STRONG_GUARD_FLASH),
        4027 => (0, BARREL),
        4035 => (BARREL.len(), GROUND),
        4036 => (BARREL.len() + GROUND.len(), GROUND),
        _ => return None,
    };
    ids.iter().position(|&id| id == selector).map(|i| first + i)
}

pub unsafe fn update(clock: &mut MotionClock, actor: u32, clip: u16, sample: MotionFrame) {
    unsafe {
        let Some(character) = Character::from_raw(actor) else {
            return;
        };
        for event in clock.advance(TRACKS, clip, sample) {
            let joint = match event.node {
                0 => -1,
                2 => 0,
                5 => 16,
                8 => 19,
                10 => 2,
                14 => 8,
                21 => 0,
                18 => 12,
                _ => continue,
            };
            if matches!(event.kind, 3 | 7) && event.mode == 0 {
                let model = if event.node == 21 {
                    Character::from_raw(read(actor, 9120))
                } else {
                    Some(character)
                };
                if let (Some(parent), Some(route)) = (
                    model.and_then(Character::particle_parent),
                    route(event.bank, event.selector),
                ) {
                    BANK.emit(
                        route,
                        Anchor::JointPose {
                            parent,
                            joint,
                            offset: Some(event.offset),
                        },
                    );
                }
                continue;
            }
            let (mut pos, yaw) = character.model_world_offset(event.offset);
            let mut angles = [
                0,
                yaw.wrapping_add(match event.mode {
                    2 => 0x8000,
                    4 => 0x4000,
                    _ => 0,
                }),
                0,
            ];
            if joint >= 0 {
                let Some(pose) = character.direct_joint_transform(joint as u32) else {
                    continue;
                };
                pos = particle::transform_offset(&pose, event.offset);
                if event.mode == 0 {
                    angles = world_pose_angles(&pose);
                } else if event.mode == 2 {
                    angles = world_pose_angles_inverted(&pose);
                }
            }
            let mut wet = false;
            if matches!(event.kind, 1 | 5) {
                if let Some((floor, water)) = character.ground_heights(pos) {
                    wet = water.is_some();
                    pos[1] = water.unwrap_or(floor);
                } else if event.kind == 1 {
                    continue;
                }
            }
            let index = if event.kind == 1 {
                let foot = BARREL.len() + 2 * GROUND.len();
                if wet {
                    pos[1] += 5.;
                    foot
                } else if event.bank == 7 {
                    foot + 2
                } else {
                    foot + 1
                }
            } else if let Some(index) = route(
                event.bank + u16::from(wet && event.bank == 4035),
                event.selector,
            ) {
                index
            } else {
                continue;
            };
            if event.mode == 5 {
                // 817BD21C leaves the rotation callback empty in mode 5.
                angles = [0; 3];
            }
            let anchor = if event.kind == 6 && matches!(event.mode, 0 | 2) {
                Anchor::ScaledWorld {
                    position: pos,
                    angles,
                    scale: 1.,
                }
            } else {
                Anchor::RotatedWorld(pos, angles)
            };
            BANK.emit(index, anchor);
        }
    }
}
