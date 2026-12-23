//! Build one private GU archive and the motion-relative event index used by a
//! content plugin. No resource paths or source-game rules enter the GU SDK.
mod audio;
mod combat;
mod effect;
mod material;
mod model;

pub use audio::{EventRef, Sound, SoundRoute};
pub use combat::{Anchor, Combat, Cue, Event, HitGroup, Timeline};
pub use effect::{Effect, Layer};
pub use material::{Binding, Surface, SurfaceBlend};
pub use model::{Geometry, Model, Socket};

use crate::{Hunter, Profile};
use eldenring_resource as er;
use mhgu_resource::arc::{self, Asset};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, btree_map::Entry};

type External = Box<dyn std::error::Error + Send + Sync>;
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Model(#[from] er::flver::FlverError),
    #[error(transparent)]
    Layout(#[from] er::LayoutError),
    #[error(transparent)]
    Texture(#[from] er::tpf::TpfError),
    #[error(transparent)]
    Sound(#[from] er::sound::SoundError),
    #[error(transparent)]
    Table(#[from] er::param::ParamError),
    #[error(transparent)]
    Effect(#[from] er::fxr::FxrError),
    #[error(transparent)]
    Particle(#[from] mhgu_resource::particle::Error),
    #[error(transparent)]
    Events(#[from] er::tae::TaeError),
    #[error(transparent)]
    Motion(#[from] crate::Error),
    #[error("GU resource conversion failed")]
    Gu(#[source] External),
    #[error("missing resource {0}")]
    Missing(String),
    #[error("ambiguous resource or duplicate binding {0}")]
    Duplicate(String),
    #[error("{0}")]
    Invalid(String),
}
pub type Result<T> = std::result::Result<T, Error>;

fn gu<T, E: Into<External>>(r: std::result::Result<T, E>) -> Result<T> {
    r.map_err(|e| Error::Gu(e.into()))
}

#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub name: String,
    pub scale: Option<f32>,
    pub model: Option<Model>,
    #[serde(default)]
    pub sounds: Vec<Sound>,
    #[serde(default)]
    pub effects: Vec<Effect>,
    pub combat: Option<Combat>,
    #[serde(default)]
    pub timelines: Vec<Timeline>,
}

#[derive(Default)]
pub struct Templates {
    pub skin: Vec<u8>,
    pub normal: Vec<u8>,
    pub particles: Option<mhgu_resource::particle::Template>,
}

#[derive(Default)]
pub struct Files<'a>(BTreeMap<String, &'a [u8]>);
impl<'a> Files<'a> {
    pub fn insert(&mut self, name: &str, data: &'a [u8]) -> Result<()> {
        let key = name.to_ascii_lowercase();
        match self.0.entry(key) {
            Entry::Vacant(entry) => {
                entry.insert(data);
            }
            Entry::Occupied(entry) if *entry.get() != data => {
                return Err(Error::Duplicate(name.into()));
            }
            _ => {}
        }
        Ok(())
    }
    fn get(&self, name: &str) -> Result<&'a [u8]> {
        self.0
            .get(&name.to_ascii_lowercase())
            .copied()
            .ok_or_else(|| Error::Missing(name.into()))
    }
}

#[derive(Debug, Default, Deserialize, Serialize)]
pub struct Manifest {
    pub name: String,
    pub units_per_source_unit: f32,
    pub motion: Option<String>,
    pub clips: Vec<MotionSlot>,
    pub shapes: Option<String>,
    pub geometry: Option<Geometry>,
    pub sockets: Vec<Socket>,
    pub sounds: Vec<SoundRoute>,
    pub effects: Vec<Layer>,
    pub particles: Option<String>,
    pub hits: Vec<HitGroup>,
    pub events: Vec<Event>,
    pub notes: Vec<String>,
}

struct Output {
    prefix: String,
    assets: Vec<Asset>,
    index: Manifest,
}
impl Output {
    fn push(&mut self, suffix: &str, kind: u32, data: Vec<u8>) -> String {
        let name = format!("{}\\{suffix}", self.prefix);
        self.assets.push(Asset {
            name: name.clone(),
            kind,
            data,
        });
        name
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub struct MotionSlot {
    pub slot: u8,
    pub hkx: String,
    pub frames: u32,
    pub loop_frame: Option<u32>,
}

pub struct Target<'a> {
    pub hunter: Option<&'a Hunter>,
    pub profile: &'a Profile,
    pub templates: &'a Templates,
    pub motion: Option<crate::BakedBank>,
}

impl Plan {
    pub fn build(&self, files: &Files<'_>, target: Target<'_>) -> Result<(Vec<u8>, Manifest)> {
        if self.name.is_empty()
            || self.name.len() > 32
            || !self
                .name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        {
            return Err(Error::Invalid(
                "expected a 1..32 character ASCII asset name".into(),
            ));
        }
        let scale = self
            .scale
            .or_else(|| target.motion.as_ref().map(|m| m.scale));
        if scale.is_some_and(|v| !v.is_finite() || v <= 0.) {
            return Err(Error::Invalid("invalid unit scale".into()));
        }
        let mut out = Output {
            prefix: format!(r"er\{}", self.name),
            assets: vec![],
            index: Manifest {
                name: self.name.clone(),
                units_per_source_unit: scale.unwrap_or(100.),
                ..Manifest::default()
            },
        };
        let mut textures = material::Textures::new(files)?;
        if let Some(model) = &self.model {
            model.build(files, &target, scale, &mut textures, &mut out)?;
        }
        audio::build(&self.sounds, files, &mut out)?;
        if !self.effects.is_empty() {
            let template = target
                .templates
                .particles
                .as_ref()
                .ok_or_else(|| Error::Missing("GU particle template".into()))?;
            effect::build(&self.effects, files, &mut textures, template, &mut out)?;
        }
        combat::build(
            &self.timelines,
            self.combat.as_ref(),
            files,
            &target,
            &mut out,
        )?;
        if let Some(motion) = target.motion {
            out.index.motion = Some(out.push("motion", arc::MOTION, motion.bytes));
            out.index.clips = motion
                .reports
                .into_iter()
                .map(|r| MotionSlot {
                    slot: r.slot,
                    hkx: r.hkx,
                    frames: r.frames,
                    loop_frame: r.seam.map(|s| s.restart),
                })
                .collect();
        }
        if out.assets.is_empty() {
            return Err(Error::Invalid("empty resource archive".into()));
        }
        Ok((gu(arc::encode(&out.assets))?, out.index))
    }
}
