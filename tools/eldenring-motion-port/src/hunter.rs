use crate::{Error, Result};
use glam::{Mat4, Quat, Vec3};
use mhgu_resource::model::skeleton::Skeleton;
use serde::Deserialize;
use std::ops::{Index, IndexMut};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Joint {
    Pelvis,
    Waist,
    Chest,
    Neck,
    Head,
    LeftClavicle,
    LeftUpperArm,
    LeftForearm,
    LeftHand,
    RightClavicle,
    RightUpperArm,
    RightForearm,
    RightHand,
    LeftThigh,
    LeftCalf,
    LeftFoot,
    RightThigh,
    RightCalf,
    RightFoot,
}

use Joint::*;

impl Joint {
    pub const ALL: [Self; 19] = [
        Pelvis,
        Waist,
        Chest,
        Neck,
        Head,
        LeftClavicle,
        LeftUpperArm,
        LeftForearm,
        LeftHand,
        RightClavicle,
        RightUpperArm,
        RightForearm,
        RightHand,
        LeftThigh,
        LeftCalf,
        LeftFoot,
        RightThigh,
        RightCalf,
        RightFoot,
    ];

    /// The hunter's logical IDs skip 13. MOD rows have an unrelated order.
    pub fn id(self) -> u8 {
        let index = self as u8;
        index + u8::from(index >= 13)
    }

    pub fn parent(self) -> Option<Self> {
        Some(match self {
            Pelvis => return None,
            Waist | LeftThigh | RightThigh => Pelvis,
            Chest => Waist,
            Neck | LeftClavicle | RightClavicle => Chest,
            Head => Neck,
            LeftUpperArm => LeftClavicle,
            LeftForearm => LeftUpperArm,
            LeftHand => LeftForearm,
            RightUpperArm => RightClavicle,
            RightForearm => RightUpperArm,
            RightHand => RightForearm,
            LeftCalf => LeftThigh,
            LeftFoot => LeftCalf,
            RightCalf => RightThigh,
            RightFoot => RightCalf,
        })
    }

    pub fn source_name(self) -> &'static str {
        match self {
            Pelvis => "Pelvis",
            Waist => "Spine",
            Chest => "Spine2",
            Neck => "Neck",
            Head => "Head",
            LeftClavicle => "L_Clavicle",
            LeftUpperArm => "L_UpperArm",
            LeftForearm => "L_Forearm",
            LeftHand => "L_Hand",
            RightClavicle => "R_Clavicle",
            RightUpperArm => "R_UpperArm",
            RightForearm => "R_Forearm",
            RightHand => "R_Hand",
            LeftThigh => "L_Thigh",
            LeftCalf => "L_Calf",
            LeftFoot => "L_Foot",
            RightThigh => "R_Thigh",
            RightCalf => "R_Calf",
            RightFoot => "R_Foot",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Joints<T>(pub [T; Joint::ALL.len()]);

impl<T> Index<Joint> for Joints<T> {
    type Output = T;
    fn index(&self, joint: Joint) -> &T {
        &self.0[joint as usize]
    }
}

impl<T> IndexMut<Joint> for Joints<T> {
    fn index_mut(&mut self, joint: Joint) -> &mut T {
        &mut self.0[joint as usize]
    }
}

/// Validated hunter skeleton in logical order. No armor-specific dimensions
/// are hardcoded. Offsets are parent-local, bind rotations are in model space.
#[derive(Debug)]
pub struct Hunter {
    pub(crate) offsets: Joints<Vec3>,
    pub(crate) bind: Joints<Quat>,
}

impl Hunter {
    pub fn from_mod(bytes: &[u8]) -> Result<Self> {
        let model = Skeleton::parse(bytes)?;
        let mut offsets = Joints([Vec3::ZERO; 19]);
        let mut bind = Joints([Quat::IDENTITY; 19]);
        for joint in Joint::ALL {
            let error = |reason| Error::Target { joint, reason };
            let index = model.remap[joint.id() as usize] as usize;
            let row = model
                .joints
                .get(index)
                .filter(|r| index != 255 && r.logical_id == joint.id())
                .ok_or_else(|| error("missing or inconsistent logical ID"))?;
            if model
                .joints
                .iter()
                .filter(|r| r.logical_id == joint.id())
                .count()
                != 1
            {
                return Err(error("duplicate logical ID"));
            }
            let parent = joint.parent();
            if row.parent != parent.map_or(255, |p| model.remap[p.id() as usize]) {
                return Err(error("unexpected parent"));
            }
            let local = Mat4::from_cols_array(&model.local[index]);
            let rotation = Quat::from_mat4(&local).normalize();
            let offset = local.w_axis.truncate();
            if !local.is_finite()
                || !rotation.is_normalized()
                || !local.abs_diff_eq(Mat4::from_rotation_translation(rotation, offset), 1e-4)
            {
                return Err(error("expected a rigid bind matrix"));
            }
            if !matches!(joint, Pelvis | Waist) && offset.length_squared() < 1e-8 {
                return Err(error("zero-length bone"));
            }
            offsets[joint] = offset;
            bind[joint] = (parent.map_or(Quat::IDENTITY, |p| bind[p]) * rotation).normalize();
        }
        Ok(Self { offsets, bind })
    }

    pub fn offset(&self, joint: Joint) -> Vec3 {
        self.offsets[joint]
    }

    pub(crate) fn positions(&self, pose: &Pose) -> Joints<Vec3> {
        self.transforms(pose).0
    }

    /// Actor space, before the separately applied root motion.
    pub(crate) fn transforms(&self, pose: &Pose) -> (Joints<Vec3>, Joints<Quat>) {
        let mut positions = Joints([pose.pelvis; 19]);
        let mut world = pose.local;
        for joint in Joint::ALL {
            if let Some(parent) = joint.parent() {
                positions[joint] = positions[parent] + world[parent] * self.offsets[joint];
                world[joint] = (world[parent] * pose.local[joint]).normalize();
            }
        }
        (positions, world)
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Pose {
    pub root: Vec3,
    pub pelvis: Vec3,
    pub local: Joints<Quat>,
}
