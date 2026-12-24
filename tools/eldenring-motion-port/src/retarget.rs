use crate::{
    Error, Hunter, Joint, Plant, Result, Timing,
    hunter::{Joints, Pose},
    source::Source,
};
use Joint::*;
use eldenring_resource::hkx::{
    animation::{Binding, Skeleton},
    sample::{Frame, RootMotion, Sampler},
};
use glam::{DQuat, EulerRot, Quat, Vec3};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Profile {
    pub bones: BTreeMap<Joint, String>,
    /// Post-rotations in GU joint-local axes.
    pub rotation_degrees: BTreeMap<Joint, [f32; 3]>,
    pub ankle_height: f32,
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            bones: BTreeMap::new(),
            rotation_degrees: BTreeMap::new(),
            ankle_height: 10.3,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Clip {
    pub hkx: String,
    pub item: Option<u64>,
    pub slot: u8,
    pub loop_frame: Option<u32>,
    #[serde(default = "one")]
    pub root_scale: f32,
    #[serde(default = "enabled")]
    pub yaw: bool,
    #[serde(default = "enabled")]
    pub ground: bool,
    #[serde(default)]
    pub height_offset: f32,
    #[serde(default)]
    pub plants: Vec<Plant>,
}

fn one() -> f32 {
    1.
}
fn enabled() -> bool {
    true
}

// The humanoid's anatomical left is +X in both rigs. Forward movement is
// -Z in the source and +Z in GU. A reflection changes quaternion handedness.
pub(crate) fn vector(v: Vec3) -> Vec3 {
    Vec3::new(v.x, v.y, -v.z)
}

pub(crate) fn rotation(q: Quat) -> Quat {
    Quat::from_xyzw(-q.x, -q.y, q.z, q.w)
}

/// Mapped child defining the bone axis. The pelvis branches, and the head,
/// hands and feet have no corresponding distal joint on the hunter.
fn aim(joint: Joint) -> Option<Joint> {
    Some(match joint {
        Waist => Chest,
        Chest => Neck,
        Neck => Head,
        LeftClavicle => LeftUpperArm,
        LeftUpperArm => LeftForearm,
        LeftForearm => LeftHand,
        RightClavicle => RightUpperArm,
        RightUpperArm => RightForearm,
        RightForearm => RightHand,
        LeftThigh => LeftCalf,
        LeftCalf => LeftFoot,
        RightThigh => RightCalf,
        RightCalf => RightFoot,
        _ => return None,
    })
}

pub(crate) fn swing(joint: Joint, from: Vec3, to: Vec3) -> Result<Quat> {
    let error = || Error::Mapping {
        joint,
        reason: "undefined bone direction",
    };
    // Sub-degree contact corrections can round to an identity arc in f32.
    Ok(DQuat::from_rotation_arc(
        from.as_dvec3().try_normalize().ok_or_else(error)?,
        to.as_dvec3().try_normalize().ok_or_else(error)?,
    )
    .as_quat())
}

pub(crate) fn leg_scale(hunter: &Hunter, reference: &Joints<Vec3>) -> Result<f32> {
    let mut source = 0.;
    let mut target = 0.;
    for (parent, joint) in [
        (LeftThigh, LeftCalf),
        (LeftCalf, LeftFoot),
        (RightThigh, RightCalf),
        (RightCalf, RightFoot),
    ] {
        source += reference[joint].distance(reference[parent]);
        target += hunter.offset(joint).length();
    }
    let scale = target / source;
    if !scale.is_finite() || scale <= 0. {
        return Err(Error::Setting("invalid leg length ratio"));
    }
    Ok(scale)
}

pub(crate) fn alignment(hunter: &Hunter, reference: &Joints<Vec3>) -> Result<Joints<Quat>> {
    let mut align = Joints([Quat::IDENTITY; 19]);
    for joint in Joint::ALL {
        // Preserve the reference twist while accommodating bent knees and
        // arms that are not horizontal in the source reference pose.
        align[joint] = if let Some(child) = aim(joint) {
            swing(
                joint,
                hunter.bind[joint] * hunter.offset(child),
                vector(reference[child] - reference[joint]),
            )?
        } else {
            match joint {
                LeftHand => align[LeftForearm],
                RightHand => align[RightForearm],
                _ => Quat::IDENTITY,
            }
        };
    }
    Ok(align)
}

pub struct Retargeter<'a> {
    pub(crate) hunter: &'a Hunter,
    source: Source<'a>,
    basis: Joints<Quat>,
    adjustments: Joints<Quat>,
    held: Joints<Option<(usize, Quat)>>,
    scale: f32,
    ankle_height: f32,
}

