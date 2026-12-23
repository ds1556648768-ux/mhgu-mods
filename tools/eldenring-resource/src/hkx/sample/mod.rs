//! Sampling in the original HKX axes and units. Decode once and reuse the sampler.
mod curve;
mod error;
mod pose;

use super::animation::{Binding, ReferenceFrame, Skeleton, SplineAnimation};
use curve::Curve;
pub use error::{BindingError, CurveError, Result, SampleError};
use glam::{Quat, Vec3, Vec4};
pub use pose::BoundSampler;

/// XYZ translation, XYZW unit quaternion and XYZ scale, relative to the parent.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LocalTransform {
    pub translation: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RootMotion {
    pub translation: Vec3,
    /// Accumulated radians about the reference frame's up axis. Can exceed a full turn.
    pub angle: f32,
    pub rotation: Quat,
}

/// An unbound frame is in track order. A bound frame is in bone and float-slot order.
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub time: f32,
    pub transforms: Vec<LocalTransform>,
    pub floats: Vec<f32>,
    pub root_motion: Option<RootMotion>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channel {
    Translation,
    Rotation,
    Scale,
    Float,
}

/// A non-finite scalar or range in the source. Only this component takes the neutral value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidComponent {
    pub block: usize,
    pub track: usize,
    pub channel: Channel,
    pub axis: usize,
}

#[derive(Debug)]
struct TransformTrack {
    translation: Curve,
    rotation: Curve,
    scale: Curve,
}

#[derive(Debug)]
struct DecodedBlock {
    tracks: Vec<TransformTrack>,
    floats: Vec<Curve>,
}

#[derive(Debug)]
pub struct Sampler {
    item: u64,
    frame_count: u32,
    duration: f32,
    stride: u32,
    blocks: Vec<DecodedBlock>,
    motion: Option<RootCurve>,
    invalid: Vec<InvalidComponent>,
}

#[derive(Clone, Copy)]
struct Position {
    block: usize,
    within: f32,
    time: f32,
}

impl SplineAnimation<'_> {
    /// Decode the packed curve data without modifying the original records. The sampler
    /// owns its decoded controls and can outlive the binder, including for split packs.
    pub fn decode(&self) -> Result<Sampler> {
        let h = &self.header;
        let duration = h.animation.duration;
        if h.frame_count == 0
            || h.max_frames_per_block == 0
            || !duration.is_finite()
            || duration < 0.0
            || (h.frame_count > 1
                && (duration == 0.0 || !h.frame_duration.is_finite() || h.frame_duration <= 0.0))
        {
            return Err(SampleError::Timing(
                "invalid frame count, duration or frame interval",
            ));
        }
        // Adjacent blocks store the same boundary frame. A one-frame clip has no interval.
        let stride = h.max_frames_per_block.saturating_sub(1);
        if stride == 0 && h.frame_count > 1 {
            return Err(SampleError::Timing("zero block stride"));
        }
        let stride = stride.max(1);
        let count = (h.frame_count - 1).div_ceil(stride).max(1);
        if h.block_count != count
            || self.block_offsets.len() != count as usize
            || self.float_block_offsets.len() != count as usize
        {
            return Err(SampleError::Timing("inconsistent block count"));
        }
        let motion = self
            .extracted_motion
            .as_ref()
            .map(RootCurve::decode)
            .transpose()?;
        let mut invalid = Vec::new();
        let mut blocks = Vec::new();
        for block in 0..count as usize {
            let last = (h.frame_count - 1 - block as u32 * stride).min(stride);
            let read_error = |source| SampleError::Block { block, source };
            let data = self.block(block).map_err(read_error)?;
            let mut vector = |v, track, channel| {
                Curve::vector(v, last, channel, block, track, &mut invalid).map_err(|source| {
                    SampleError::Curve {
                        block,
                        track,
                        channel,
                        source,
                    }
                })
            };
            let floats = data
                .float_tracks(h.animation.float_tracks as usize)
                .map_err(read_error)?
                .into_iter()
                .enumerate()
                .map(|(i, v)| vector(v, i, Channel::Float))
                .collect::<Result<Vec<_>>>()?;
            let mut tracks = Vec::with_capacity(data.tracks.len());
            for (track, t) in data.tracks.into_iter().enumerate() {
                let translation = vector(t.translation, track, Channel::Translation)?;
                let scale = vector(t.scale, track, Channel::Scale)?;
                let rotation =
                    Curve::rotation(t.rotation, last).map_err(|source| SampleError::Curve {
                        block,
                        track,
                        channel: Channel::Rotation,
                        source,
                    })?;
                tracks.push(TransformTrack {
                    translation,
                    rotation,
                    scale,
                });
            }
            blocks.push(DecodedBlock { tracks, floats });
        }
        Ok(Sampler {
            item: self.item,
            frame_count: h.frame_count,
            duration,
            stride,
            blocks,
            motion,
            invalid,
        })
    }
}

impl Sampler {
    pub fn frame_count(&self) -> u32 {
        self.frame_count
    }
    pub fn duration(&self) -> f32 {
        self.duration
    }
    pub fn track_count(&self) -> usize {
        self.blocks[0].tracks.len()
    }
    pub fn float_track_count(&self) -> usize {
        self.blocks[0].floats.len()
    }
    pub fn invalid_components(&self) -> &[InvalidComponent] {
        &self.invalid
    }

    fn locate(&self, frame: f64, time: f32) -> Position {
        let block = ((frame as u32 / self.stride) as usize).min(self.blocks.len() - 1);
        Position {
            block,
            within: (frame - f64::from(block as u32 * self.stride)) as f32,
            time,
        }
    }

