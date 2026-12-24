use crate::{
    Hunter,
    Joint::{self, *},
    hunter::{Joints, Pose},
};
use glam::{Quat, Vec3};

/// Rigid geometry in each hunter wrist's local coordinates, including the
/// grip, rotation and scale used for rendering. Only grounded clips opt in.
pub struct HandClearance {
    pub right: Vec<Vec3>,
    pub left: Vec<Vec3>,
    pub wrist_height: f32,
    pub head_radius: f32,
}

// Shortest pitch about the pivot that brings the point up to the plane.
fn lift(pivot: Vec3, point: Vec3, height: f32) -> Vec3 {
    if point.y >= height {
        return Vec3::ZERO;
    }
    let arm = point - pivot;
    let axis = arm.cross(Vec3::Y);
    let target = ((height - pivot.y) / arm.length()).clamp(-1., 1.).asin();
    axis.normalize_or_zero() * (target - arm.y.atan2(axis.length()))
}

// Shortest rotation around the pivot that clears a sphere. The target
// angle follows from the cosine rule.
fn deflect(pivot: Vec3, point: Vec3, head: Vec3, radius: f32) -> Vec3 {
    if point.distance_squared(head) >= radius * radius {
        return Vec3::ZERO;
    }
    let a = head - pivot;
    let b = point - pivot;
    let axis = a.cross(b);
    let Some(direction) = axis.try_normalize() else {
        return Vec3::ZERO;
    };
    let cosine = (a.length_squared() + b.length_squared() - radius * radius)
        / (2. * a.length() * b.length());
    let angle = cosine.clamp(-1., 1.).acos() - axis.length().atan2(a.dot(b));
    direction * angle
}

// Smooth rotation vectors across impact, including the approach and release.
fn smooth(turns: &[Vec3], i: usize, radius: usize) -> Vec3 {
    let mut sum = Vec3::ZERO;
    for k in 0..=2 * radius {
        let frame = (i + k).saturating_sub(radius).min(turns.len() - 1);
        sum += turns[frame] * (radius + 1 - k.abs_diff(radius)) as f32;
    }
    sum / (radius + 1).pow(2) as f32
}

fn rotate(pose: &mut Pose, joint: Joint, world: &Joints<Quat>, turn: Quat) {
    let parent = world[joint.parent().unwrap()];
    let local = &mut pose.local[joint];
    *local = (parent.conjugate() * turn * parent * *local).normalize();
}

fn adjust(
    hunter: &Hunter,
    poses: &mut [Pose],
    joint: Joint,
    preserve: &[Joint],
    radius: usize,
    correction: impl Fn(&Joints<Vec3>, &Joints<Quat>) -> Vec3,
) {
    let turns: Vec<_> = poses
        .iter()
        .map(|pose| {
            let (p, q) = hunter.transforms(pose);
            correction(&p, &q)
        })
        .collect();
    for (i, pose) in poses.iter_mut().enumerate() {
        let delta = smooth(&turns, i, radius);
        if delta == Vec3::ZERO {
            continue;
        }
        let (_, world) = hunter.transforms(pose);
        let turn = Quat::from_scaled_axis(delta);
        rotate(pose, joint, &world, turn);
        // Counter-rotate at the wrist to keep the original swing direction.
        for &child in preserve {
            rotate(pose, child, &world, turn.conjugate());
        }
    }
}

impl HandClearance {
    pub fn apply(&self, hunter: &Hunter, poses: &mut [Pose]) {
        adjust(hunter, poses, Waist, &[RightHand, LeftHand], 2, |p, _| {
            let low = if p[LeftHand].y < p[RightHand].y {
                LeftHand
            } else {
                RightHand
            };
            lift(p[Waist], p[low], self.wrist_height)
        });

        for (arm, elbow, hand, points) in [
            (RightUpperArm, RightForearm, RightHand, &self.right),
            (LeftUpperArm, LeftForearm, LeftHand, &self.left),
        ] {
            if points.is_empty() {
                continue;
            }
            // Contact can move from the blade to the guard or pommel.
            // Alternate constraints, narrowing the smoothing window at impact.
            for radius in [3, 2, 1, 1, 1] {
                if self.head_radius > 0. {
                    adjust(hunter, poses, elbow, &[hand], radius, |p, q| {
                        let head = q[hand].conjugate() * (p[Head] - p[hand]);
                        let near = points.iter().fold(points[0], |near, &v| {
                            if head.distance_squared(v) < head.distance_squared(near) {
                                v
                            } else {
                                near
                            }
                        });
                        // With the wrist orientation fixed, the vertex follows
                        // the same arc as the hand, translated by this offset.
                        let center = p[Head] - q[hand] * near;
                        deflect(p[elbow], p[hand], center, self.head_radius)
                    });
                }
                adjust(hunter, poses, arm, &[], radius, |p, q| {
                    let up = q[hand].conjugate() * Vec3::Y;
                    let low = points.iter().fold(points[0], |low, &v| {
                        if up.dot(v) < up.dot(low) { v } else { low }
                    });
                    lift(p[arm], p[hand] + q[hand] * low, 0.)
                });
            }
        }
    }
}