impl<'a> Retargeter<'a> {
    pub fn new(skeleton: &'a Skeleton<'a>, hunter: &'a Hunter, profile: &Profile) -> Result<Self> {
        let source = Source::new(skeleton, profile)?;
        let reference = source.reference()?;
        let positions = Joints(reference.0.map(|p| p.translation));
        let scale = leg_scale(hunter, &positions)?;
        let mut basis = Joints([Quat::IDENTITY; 19]);
        let mut adjustments = Joints([Quat::IDENTITY; 19]);
        let align = alignment(hunter, &positions)?;
        if !profile.ankle_height.is_finite() {
            return Err(Error::Setting("non-finite ankle height"));
        }
        for joint in Joint::ALL {
            basis[joint] =
                rotation(reference[joint].rotation).conjugate() * align[joint] * hunter.bind[joint];
            if let Some(angles) = profile.rotation_degrees.get(&joint) {
                let [x, y, z] = angles.map(f32::to_radians);
                if !angles.iter().all(|v| v.is_finite()) {
                    return Err(Error::Mapping {
                        joint,
                        reason: "non-finite adjustment",
                    });
                }
                adjustments[joint] = Quat::from_euler(EulerRot::XYZ, x, y, z);
            }
        }
        Ok(Self {
            source,
            hunter,
            basis,
            adjustments,
            held: Joints([None; 19]),
            scale,
            ankle_height: profile.ankle_height,
        })
    }

    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// Convert a rigid socket sampled in the source hand's local axes.
    /// The mesh must use the socket's own pivot and the same unit scale.
    pub fn hand_socket(
        &self,
        hand: Joint,
        offset: Vec3,
        orientation: Quat,
    ) -> Result<(Vec3, Quat)> {
        if !matches!(hand, LeftHand | RightHand) {
            return Err(Error::Setting("expected a hand joint"));
        }
        let inverse = (self.basis[hand] * self.adjustments[hand]).conjugate();
        Ok((
            inverse * vector(offset) * self.scale,
            (inverse * rotation(orientation)).normalize(),
        ))
    }

    /// A rigid GU part shares its wrist with blade contacts. Keep the drawn
    /// grip in the socket and fold the child bone's changing rotation into
    /// the wrist track. The other joints keep their ordinary mapping.
    pub fn bind_hand_socket(
        &mut self,
        hand: Joint,
        child: &str,
        drawn: &Frame,
    ) -> Result<(Vec3, Quat)> {
        let index = self.source.child(hand, child)?;
        let rest = drawn.transforms.get(index).ok_or(Error::Hierarchy(index))?;
        let socket = self.hand_socket(hand, rest.translation, rest.rotation)?;
        self.held[hand] = Some((index, rest.rotation.conjugate()));
        Ok(socket)
    }

