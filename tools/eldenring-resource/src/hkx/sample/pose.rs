use super::{BindingError, Frame, LocalTransform, Position, Result, SampleError, Sampler};
use crate::hkx::animation::{Binding, Skeleton};
use glam::{Quat, Vec4};

/// A binding validated once against a skeleton. The base for a full-weight additive
/// pose is the reference pose. Raw (uncomposed) deltas remain available on Sampler.
#[derive(Debug)]
pub struct BoundSampler<'a> {
    sampler: &'a Sampler,
    base: Vec<LocalTransform>,
    float_base: Vec<f32>,
    bones: Vec<(usize, usize)>,
    slots: Vec<(usize, usize)>,
    blend: Blend,
}

#[derive(Clone, Copy, Debug)]
enum Blend {
    Normal,
    Parent,
    Child,
}

fn mapping(
    kind: &'static str,
    map: &[i16],
    tracks: usize,
    len: usize,
) -> std::result::Result<Vec<(usize, usize)>, BindingError> {
    if !map.is_empty() && map.len() != tracks {
        return Err(BindingError::Count {
            kind,
            expected: tracks,
            found: map.len(),
        });
    }
    let mut used = vec![false; len];
    let mut pairs = Vec::new();
    for track in 0..tracks {
        let index = map.get(track).map_or(track as i32, |&id| i32::from(id));
        if index == -1 {
            continue;
        }
        if index < 0 || index as usize >= len {
            return Err(BindingError::Destination { kind, track, index });
        }
        let dest = index as usize;
        if used[dest] {
            return Err(BindingError::Duplicate {
                kind,
                track,
                index: dest,
            });
        }
        used[dest] = true;
        pairs.push((track, dest));
    }
    Ok(pairs)
}

impl LocalTransform {
    fn compose(self, child: Self) -> Self {
        Self {
            translation: self.translation + self.rotation * (self.scale * child.translation),
            rotation: (self.rotation * child.rotation).normalize(),
            scale: self.scale * child.scale,
        }
    }
}

impl<'a> BoundSampler<'a> {
    pub(super) fn new(
        sampler: &'a Sampler,
        skeleton: &Skeleton<'_>,
        binding: &Binding<'_>,
    ) -> Result<Self> {
        if binding.header.animation != sampler.item {
            return Err(BindingError::Animation {
                expected: sampler.item,
                found: binding.header.animation,
            }
            .into());
        }
        if !binding.skeleton_name.is_empty() && binding.skeleton_name != skeleton.name {
            return Err(BindingError::Skeleton {
                expected: binding.skeleton_name.to_owned(),
                found: skeleton.name.to_owned(),
            }
            .into());
        }
        let blend = match binding.header.blend_hint {
            0 => Blend::Normal,
            1 => Blend::Parent,
            2 => Blend::Child,
            other => return Err(BindingError::BlendHint(other).into()),
        };
        if skeleton.reference_pose.len() != skeleton.bones.len() {
            return Err(BindingError::Count {
                kind: "reference pose",
                expected: skeleton.bones.len(),
                found: skeleton.reference_pose.len(),
            }
            .into());
        }
        let bones = mapping(
            "bone",
            &binding.transform_track_to_bone,
            sampler.track_count(),
            skeleton.bones.len(),
        )?;
        let slots = mapping(
            "float",
            &binding.float_track_to_slot,
            sampler.float_track_count(),
            skeleton.reference_floats.len(),
        )?;
        let mut base = Vec::with_capacity(skeleton.bones.len());
        for (i, transform) in skeleton.reference_pose.iter().enumerate() {
            let translation = Vec4::from_array(transform.translation).truncate();
            let scale = Vec4::from_array(transform.scale).truncate();
            let rotation = Vec4::from_array(transform.rotation)
                .try_normalize()
                .ok_or(BindingError::Reference(i))?;
            if !translation.is_finite() || !scale.is_finite() {
                return Err(BindingError::Reference(i).into());
            }
            base.push(LocalTransform {
                translation,
                rotation: Quat::from_array(rotation.to_array()),
                scale,
            });
        }
        let float_base = skeleton.reference_floats.clone();
        if let Some(i) = float_base.iter().position(|v| !v.is_finite()) {
            return Err(BindingError::Reference(i).into());
        }
        Ok(Self {
            sampler,
            base,
            float_base,
            bones,
            slots,
            blend,
        })
    }

    fn frame_at(&self, pos: Position) -> Result<Frame> {
        let mut transforms = self.base.clone();
        for &(track, bone) in &self.bones {
            let value = self.sampler.track_at(track, pos)?;
            let transform = match self.blend {
                Blend::Normal => value,
                Blend::Parent => value.compose(self.base[bone]),
                Blend::Child => self.base[bone].compose(value),
            };
            if !transform.translation.is_finite() || !transform.scale.is_finite() {
                return Err(SampleError::InvalidPose {
                    kind: "bone",
                    index: bone,
                    time: pos.time,
                });
            }
            transforms[bone] = transform;
        }
        let mut floats = self.float_base.clone();
        for &(track, slot) in &self.slots {
            let value = self.sampler.blocks[pos.block].floats[track]
                .at(pos.within)
                .x;
            floats[slot] = match self.blend {
                Blend::Normal => value,
                _ => self.float_base[slot] + value,
            };
            if !floats[slot].is_finite() {
                return Err(SampleError::InvalidPose {
                    kind: "float slot",
                    index: slot,
                    time: pos.time,
                });
            }
        }
        Ok(Frame {
            time: pos.time,
            transforms,
            floats,
            root_motion: self.sampler.sample_root_motion(pos.time)?,
        })
    }

    pub fn sample(&self, time: f32) -> Result<Frame> {
        self.frame_at(self.sampler.at_time(time)?)
    }
    pub fn sample_frame(&self, frame: u32) -> Result<Frame> {
        self.frame_at(self.sampler.at_frame(frame)?)
    }
    pub fn frames(&self) -> impl ExactSizeIterator<Item = Result<Frame>> + '_ {
        (0..self.sampler.frame_count).map(|i| self.sample_frame(i))
    }
}
