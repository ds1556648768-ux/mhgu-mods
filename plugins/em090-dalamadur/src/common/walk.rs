//! MH4U 681E44 / 681C84. The walk strips are player support, separate
//! from terrain, camera bodies, projectile collision and monster push.
use core::sync::atomic::{AtomicBool, Ordering};
use mhgu_sdk::{
    hunter::{
        Hunter,
        ground::{self, Sample},
        interaction,
    },
    monster::context::MonsterContext,
    particle::transform_offset,
};

pub(super) type Strips = &'static [(u8, &'static [[f32; 3]])];
type Matrix = [f32; 16];
type Point = [f32; 3];
const JOINTS: [u8; 8] = [1, 2, 3, 4, 5, 140, 141, 142];
static ENABLED: AtomicBool = AtomicBool::new(false);

pub(crate) fn register() {
    static FLOOR: ground::Provider = ground::Provider { sample, resolved };
    ENABLED.store(interaction::register_ground(&FLOOR), Ordering::Release);
}
pub(super) fn enabled() -> bool {
    ENABLED.load(Ordering::Acquire)
}

#[derive(Clone, Copy)]
struct Rider {
    hunter: u32,
    joint: usize,
    pose: Matrix,
}

pub(super) struct Walk {
    owners: [u32; 2],
    order: [usize; 2],
    areas: [u8; 2],
    matrices: [Option<Matrix>; 8],
    riders: [Option<Rider>; 8],
    pending: Option<Rider>,
}

fn indices(side: usize) -> core::ops::Range<usize> {
    if side == 0 { 0..5 } else { 5..8 }
}

impl Walk {
    pub(super) const EMPTY: Self = Self {
        owners: [0; 2],
        order: [0, 1],
        areas: [255; 2],
        matrices: [None; 8],
        riders: [None; 8],
        pending: None,
    };

    pub(super) fn clear(&mut self, side: usize) {
        self.owners[side] = 0;
        self.areas[side] = 255;
        self.matrices[indices(side)].fill(None);
        for slot in self
            .riders
            .iter_mut()
            .chain(core::iter::once(&mut self.pending))
        {
            if slot.is_some_and(|r| indices(side).contains(&r.joint)) {
                *slot = None;
            }
        }
    }

    fn detach(&mut self, actor: u32) -> Option<Rider> {
        self.riders
            .iter_mut()
            .find(|s| s.is_some_and(|r| r.hunter == actor))?
            .take()
    }
}

pub(super) fn update(ctx: &MonsterContext<'_>, side: usize, enabled: bool, head: bool) {
    let pair = crate::pair(ctx);
    let actor = ctx.actor_address();
    let area = ctx.character().area();
    let slot = ctx.roster_slot().unwrap_or(side);
    let mut poses = [None; 5];
    for (pose, i) in poses.iter_mut().zip(indices(side)) {
        let joint = JOINTS[i];
        if enabled && (joint != 5 || head) {
            *pose = ctx
                .character()
                .joint_transform(joint.into())
                .filter(|m| m.iter().all(|f| f.is_finite()) && m[15] != 0.);
        }
    }
    pair.walk.with(|w| {
        if w.owners[side] != actor || w.areas[side] != area {
            w.clear(side);
            w.owners[side] = actor;
            w.areas[side] = area;
        }
        w.order[side] = slot;
        let dst = &mut w.matrices[indices(side)];
        dst.copy_from_slice(&poses[..dst.len()]);
    });
}

