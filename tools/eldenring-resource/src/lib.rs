//! Offline, borrowed views of Elden Ring PC game resources.
//! All file offsets are local to their containing resource. No game or GU runtime is needed.
#![forbid(unsafe_code)]

pub mod bhd5;
pub mod bnd4;
pub mod dcx;
pub mod flver;
pub mod fxr;
pub mod hkx;
mod layout;
pub mod matbin;
pub mod param;
pub mod regulation;
pub mod sound;
pub mod tae;
pub mod tpf;
pub mod vfs;

pub use layout::{LayoutError, Raw};

/// Companion files in a binder. Names may refer to nested DCX records.
pub fn asset_name(path: &str) -> Option<&str> {
    let base = path.rsplit(['/', '\\']).next()?;
    let name = base
        .rsplit_once('.')
        .filter(|(_, ext)| ext.eq_ignore_ascii_case("dcx"))
        .map_or(base, |p| p.0);
    let (_, extension) = name.rsplit_once('.')?;
    matches!(
        extension.to_ascii_lowercase().as_str(),
        "flver" | "tpf" | "dds" | "matbin" | "param" | "tae" | "fxr" | "wem" | "bnk" | "moaei"
    )
    .then_some(name)
}

/// For callers that combine several formats. Each parser returns its own narrower error.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    File(#[from] vfs::FileError),
    #[error(transparent)]
    Fxr(#[from] fxr::FxrError),
    #[error(transparent)]
    Param(#[from] param::ParamError),
    #[error(transparent)]
    Regulation(#[from] regulation::RegulationError),
    #[error(transparent)]
    Sound(#[from] sound::SoundError),
    #[error(transparent)]
    Layout(#[from] LayoutError),
    #[error(transparent)]
    Tpf(#[from] tpf::TpfError),
    #[error(transparent)]
    Flver(#[from] flver::FlverError),
    #[error(transparent)]
    Dcx(#[from] dcx::DcxError),
    #[error(transparent)]
    Bhd5(#[from] bhd5::Bhd5Error),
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
