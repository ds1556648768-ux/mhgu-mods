//! Offline, borrowed views of Elden Ring PC animation resources.
//! All file offsets are local to their containing resource. No game or GU runtime is needed.
#![forbid(unsafe_code)]

pub mod bnd4;
pub mod dcx;
pub mod hkx;
mod layout;
pub mod tae;

pub use layout::{LayoutError, Raw};

/// For callers that combine several formats. Each parser returns its own narrower error.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Dcx(#[from] dcx::DcxError),
    #[error(transparent)]
    Bnd4(#[from] bnd4::Bnd4Error),
    #[error(transparent)]
    Tae(#[from] tae::TaeError),
    #[error(transparent)]
    Hkx(#[from] hkx::HkxError),
    #[error(transparent)]
    Spline(#[from] hkx::spline::SplineError),
    #[error(transparent)]
    Sample(#[from] hkx::sample::SampleError),
}

pub type Result<T> = std::result::Result<T, Error>;