fn sub(a: Point, b: Point) -> Point {
    core::array::from_fn(|i| a[i] - b[i])
}
fn dot(a: Point, b: Point) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: Point, b: Point) -> Point {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

// 683E98 -> 930894. Invert the previous basis, including scale, then
// transform by the current joint. Do not turn the hunter with the joint.
fn carry(old: &Matrix, new: &Matrix, p: Point) -> Option<Point> {
    if old == new {
        return Some(p);
    }
    let column = |i: usize| [old[i], old[i + 1], old[i + 2]];
    let (x, y, z) = (column(0), column(4), column(8));
    let scale = dot(x, cross(y, z));
    if !scale.is_finite() || scale.abs() < 1e-7 {
        return None;
    }
    let delta = sub(p, column(12));
    let local = [cross(y, z), cross(z, x), cross(x, y)].map(|axis| dot(delta, axis) / scale);
    let next = transform_offset(new, local);
    next.iter().all(|v| v.is_finite()).then_some(next)
}

// 5A4680 first tests in XZ and accepts either winding. The height
// window is inclusive and the normal is always returned facing up.
fn intersect(p: Point, a: Point, b: Point, c: Point, lo: f32, hi: f32) -> Option<(f32, Point)> {
    let ab = sub(b, a);
    let ac = sub(c, a);
    let ap = sub(p, a);
    let n = cross(ab, ac);
    if n[1].abs() < 0.001 {
        return None;
    }
    let u = cross(ap, ac)[1] / n[1];
    let v = cross(ab, ap)[1] / n[1];
    if u < 0. || v < 0. || u + v > 1. {
        return None;
    }
    let y = a[1] + u * ab[1] + v * ac[1];
    if !(lo..=hi).contains(&y) {
        return None;
    }
    let length = libm::sqrtf(dot(n, n)).copysign(n[1]);
    Some((y, n.map(|x| x / length)))
}

impl Walk {
    fn probe(
        &mut self,
        pair: &super::Pair,
        hunter: &Hunter<'_>,
        local: bool,
        air: bool,
        out: &mut Sample,
    ) -> bool {
        let actor = hunter.actor_address();
        let area = hunter.area();
        let previous = self.detach(actor);
        if !self.areas.contains(&area) || area == 255 {
            return false;
        }
        let pos = hunter.character().position();
        if !pos.iter().all(|v| v.is_finite()) {
            return false;
        }
        let riding =
            previous.filter(|prev| !air && self.areas[usize::from(prev.joint >= 5)] == area);
        let mut p = pos;
        // 6821C8: start at y+50*g, then cast *down* 50*g plus the
        // applicable step. GU scene time is in 60 Hz units.
        let elapsed = hunter.character().scene_frames() * 0.5;
        let step = if riding.is_none() || elapsed < 1. {
            30.
        } else if local {
            60.
        } else if pair.is_shah() {
            120.
        } else {
            300.
        };
        // 94CD6C -> 685C94 registers up to two halves in roster order.
        let first = usize::from(self.order[1] < self.order[0]);
        for side in [first, 1 - first] {
            if self.areas[side] != area {
                continue;
            }
            if let Some(r) = riding
                && indices(side).contains(&r.joint)
                && let Some(pose) = self.matrices[r.joint]
            {
                p = carry(&r.pose, &pose, pos).unwrap_or(pos);
            }
            let high = p[1] + 50. * elapsed.max(1.);
            let low = p[1] - step;
            let mut best = None;
            for &(bone, vertices) in pair.assets.surfaces.strips[side] {
                let Some(joint) = JOINTS.iter().position(|&j| j == bone) else {
                    continue;
                };
                let Some(pose) = self.matrices[joint] else {
                    continue;
                };
                let mut points = vertices
                    .iter()
                    .take(16)
                    .map(|&v| transform_offset(&pose, v));
                let (Some(mut a), Some(mut b)) = (points.next(), points.next()) else {
                    continue;
                };
                for c in points {
                    if let Some((y, normal)) = intersect(p, a, b, c, low, high)
                        && best.is_none_or(|(old, _, _)| y > old)
                    {
                        best = Some((y, normal, joint));
                    }
                    a = b;
                    b = c;
                }
            }
            // 682290 stops at the first half with a supporting triangle.
            if let Some((height, normal, joint)) = best {
                *out = Sample {
                    displacement: sub(p, pos),
                    height,
                    normal,
                    contact: true,
                    follow: !air,
                };
                // An airborne hunter still above the strip can land on it
                // through GU, but does not follow it until contact.
                if !air {
                    self.pending = Some(Rider {
                        hunter: actor,
                        joint,
                        pose: self.matrices[joint].unwrap(),
                    });
                }
                return true;
            }
        }
        if previous.is_some() {
            // Refresh GU's real floor on the first dismounted frame, even
            // after a motion transition with no change in player position.
            out.displacement = sub(p, pos);
            return true;
        }
        false
    }
}

extern "C" fn sample(hunter: &Hunter<'_>, air: bool, out: &mut Sample) -> bool {
    for pair in [&crate::dalamadur::PAIR, &crate::shah::PAIR] {
        if !pair.walk.with(|w| {
            w.areas.contains(&hunter.area())
                || w.riders
                    .iter()
                    .flatten()
                    .any(|r| r.hunter == hunter.actor_address())
        }) {
            continue;
        }
        let local =
            unsafe { Hunter::local() }.is_some_and(|p| p.actor_address() == hunter.actor_address());
        if pair
            .walk
            .with(|w| w.probe(pair, hunter, local, air || hunter.airborne(), out))
        {
            return true;
        }
    }
    false
}

extern "C" fn resolved(hunter: &Hunter<'_>, accepted: bool) {
    for pair in [&crate::dalamadur::PAIR, &crate::shah::PAIR] {
        pair.walk.with(|w| {
            if let Some(rider) = w.pending.take()
                && rider.hunter == hunter.actor_address()
                && accepted
                && let Some(slot) = w.riders.iter_mut().find(|r| r.is_none())
            {
                *slot = Some(rider);
            }
        });
    }
}
