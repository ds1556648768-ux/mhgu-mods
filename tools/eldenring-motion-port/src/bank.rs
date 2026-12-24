//! Release each unquantized clip once its LMT samples have passed readback.
mod clearance;
mod verify;

pub use clearance::HandClearance;

use crate::{Clip, Error, Joint, PlantReport, Result, Retargeter, Timing, foot, hunter::Pose};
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

struct Motion<'a> {
    hunter: &'a crate::Hunter,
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
    clearance: Option<&'a HandClearance>,
    motions: BTreeMap<u8, Motion<'a>>,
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
            clearance: None,
            motions: BTreeMap::new(),
            remaining: (512 << 20) / size_of::<Pose>(),
        }
    }

    pub fn with_hand_clearance(mut self, clearance: &'a HandClearance) -> Self {
        self.clearance = Some(clearance);
        self
    }

    /// Retarget without applying foot or hand constraints. This allows a caller
    /// to combine multiple clips before positioning limbs on the final rig.
    pub fn sample(
        &self,
        clip: &Clip,
        sampler: &Sampler,
        binding: &Binding<'_>,
        timing: &Timing,
    ) -> Result<Vec<Pose>> {
        self.rig
            .bake(sampler, binding, clip, timing, self.remaining)
    }

    pub fn add(&mut self, clip: &Clip, sampler: &Sampler, binding: &Binding<'_>) -> Result<()> {
        self.add_timed(clip, sampler, binding, &Timing::default())
    }

    pub fn add_timed(
        &mut self,
        clip: &Clip,
        sampler: &Sampler,
        binding: &Binding<'_>,
        timing: &Timing,
    ) -> Result<()> {
        if self.motions.contains_key(&clip.slot) {
            return Err(Error::Slot(clip.slot));
        }
        let mut poses = self.sample(clip, sampler, binding, timing)?;
        let plants = foot::apply(self.rig.hunter, &mut poses, &clip.plants)?;
        if clip.ground
            && let Some(clearance) = self.clearance
        {
            clearance.apply(self.rig.hunter, &mut poses);
        }
        self.insert(clip.slot, &clip.hkx, poses, clip.loop_frame, plants);
        Ok(())
    }

    /// Store an already composed, non-looping sequence at 60 Hz. Any contact
    /// constraints have been applied by the caller to the relevant frames.
    pub fn add_poses(&mut self, slot: u8, name: &str, poses: Vec<Pose>) -> Result<()> {
        if self.motions.contains_key(&slot) {
            return Err(Error::Slot(slot));
        }
        if poses.is_empty() || poses.len() > self.remaining {
            return Err(Error::Setting("invalid prepared clip length"));
        }
        self.insert(slot, name, poses, None, Vec::new());
        Ok(())
    }

    /// Already constrained, before LMT quantization. Reuse these poses when
    /// composing a variant that must match the original starting at a cut.
    pub fn poses(&self, slot: u8) -> Result<&[Pose]> {
        self.motions
            .get(&slot)
            .map(|motion| motion.poses.as_slice())
            .ok_or(Error::Slot(slot))
    }

    fn insert(
        &mut self,
        slot: u8,
        name: &str,
        mut poses: Vec<Pose>,
        loop_frame: Option<u32>,
        plants: Vec<PlantReport>,
    ) {
        for i in 1..poses.len() {
            for joint in Joint::ALL {
                if poses[i - 1].local[joint].dot(poses[i].local[joint]) < 0. {
                    poses[i].local[joint] = -poses[i].local[joint];
                }
            }
        }
        self.remaining -= poses.len();
        self.motions.insert(
            slot,
            Motion {
                hunter: self.rig.hunter,
                hkx: name.into(),
                poses,
                loop_frame,
                plants,
            },
        );
    }

    pub fn finish(self) -> Result<(Vec<u8>, Vec<Report>)> {
        let bank = self.finish_with_poses(&[])?;
        Ok((bank.bytes, bank.reports))
    }

    /// GU selects the alternate body by setting bit 7 of the motion slot.
    /// Keep each rig for FK readback, and quantize each clip only once.
    pub fn finish_variants(mut self, alternate: Self) -> Result<(Vec<u8>, Vec<Report>)> {
        if self.motions.keys().ne(alternate.motions.keys()) {
            return Err(Error::Setting("body variants must use the same slots"));
        }
        for (slot, motion) in alternate.motions {
            if slot >= 128 {
                return Err(Error::Slot(slot));
            }
            self.motions.insert(slot | 128, motion);
        }
        self.finish()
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
        verify::bank(&mut bank, self.motions, last, slots)?;
        Ok(bank)
    }
}
