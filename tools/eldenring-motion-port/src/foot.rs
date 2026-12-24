//! Optional explicit support intervals in the 60 Hz GU timeline.
use crate::{
    Error, Hunter,
    Joint::{self, *},
    Result,
    hunter::Pose,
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
    fn ankle(self) -> Joint {
        match self {
            Foot::Left => LeftFoot,
            Foot::Right => RightFoot,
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
        let ankle = self.foot.ankle();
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
            let ankle = foot.ankle();
            let (position, rotation) = hunter.transforms(pose);
            let target = position[ankle].lerp(anchor - pose.root, weight);
            hunter.place_limb(pose, ankle, target, rotation[ankle])?;
            if !pose.local.0.iter().all(|q| q.is_normalized()) {
                return Err(Error::Pose(i));
            }
        }
    }
    Ok(reports)
}
