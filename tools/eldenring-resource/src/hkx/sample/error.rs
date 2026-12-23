use super::Channel;
use thiserror::Error;

pub type Result<T> = std::result::Result<T, SampleError>;

/// Failures that prevent a sampled frame or bound pose from being produced.
#[derive(Debug, Error)]
pub enum SampleError {
    #[error("invalid animation timing: {0}")]
    Timing(&'static str),
    #[error("failed to read spline block {block}")]
    Block {
        block: usize,
        #[source]
        source: crate::hkx::spline::SplineError,
    },
    #[error("block {block}, track {track}, {channel:?}: {source}")]
    Curve {
        block: usize,
        track: usize,
        channel: Channel,
        #[source]
        source: CurveError,
    },
    #[error("invalid root motion: {0}")]
    RootMotion(&'static str),
    #[error("sample time must be finite, got {0}")]
    NonFiniteTime(f32),
    #[error("frame {frame} outside 0..{count}")]
    FrameOutOfRange { frame: u32, count: u32 },
    #[error("track {track} outside 0..{count}")]
    TrackOutOfRange { track: usize, count: usize },
    #[error(
        "block {block}, track {track}: zero or non-finite sampled quaternion at block frame {frame}"
    )]
    InvalidRotation {
        block: usize,
        track: usize,
        frame: f32,
    },
    #[error("non-finite pose at {time}s in {kind} {index}")]
    InvalidPose {
        kind: &'static str,
        index: usize,
        time: f32,
    },
    #[error(transparent)]
    Binding(#[from] BindingError),
}

#[derive(Debug, Error)]
pub enum CurveError {
    #[error("degree {degree} is incompatible with {points} control points")]
    Degree { degree: u8, points: usize },
    #[error("invalid knot vector or incomplete domain")]
    Knots,
    #[error("control point count mismatch")]
    PointCount,
    #[error("invalid control point {0}")]
    InvalidPoint(usize),
}

#[derive(Debug, Error)]
pub enum BindingError {
    #[error("binding references animation ITEM {found}, expected {expected}")]
    Animation { expected: u64, found: u64 },
    #[error("binding expects skeleton {expected}, got {found}")]
    Skeleton { expected: String, found: String },
    #[error("unsupported blend hint {0}")]
    BlendHint(i8),
    #[error("{kind} mapping has {found} entries for {expected} tracks")]
    Count {
        kind: &'static str,
        expected: usize,
        found: usize,
    },
    #[error("{kind} track {track} has invalid destination {index}")]
    Destination {
        kind: &'static str,
        track: usize,
        index: i32,
    },
    #[error("{kind} track {track} reuses destination {index}")]
    Duplicate {
        kind: &'static str,
        track: usize,
        index: usize,
    },
    #[error("invalid reference pose or reference float at index {0}")]
    Reference(usize),
}
