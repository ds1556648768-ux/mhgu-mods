//! Optional explicit support intervals in the 60 Hz GU timeline.
use crate::{
    Error, Hunter,
    Joint::{self, *},
    Result,
    hunter::Pose,
    retarget::swing,
};
use glam::{DVec3, Vec3};
use serde::Deserialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Foot {
    Left,
    Right,
}

impl Foot {
    fn chain(self) -> [Joint; 3] {
        match self {
            Foot::Left => [LeftThigh, LeftCalf, LeftFoot],
            Foot::Right => [RightThigh, RightCalf, RightFoot],
        }
    }
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plant {
    pub foot: Foot,
    pub start: usize,
    pub end: usize,
    /// Number of extra samples to ease into and out of the contact.
    pub blend: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct PlantReport {
    pub plant: Plant,
    pub anchor: Vec3,
    pub before: f32,
    pub decoded: f32,
}

impl Plant {
    fn points<'a>(self, hunter: &'a Hunter, poses: &'a [Pose]) -> impl Iterator<Item = Vec3> + 'a {
        let ankle = self.foot.chain()[2];
        poses[self.start..=self.end]
            .iter()
            .map(move |pose| pose.root + hunter.positions(pose)[ankle])
    }

    fn error(self, hunter: &Hunter, poses: &[Pose], anchor: Vec3) -> f32 {
        self.points(hunter, poses)
            .map(|p| p.distance(anchor))
            .fold(0., f32::max)
    }
}

impl PlantReport {
    pub(crate) fn measured(&self, hunter: &Hunter, poses: &[Pose]) -> Self {
        Self {
            decoded: self.plant.error(hunter, poses, self.anchor),
            ..*self
        }
    }
}

pub(crate) fn apply(
    hunter: &Hunter,
    poses: &mut [Pose],
    requests: &[Plant],
) -> Result<Vec<PlantReport>> {
    let mut plants = requests.to_vec();
    plants.sort_by_key(|p| (p.foot, p.start));
    let mut reports = Vec::new();
    let mut last = None;
    for plant in plants {
        let Plant {
            foot,
            start,
            end,
            blend,
        } = plant;
        if start >= end || end >= poses.len() || blend > poses.len() {
            return Err(Error::Setting("invalid foot plant interval or blend"));
        }
        let first = start.saturating_sub(blend);
        let final_frame = (end + blend).min(poses.len() - 1);
        if last.is_some_and(|(side, until)| side == foot && first <= until) {
            return Err(Error::Setting(
                "overlapping plant or blend intervals on one foot",
            ));
        }
        last = Some((foot, final_frame));
        let sum: DVec3 = plant.points(hunter, poses).map(|p| p.as_dvec3()).sum();
        let anchor = (sum / (end - start + 1) as f64).as_vec3();
        let before = plant.error(hunter, poses, anchor);
        reports.push(PlantReport {
            plant,
            anchor,
            before,
            decoded: 0.,
        });
        for (offset, pose) in poses[first..=final_frame].iter_mut().enumerate() {
            let i = first + offset;
            let distance = i.abs_diff(i.clamp(start, end));
            let t = 1. - distance as f32 / (blend + 1) as f32;
            let weight = t * t * (3. - 2. * t);
            solve(hunter, pose, foot, anchor - pose.root, weight)?;
            if !pose.local.0.iter().all(|q| q.is_normalized()) {
                return Err(Error::Pose(i));
            }
        }
    }
    Ok(reports)
}

/// Two rigid segments. Keep the original knee bend plane and foot orientation.
/// An unreachable anchor leaves a measurable residual instead of stretching a leg.
fn solve(hunter: &Hunter, pose: &mut Pose, foot: Foot, anchor: Vec3, weight: f32) -> Result<()> {
    let [thigh, calf, ankle] = foot.chain();
    let p = hunter.positions(pose);
    let hip = p[thigh];
    let target = p[ankle].lerp(anchor, weight) - hip;
    let upper = pose.local[Pelvis] * pose.local[thigh];
    let lower = upper * pose.local[calf];
    let axis = target
        .try_normalize()
        .ok_or(Error::Setting("foot anchor coincides with hip"))?;
    let a = hunter.offset(calf).length();
    let b = hunter.offset(ankle).length();
    let distance = target.length().clamp((a - b).abs(), a + b);
    let along = (a * a - b * b + distance * distance) / (2. * distance);
    let radius = (a * a - along * along).max(0.).sqrt();
    let old_axis = (p[ankle] - hip).normalize_or(axis);
    let bend = (p[calf] - hip).reject_from_normalized(old_axis);
    let pole = if bend.length_squared() > a * a * 1e-8 {
        bend
    } else {
        upper * Vec3::Z
    };
    let perpendicular = pole
        .reject_from_normalized(axis)
        .try_normalize()
        .unwrap_or_else(|| axis.any_orthonormal_vector());
    let knee = axis * along + perpendicular * radius;
    let new_upper = swing(thigh, p[calf] - hip, knee)? * upper;
    let new_lower = swing(calf, p[ankle] - p[calf], axis * distance - knee)? * lower;
    pose.local[thigh] = (pose.local[Pelvis].conjugate() * new_upper).normalize();
    pose.local[calf] = (new_upper.conjugate() * new_lower).normalize();
    pose.local[ankle] = (new_lower.conjugate() * lower * pose.local[ankle]).normalize();
    Ok(())
}