    fn at_time(&self, time: f32) -> Result<Position> {
        if !time.is_finite() {
            return Err(SampleError::NonFiniteTime(time));
        }
        let time = time.clamp(0., self.duration);
        let frame = coordinate(time, self.duration, self.frame_count - 1);
        Ok(self.locate(frame, time))
    }

    fn at_frame(&self, frame: u32) -> Result<Position> {
        if frame >= self.frame_count {
            return Err(SampleError::FrameOutOfRange {
                frame,
                count: self.frame_count,
            });
        }
        let time = (f64::from(frame) * f64::from(self.duration)
            / f64::from((self.frame_count - 1).max(1))) as f32;
        Ok(self.locate(f64::from(frame), time))
    }

    fn track_at(&self, track: usize, pos: Position) -> Result<LocalTransform> {
        let t = self.blocks[pos.block]
            .tracks
            .get(track)
            .ok_or(SampleError::TrackOutOfRange {
                track,
                count: self.track_count(),
            })?;
        let rotation =
            t.rotation
                .at(pos.within)
                .try_normalize()
                .ok_or(SampleError::InvalidRotation {
                    block: pos.block,
                    track,
                    frame: pos.within,
                })?;
        Ok(LocalTransform {
            translation: t.translation.at(pos.within).truncate(),
            rotation: Quat::from_array(rotation.to_array()),
            scale: t.scale.at(pos.within).truncate(),
        })
    }

    fn frame_at(&self, pos: Position) -> Result<Frame> {
        let transforms = (0..self.track_count())
            .map(|i| self.track_at(i, pos))
            .collect::<Result<_>>()?;
        let floats = self.blocks[pos.block]
            .floats
            .iter()
            .map(|c| c.at(pos.within).x)
            .collect();
        Ok(Frame {
            time: pos.time,
            transforms,
            floats,
            root_motion: self.sample_root_motion(pos.time)?,
        })
    }

    /// Time is measured in seconds and clamped to the clip; integer frames are range checked.
    pub fn sample_track(&self, track: usize, time: f32) -> Result<LocalTransform> {
        self.track_at(track, self.at_time(time)?)
    }

    pub fn sample_track_frame(&self, track: usize, frame: u32) -> Result<LocalTransform> {
        self.track_at(track, self.at_frame(frame)?)
    }

    pub fn sample(&self, time: f32) -> Result<Frame> {
        self.frame_at(self.at_time(time)?)
    }

    pub fn sample_frame(&self, frame: u32) -> Result<Frame> {
        self.frame_at(self.at_frame(frame)?)
    }

    /// Includes the last frame and visits shared block boundaries only once.
    pub fn frames(&self) -> impl ExactSizeIterator<Item = Result<Frame>> + '_ {
        (0..self.frame_count).map(|f| self.sample_frame(f))
    }

    /// Extracted motion has its own timeline and is never baked into the first bone.
    pub fn sample_root_motion(&self, time: f32) -> Result<Option<RootMotion>> {
        if !time.is_finite() {
            return Err(SampleError::NonFiniteTime(time));
        }
        Ok(self.motion.as_ref().map(|m| m.sample(time)))
    }

    pub fn bind(&self, skeleton: &Skeleton<'_>, binding: &Binding<'_>) -> Result<BoundSampler<'_>> {
        BoundSampler::new(self, skeleton, binding)
    }

    /// Convenience for one pose. Reuse `bind` when sampling multiple frames.
    pub fn sample_pose(
        &self,
        skeleton: &Skeleton<'_>,
        binding: &Binding<'_>,
        time: f32,
    ) -> Result<Frame> {
        self.bind(skeleton, binding)?.sample(time)
    }
}

fn coordinate(time: f32, duration: f32, last: u32) -> f64 {
    if time <= 0.0 || duration == 0.0 {
        return 0.0;
    }
    if time >= duration {
        return f64::from(last);
    }
    let f = f64::from(time) * f64::from(last) / f64::from(duration);
    // Avoid picking the preceding block solely because the frame time rounded to f32.
    let nearest = f.round();
    if (f - nearest).abs() <= f * f64::from(f32::EPSILON) {
        nearest
    } else {
        f
    }
}

#[derive(Debug)]
struct RootCurve {
    duration: f32,
    up: Vec3,
    samples: Vec<Vec4>,
}

impl RootCurve {
    fn decode(source: &ReferenceFrame) -> Result<Self> {
        let duration = source.header.duration;
        if source.samples.is_empty()
            || !duration.is_finite()
            || duration < 0.0
            || (duration == 0.0 && source.samples.len() > 1)
        {
            return Err(SampleError::RootMotion("invalid sample count or duration"));
        }
        let up = Vec4::from_array(source.header.up)
            .truncate()
            .try_normalize()
            .ok_or(SampleError::RootMotion("invalid up axis"))?;
        let samples = source
            .samples
            .iter()
            .copied()
            .map(Vec4::from_array)
            .collect::<Vec<_>>();
        if samples.iter().any(|sample| !sample.is_finite()) {
            return Err(SampleError::RootMotion("non-finite root sample"));
        }
        Ok(Self {
            duration,
            up,
            samples,
        })
    }

    fn sample(&self, time: f32) -> RootMotion {
        let last = self.samples.len() - 1;
        let frame = coordinate(time, self.duration, last as u32);
        let i = frame as usize;
        let v = self.samples[i].lerp(self.samples[(i + 1).min(last)], (frame - i as f64) as f32);
        RootMotion {
            translation: v.truncate(),
            angle: v.w,
            rotation: Quat::from_axis_angle(self.up, v.w),
        }
    }
}
