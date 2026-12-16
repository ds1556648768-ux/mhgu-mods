//! Back aura, motion events and uShell046 generators. GU may recycle a released
//! generator address before the previous effect leaves its motion span.
use crate::{charge::Charge, port};
use alloc::{collections::BTreeMap, vec::Vec};
use core::sync::atomic::{AtomicU32, Ordering};
use mhgu_sdk::{
    geometry::{Angle, world_offset},
    monster::context::MonsterContext,
    particle::{self, Anchor},
    sync::Shared,
};

static UNITS: Shared<BTreeMap<u32, u32>> = Shared::new(BTreeMap::new());
static NEXT: AtomicU32 = AtomicU32::new(1);
extern "C" fn released(unit: u32) {
    UNITS.with(|map| map.remove(&unit));
}

#[derive(Default)]
pub struct Effect(Vec<(u32, u32)>);

impl Effect {
    pub fn new(ctx: &MonsterContext<'_>, route: usize, anchor: Anchor) -> Self {
        let mut effect = Self::default();
        if ctx.in_active_area() && particle::observe_release(released) {
            unsafe {
                port::EFFECTS.emit_tracked(route, anchor, |unit| {
                    let id = NEXT.fetch_add(1, Ordering::Relaxed);
                    UNITS.with(|map| map.insert(unit, id));
                    effect.0.push((unit, id));
                });
            }
        }
        effect
    }

    pub fn live(&self) -> bool {
        UNITS.with(|map| self.0.iter().any(|(unit, id)| map.get(unit) == Some(id)))
    }
    pub fn follow(&self, position: [f32; 3]) {
        for &(unit, id) in &self.0 {
            if UNITS.with(|map| map.get(&unit) == Some(&id)) {
                unsafe { particle::move_world_unit(unit, position) };
            }
        }
    }
}
impl Drop for Effect {
    fn drop(&mut self) {
        for &(unit, id) in &self.0 {
            let owned =
                UNITS.with(|map| map.get(&unit) == Some(&id) && map.remove(&unit).is_some());
            if owned {
                unsafe { particle::stop_unit(unit) };
            }
        }
    }
}

/// 846598 registers an independent controller (322F18), not a motion event.
/// The same unit remains attached across attacks until the selected layer changes.
#[derive(Default)]
pub struct BackBugs(Option<(usize, Effect)>);

impl BackBugs {
    pub fn update(&mut self, ctx: &MonsterContext<'_>, charge: Charge) {
        let id = ctx.current_action();
        if !ctx.in_active_area() || matches!((id.group, id.slot), (11 | 14, _) | (12, 255)) {
            self.0 = None;
            return;
        }
        let route = if ctx.is_native_enraged() {
            // 954E48: the separate rage effect uses bank 58 slot 17.
            port::FX_EM049_011
        } else if charge.active {
            port::FX_BACK_FULL
        } else {
            match charge.query(1) {
                1 => port::FX_BACK_LOW,
                2 => port::FX_BACK_MID,
                3 => port::FX_BACK_FULL,
                _ => {
                    self.0 = None;
                    return;
                }
            }
        };
        if self
            .0
            .as_ref()
            .is_some_and(|(current, fx)| *current == route && fx.live())
        {
            return;
        }
        self.0 = None;
        if let Some(parent) = ctx.character().particle_parent() {
            let anchor = Anchor::JointPose {
                parent,
                joint: 2,
                offset: None,
            };
            self.0 = Some((route, Effect::new(ctx, route, anchor)));
        }
    }
}

/// Probe the actual contact XZ. The root's last floor can be on the other
/// side of a ledge, and GU's visual transform can still be airborne.
pub fn on_floor(ctx: &MonsterContext<'_>, mut position: [f32; 3]) -> Option<[f32; 3]> {
    if !position.iter().all(|v| v.is_finite()) {
        return None;
    }
    let y = ctx.character().floor_at(position)?;
    position[1] = y;
    (y.is_finite() && y > -100_000.).then_some(position)
}

pub fn paw(ctx: &MonsterContext<'_>, joint: u16, charged: bool) {
    if !ctx.in_active_area() {
        return;
    }
    let Some(point) = ctx.character().joint_position(joint) else {
        return;
    };
    let Some(hit) = on_floor(ctx, point) else {
        return;
    };
    if !(-100.0..=300.0).contains(&(point[1] - hit[1])) {
        return;
    }
    let route = if charged {
        crate::audio::BANK.play_monster_cue_at(ctx, 205, hit);
        port::FX_CHARGED_PAW
    } else {
        port::FX_PAW
    };
    unsafe { port::EFFECTS.emit(route, Anchor::World(hit, ctx.yaw())) };
}