    pub(crate) fn bake(
        &self,
        sampler: &Sampler,
        binding: &Binding<'_>,
        clip: &Clip,
        timing: &Timing,
        remaining: usize,
    ) -> Result<Vec<Pose>> {
        if !clip.root_scale.is_finite() || clip.root_scale < 0. || !clip.height_offset.is_finite() {
            return Err(Error::Setting("invalid root scale or height offset"));
        }
        let duration = timing.elapsed(f64::from(sampler.duration()));
        let intervals = if duration == 0. {
            0
        } else {
            (duration * 60.).round().max(1.) as usize
        };
        if intervals >= remaining {
            return Err(Error::Setting("pose data exceeds 512 MiB per bank"));
        }
        if clip.loop_frame.is_some_and(|n| n as usize >= intervals) {
            return Err(Error::Setting("loop must start before the final GU sample"));
        }
        let bound = sampler.bind(self.source.skeleton, binding)?;
        let start = sampler.sample_root_motion(0.)?;
        let mut poses: Vec<Pose> = Vec::with_capacity(intervals + 1);
        let mut lowest = f32::INFINITY;
        for i in 0..=intervals {
            // Include both exact endpoints even for non-integral 60 Hz durations.
            let elapsed = duration * i as f64 / intervals.max(1) as f64;
            let time = timing.source(elapsed) as f32;
            let pose = self.pose(bound.sample(time)?, start, clip)?;
            let positions = self.hunter.positions(&pose);
            if !pose.root.is_finite()
                || !positions.0.iter().all(|p| p.is_finite())
                || !pose.local.0.iter().all(|q| q.is_normalized())
            {
                return Err(Error::Pose(i));
            }
            lowest = lowest
                .min(positions[LeftFoot].y)
                .min(positions[RightFoot].y);
            poses.push(pose);
        }
        // A single offset preserves jumps and vertical body movement. The
        // independent actor translation must never feed back into the pose.
        let lift = clip.height_offset
            + if clip.ground {
                self.ankle_height - lowest
            } else {
                0.
            };
        for (i, pose) in poses.iter_mut().enumerate() {
            pose.pelvis.y += lift;
            if !pose.pelvis.y.is_finite() {
                return Err(Error::Pose(i));
            }
        }
        Ok(poses)
    }

    fn pose(&self, frame: Frame, start: Option<RootMotion>, clip: &Clip) -> Result<Pose> {
        let hands = [LeftHand, RightHand].map(|hand| {
            self.held[hand].map(|(i, inverse)| (hand, frame.transforms[i].rotation * inverse))
        });
        let mut source = self.source.world(frame.transforms, Some(frame.time))?;
        for (hand, delta) in hands.into_iter().flatten() {
            source[hand].rotation *= delta;
        }
        let (root, yaw) = match (start, frame.root_motion) {
            (Some(a), Some(b)) => {
                let origin = a.rotation.conjugate();
                let delta = vector(origin * (b.translation - a.translation));
                let turn = if clip.yaw {
                    rotation(origin * b.rotation)
                } else {
                    Quat::IDENTITY
                };
                (delta * (self.scale * clip.root_scale), turn)
            }
            _ => (Vec3::ZERO, Quat::IDENTITY),
        };
        let mut world = Joints([Quat::IDENTITY; 19]);
        let mut local = Joints([Quat::IDENTITY; 19]);
        for joint in Joint::ALL {
            let mut q = (rotation(source[joint].rotation) * self.basis[joint]).normalize();
            if let Some(child) = aim(joint) {
                // Auxiliary bones between mapped joints can change the direction
                // independently of the proximal joint's own rotation.
                let delta = vector(source[child].translation - source[joint].translation);
                q = swing(joint, q * self.hunter.offset(child), delta)? * q;
            }
            // Apply actor yaw only at the root. Multiplying and cancelling it
            // at every joint adds rounding noise to otherwise constant tracks.
            world[joint] = q.normalize();
            let inverse_parent = joint.parent().map_or(yaw, |p| world[p].conjugate());
            local[joint] = (inverse_parent * world[joint] * self.adjustments[joint]).normalize();
        }
        // GU's pelvis pivot sits above the hip sockets. Matching the midpoint
        // of the two thighs also works when the body tilts or rolls over.
        let hips = (source[LeftThigh].translation + source[RightThigh].translation) * 0.5;
        let offset = (self.hunter.offset(LeftThigh) + self.hunter.offset(RightThigh)) * 0.5;
        let pelvis = yaw * vector(hips) * self.scale - local[Pelvis] * offset;
        Ok(Pose {
            root,
            pelvis,
            local,
        })
    }
}
