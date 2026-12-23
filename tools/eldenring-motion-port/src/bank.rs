//! Release each unquantized clip once its LMT samples have passed readback.
mod verify;

use crate::{Clip, Error, Joint, PlantReport, Result, Retargeter, foot, hunter::Pose};
use eldenring_resource::hkx::{animation::Binding, sample::Sampler};
use glam::{Vec3, Vec4};
use mhgu_resource::lmt::{Track, Usage, Writer};
use std::collections::BTreeMap;

#[derive(Debug, Default)]
pub struct Report {
    pub hkx: String,
    pub slot: u8,
    pub frames: u32,
    pub constants: usize,
    pub end_root: Vec3,
    pub lowest_ankle: f32,
    pub max_root_error: f32,
    pub max_pelvis_error: f32,
    pub max_degrees: f32,
    pub max_wrist_error: f32,
    pub max_ankle_error: f32,
    pub seam: Option<LoopReport>,
    pub plants: Vec<PlantReport>,
}

#[derive(Debug, Clone, Copy)]
pub struct LoopReport {
    pub restart: u32,
    pub max_position: f32,
    pub max_degrees: f32,
}

struct Motion {
    hkx: String,
    poses: Vec<Pose>,
    loop_frame: Option<u32>,
    plants: Vec<PlantReport>,
}

fn tracks(poses: &[Pose]) -> Vec<Track> {
    let mut tracks = Vec::with_capacity(21);
    let mut add = |bone, usage, mut samples: Vec<Vec4>| {
        if samples.iter().all(|&v| v == samples[0]) {
            samples.truncate(1);
        }
        tracks.push(Track {
            bone,
            usage,
            samples,
        });
    };
    add(
        255,
        Usage::RootTranslation,
        poses.iter().map(|p| p.root.extend(1.)).collect(),
    );
    add(
        0,
        Usage::Translation,
        poses.iter().map(|p| p.pelvis.extend(1.)).collect(),
    );
    for joint in Joint::ALL {
        add(
            joint.id(),
            Usage::Rotation,
            poses
                .iter()
                .map(|p| Vec4::from_array(p.local[joint].to_array()))
                .collect(),
        );
    }
    tracks
}

pub struct Bank<'a> {
    rig: &'a Retargeter<'a>,
    motions: BTreeMap<u8, Motion>,
    remaining: usize,
}

/// Retain decoded poses only for slots that need offline attachment sampling.
#[derive(Debug)]
pub struct BakedBank {
    pub bytes: Vec<u8>,
    pub reports: Vec<Report>,
    pub scale: f32,
    pub(crate) poses: BTreeMap<u8, Vec<Pose>>,
}

impl<'a> Bank<'a> {
    pub fn new(rig: &'a Retargeter<'a>) -> Self {
        Self {
            rig,
            motions: BTreeMap::new(),
            remaining: (512 << 20) / size_of::<Pose>(),
        }
    }

    pub fn add(&mut self, clip: &Clip, sampler: &Sampler, binding: &Binding<'_>) -> Result<()> {
        if self.motions.contains_key(&clip.slot) {
            return Err(Error::Slot(clip.slot));
        }
        let mut poses = self.rig.bake(sampler, binding, clip, self.remaining)?;
        let plants = foot::apply(self.rig.hunter, &mut poses, &clip.plants)?;
        for i in 1..poses.len() {
            for joint in Joint::ALL {
                if poses[i - 1].local[joint].dot(poses[i].local[joint]) < 0. {
                    poses[i].local[joint] = -poses[i].local[joint];
                }
            }
        }
        self.remaining -= poses.len();
        self.motions.insert(
            clip.slot,
            Motion {
                hkx: clip.hkx.clone(),
                poses,
                loop_frame: clip.loop_frame,
                plants,
            },
        );
        Ok(())
    }

    pub fn finish(self) -> Result<(Vec<u8>, Vec<Report>)> {
        let bank = self.finish_with_poses(&[])?;
        Ok((bank.bytes, bank.reports))
    }

    pub fn finish_with_poses(self, slots: &[u8]) -> Result<BakedBank> {
        let (&last, _) = self
            .motions
            .last_key_value()
            .ok_or(Error::Setting("empty motion bank"))?;
        let mut writer = Writer::new(usize::from(last) + 1)
            .map_err(|e| Error::Encode(e.into_boxed_dyn_error()))?;
        for (&slot, motion) in &self.motions {
            writer
                .clip_with_loop(
                    slot.into(),
                    motion.poses.len() as u32,
                    &tracks(&motion.poses),
                    motion.loop_frame,
                )
                .map_err(|e| Error::Encode(e.into_boxed_dyn_error()))?;
        }
        let mut bank = BakedBank {
            bytes: writer.finish(),
            scale: self.rig.scale(),
            reports: vec![],
            poses: BTreeMap::new(),
        };
        verify::bank(self.rig.hunter, &mut bank, self.motions, last, slots)?;
        Ok(bank)
    }
}