// 856F0C: bank 58 slots 11 and 14, attached to joints 2 and 1.
pub fn discharge(ctx: &MonsterContext<'_>, death: bool) {
    if !ctx.in_active_area() {
        return;
    }
    let Some(parent) = ctx.character().particle_parent() else {
        return;
    };
    let (route, joint) = if death {
        (port::FX_EM049_005, 1)
    } else {
        (port::FX_EM049_002, 2)
    };
    unsafe {
        port::EFFECTS.emit(
            route,
            Anchor::Joint {
                parent,
                joint,
                offset: None,
            },
        )
    };
}

// 391B50 -> C4838C. Bit 1 projects onto the ground, bit 2 rotates
// the offset with the actor even at a named joint. The second root dust
// burst (key 19) must land beside the first even on sloping terrain.
fn anchor(ctx: &MonsterContext<'_>, span: &port::MefSpan, parent: Option<u32>) -> Option<Anchor> {
    let flags = port::MEF_FLAGS[usize::from(span.route)];
    let ground = flags & 2 != 0 || (span.bone < 0 && matches!(span.clip, 521 | 525));
    let joint = u8::try_from(span.bone)
        .ok()
        .filter(|&j| port::logical_to_physical(j).is_some());
    if !ground
        && span.follow
        && joint.is_some()
        && let Some(parent) = parent
    {
        return Some(Anchor::Joint {
            parent,
            joint: span.bone,
            offset: Some(span.offset),
        });
    }

    let yaw = ctx.yaw();
    let angle = Angle::from_units(yaw);
    let matrix = joint.and_then(|j| ctx.character().joint_transform(j.into()));
    let mut position = match matrix {
        Some(m) if flags & 4 == 0 => particle::transform_offset(&m, span.offset),
        Some(m) => world_offset([m[12], m[13], m[14]], angle, span.offset),
        None if ground => world_offset(ctx.simulation_position(), angle, span.offset),
        None => ctx.world_offset(span.offset),
    };
    if ground {
        position = on_floor(ctx, position)?;
    }
    let [x, y, z] = span.angles;
    Some(Anchor::RotatedWorld(position, [x, y.wrapping_add(yaw), z]))
}

// 391A18 checks the motion effect gate in the actor mask at +3240.
// Gate 0 is unconditional. The charge-up and the lightning shower share
// clips 20/24 but open different generators (846BAC, 846D58, 84DD44).
fn gate_open(ctx: &MonsterContext<'_>, clip: u16, gate: u8, charged: bool) -> bool {
    let id = ctx.current_action();
    match gate {
        0 => true,
        1 => charged,
        2 => matches!((id.group, id.slot), (1, 3 | 20) | (2, 38..=42)),
        3 => id.group == 1,
        4 => id.group == 7,
        5 => id.group == 1 && matches!(id.slot, 9 | 37..=39 | 42 | 43),
        6 => !charged,
        7 => charged,
        9 => {
            matches!(clip, 570 | 571)
                || matches!(id.slot, 215 | 216)
                || (crate::g_rank()
                    && matches!(id.slot, 160 | 164 | 168 | 172)
                    && ctx.action_seed() % 100 >= 50)
        }
        _ => false,
    }
}

#[derive(Default)]
pub struct Motion {
    active: Vec<(u16, Effect)>,
    visible: bool,
}
impl Motion {
    pub fn clear(&mut self) {
        self.active.clear();
        self.visible = false;
    }
    pub fn tick(
        &mut self,
        ctx: &MonsterContext<'_>,
        clip: u16,
        previous: f32,
        now: f32,
        charged: bool,
    ) {
        if !ctx.in_active_area() {
            self.clear();
            return;
        }
        self.active
            .retain(|(end, fx)| now < f32::from(*end) && fx.live());
        let parent = ctx.character().particle_parent();
        for span in port::MEF_SPANS.iter().filter(|span| span.clip == clip) {
            if !gate_open(ctx, clip, span.gate, charged) {
                continue;
            }
            let start = f32::from(span.start);
            let end = f32::from(span.end);
            if start > now
                || (start <= previous && (self.visible || span.mode == 0))
                || (now >= end && (span.mode != 0 || !self.visible))
            {
                continue;
            }
            let Some(anchor) = anchor(ctx, span, parent) else {
                continue;
            };
            let effect = Effect::new(ctx, span.route.into(), anchor);
            if effect.live() {
                self.active
                    .push((if span.mode == 0 { u16::MAX } else { span.end }, effect));
            }
        }
        self.visible = true;
    }
}
