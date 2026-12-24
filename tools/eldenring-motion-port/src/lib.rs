//! Offline conversion of humanoid motion, meshes and event resources to MHGU.
#![forbid(unsafe_code)]

mod bank;
mod foot;
mod hunter;
pub mod pack;
mod retarget;
mod source;
mod timing;

pub use bank::{BakedBank, Bank, HandClearance, LoopReport, Report};
pub use foot::{Foot, Plant, PlantReport};
pub use hunter::{Hunter, Joint, Joints, Pose};
pub use retarget::{Clip, Profile, Retargeter};
pub use timing::Timing;

use eldenring_resource::hkx::sample::SampleError;
use thiserror::Error;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Error)]
pub enum Error {
    #[error("cannot read the GU MOD skeleton")]
    Model(#[from] binrw::Error),
    #[error("invalid GU hunter joint {joint:?}: {reason}")]
    Target { joint: Joint, reason: &'static str },
    #[error("invalid HKX hierarchy at bone {0}")]
    Hierarchy(usize),
    #[error("expected one source bone named {name:?} for {joint:?}, found {count}")]
    Name {
        joint: Joint,
        name: String,
        count: usize,
    },
    #[error("invalid mapping for {joint:?}: {reason}")]
    Mapping { joint: Joint, reason: &'static str },
    #[error("invalid source transform at bone {bone}, time {time:?}")]
    Transform { bone: usize, time: Option<f32> },
    #[error("invalid conversion setting: {0}")]
    Setting(&'static str),
    #[error(transparent)]
    Sample(#[from] SampleError),
    #[error(transparent)]
    Timeline(#[from] eldenring_resource::tae::TaeError),
    #[error("invalid pose at GU frame {0}")]
    Pose(usize),
    #[error("invalid or duplicate LMT slot {0}")]
    Slot(u8),
    #[error("cannot encode GU LMT")]
    Encode(#[source] Box<dyn std::error::Error + Send + Sync>),
    #[error("cannot decode the generated LMT")]
    Decode(#[from] mhgu_resource::lmt::baked::Error),
    #[error("LMT slot {slot} failed readback: {reason}")]
    Readback { slot: u8, reason: &'static str },
}
