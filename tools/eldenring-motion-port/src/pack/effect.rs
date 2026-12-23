//! Bake a sprite renderer to one GU model particle. The index retains the
//! emission schedule separately from the per-particle curves.
use super::{Error, Files, Output, Result, gu, material::Textures};
use crate::retarget::vector;
use eldenring_resource::fxr::{Action, Curve, Fxr, FxrError};
use glam::{Vec2, Vec3, Vec4};
use mhgu_resource::{
    arc,
    model::{self, MeshGroup, Vertex},
    mrl,
    particle::{self, Blend, Key, Template},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Effect {
    pub file: String,
    /// Finite lifetime in seconds for particles that inherit an external stop.
    pub duration: Option<f32>,
    #[serde(default)]
    pub textures: BTreeMap<String, String>,
    #[serde(default)]
    pub configs: Vec<usize>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Layer {
    pub id: u32,
    pub config: usize,
    pub renderer: i16,
    pub texture: u32,
    pub selector: u16,
    pub path: String,
    pub mesh: String,
    pub atlas: String,
    pub frames: u32,
    pub delay: u32,
    pub count: u16,
    pub interval: u32,
    pub emissions: i32,
    pub max_concurrent: i32,
}

fn quad(uv: Vec2, name: &str) -> Result<Vec<u8>> {
    let vertices = [Vec2::ZERO, Vec2::Y, Vec2::X, Vec2::ONE]
        .into_iter()
        .map(|v| Vertex {
            position: Vec3::new(v.x - 0.5, 0.5 - v.y, 0.),
            normal: Vec3::Z,
            uv: v * uv,
            tangent: Vec3::X,
            bitangent: Vec3::NEG_Y,
            bones: [0; 4],
            weights: [1., 0., 0., 0.],
        })
        .collect();
    let mesh = MeshGroup {
        vertices,
        strips: BTreeMap::from([(0, vec![0, 1, 2, 3])]),
    };
    gu(model::particle_mesh(&mesh, &[name.to_owned()], None))
}

fn properties<'a>(fx: &'a Fxr<'_>, action: &Action, minimum: usize) -> Result<Vec<Curve<'a>>> {
    let (a, b) = fx.action_properties(action)?;
    if a.len() < minimum {
        return Err(FxrError::Property {
            action: action.kind,
            index: minimum - 1,
        }
        .into());
    }
    Ok(a.iter()
        .chain(b)
        .map(|p| fx.curve(&p.value))
        .collect::<std::result::Result<_, _>>()?)
}

struct Emitter {
    origin: Vec3,
    delay: u32,
    duration: f32,
    count: u16,
    interval: u32,
    emissions: i32,
    max_concurrent: i32,
}

impl Emitter {
    fn read(fx: &Fxr<'_>, actions: &[Action]) -> Result<Self> {
        let mut emitter = Self {
            origin: Vec3::ZERO,
            delay: 0,
            duration: -1.,
            count: 1,
            interval: 0,
            emissions: 1,
            max_concurrent: -1,
        };
        for action in actions {
            match action.kind {
                35 => {
                    if let [x, y, z, ..] = fx.action_fields(action)?.0 {
                        emitter.origin = Vec3::from_array([*x, *y, *z].map(f32::from_bits));
                    }
                }
                128 => {
                    if let Some(&delay) = fx.action_fields(action)?.0.first() {
                        emitter.delay = (f32::from_bits(delay) * 60.).round() as u32;
                    }
                }
                129 => emitter.duration = properties(fx, action, 1)?[0].sample(0.)[0],
                300 => {
                    let p = properties(fx, action, 4)?;
                    emitter.interval = (p[0].sample(0.)[0] * 60.).round().max(1.) as u32;
                    emitter.count = p[1].sample(0.)[0].round() as u16;
                    emitter.emissions = p[2].sample(0.)[0] as i32;
                    emitter.max_concurrent = p[3].sample(0.)[0] as i32;
                }
                _ => {}
            }
        }
        Ok(emitter)
    }
}

struct Sprite<'a> {
    p: Vec<Curve<'a>>,
    secondary: usize,
    billboard: bool,
    uniform: bool,
    columns: u32,
    tiles: u32,
}

impl<'a> Sprite<'a> {
    fn read(fx: &'a Fxr<'_>, action: &Action) -> Result<Self> {
        let billboard = action.kind == 603;
        let p = properties(fx, action, if billboard { 23 } else { 6 })?;
        let fields = fx.action_fields(action)?.0;
        let (uniform, columns, tiles) = if billboard {
            let [_, _, _, _, uniform, _, columns, tiles, ..] = fields else {
                return Err(Error::Invalid("short FXR billboard fields".into()));
            };
            (*uniform != 0, (*columns).max(1), (*tiles).max(1))
        } else {
            (true, 1, 1)
        };
        Ok(Self {
            p,
            secondary: action.property_count as usize,
            billboard,
            uniform,
            columns,
            tiles,
        })
    }

    fn tile_size(&self) -> Vec2 {
        Vec2::new(
            self.columns as f32,
            self.tiles.div_ceil(self.columns) as f32,
        )
        .recip()
    }

    fn keys(&self, frames: u32, origin: Vec3, scale: f32) -> Vec<Key> {
        // EFL counts are u8. Preserve the end point for long-lived particles.
        let steps = frames.min(254);
        let mut angle = [0.; 3];
        let mut previous = 0.;
        let p = &self.p;
        let tint = if self.billboard { 7 } else { 3 };
        (0..=steps)
            .map(|step| {
                let frame = (u64::from(step) * u64::from(frames) / u64::from(steps)) as u32;
                let t = frame as f32 / 60.;
                let scalar = |i: usize| p[i].sample(t)[0];
                let mut offset = origin;
                let width = scalar(if self.billboard { 5 } else { 2 });
                let height = if self.uniform { width } else { scalar(6) };
                let mut uv = Vec2::ZERO;
                if self.billboard {
                    offset += Vec3::new(scalar(2), scalar(3), scalar(4));
                    for (axis, a) in angle.iter_mut().enumerate() {
                        let speed = 14 + axis * 2;
                        *a += scalar(speed) * scalar(speed + 1) * (t - previous);
                    }
                    let index = (scalar(21) + scalar(22)).floor() as u32 % self.tiles;
                    uv = self.tile_size()
                        * Vec2::new((index % self.columns) as f32, (index / self.columns) as f32);
                }
                previous = t;
                let rotation = if self.billboard {
                    std::array::from_fn(|i| {
                        (p[11 + i].sample(0.)[0] + angle[i]).to_radians()
                            * if i == 2 { 1. } else { -1. }
                    })
                } else {
                    [0.; 3]
                };
                let multiplier =
                    |i: usize| p.get(self.secondary + i).map_or(1., |c| c.sample(t)[0]);
                let rgb = multiplier(0);
                let color = Vec4::from(p[tint].sample(t))
                    * Vec4::from(p[tint + 1].sample(0.))
                    * Vec4::from(p[tint + 2].sample(t))
                    * Vec4::new(rgb, rgb, rgb, multiplier(1));
                Key {
                    frame,
                    position: (vector(offset) * scale).to_array(),
                    rotation,
                    scale: [width * scale, height * scale, 1.],
                    color: color.to_array().map(|x| (x * 255.).round() as u8),
                    uv: uv.to_array(),
                }
            })
            .collect()
    }
}

pub(super) fn build(
    effects: &[Effect],
    files: &Files<'_>,
    textures: &mut Textures<'_>,
    template: &Template,
    out: &mut Output,
) -> Result<()> {
    let mut paths = vec![];
    for effect in effects {
        let fx = Fxr::parse(files.get(&effect.file)?)?;
        let id = fx.header.id;
        if fx.properties.iter().any(|p| p.modifier_count > 0) {
            out.index.notes.push(format!(
                "FXR {id} uses base properties without runtime modifiers"
            ));
        }
        for (config, c) in fx.configs.iter().enumerate() {
            if !effect.configs.is_empty() && !effect.configs.contains(&config) {
                continue;
            }
            let actions = fx.config_actions(c)?;
            let emitter = Emitter::read(&fx, actions)?;
            for action in actions.iter().filter(|a| (600..700).contains(&a.kind)) {
                let renderer = action.kind;
                if !matches!(renderer, 600 | 603) {
                    out.index.notes.push(format!(
                        "FXR {id} config {config} skipped renderer {renderer}"
                    ));
                    continue;
                }
                let seconds = if emitter.duration > 0. {
                    emitter.duration
                } else {
                    effect.duration.unwrap_or_default()
                };
                if !seconds.is_finite() || seconds <= 0. {
                    return Err(Error::Missing(format!(
                        "FXR {id} config {config} needs a finite duration"
                    )));
                }
                let frames = (seconds * 60.).round().max(1.) as u32;
                let sprite = Sprite::read(&fx, action)?;
                if sprite.p.iter().any(|c| c.mode == 6) {
                    out.index.notes.push(format!(
                        "FXR {id} config {config} uses normalized tangent lengths for angle curves"
                    ));
                }
                let texture = sprite.p[0].sample(0.)[0] as u32;
                let blend = match sprite.p[1].sample(0.)[0] as i32 {
                    4 => Blend::Add,
                    5 => Blend::ReverseSubtract,
                    2 => Blend::Alpha,
                    mode => {
                        out.index.notes.push(format!(
                            "FXR {id} config {config} blend {mode} approximated by alpha"
                        ));
                        Blend::Alpha
                    }
                };
                let source = effect
                    .textures
                    .get(&texture.to_string())
                    .cloned()
                    .or_else(|| textures.lookup(&format!("s{texture:05}")))
                    .unwrap_or_else(|| format!("s{texture:08}"));
                let atlas = textures.atlas(&source, out)?;
                let selector = u16::try_from(paths.len())
                    .map_err(|_| Error::Invalid("too many particle layers".into()))?;
                let name = format!("fx{selector}");
                let material = mrl::EffectMaterial {
                    name: &name,
                    atlas: atlas.clone(),
                    wrap: false,
                    cull: mrl::EffectCull::None,
                    color: [1.; 4],
                    emission: [0.; 3],
                };
                out.push(&name, arc::MATERIAL, gu(mrl::encode_effects(&[material]))?);
                let mesh = out.push(&name, arc::MODEL, quad(sprite.tile_size(), &name)?);
                let keys = sprite.keys(frames, emitter.origin, out.index.units_per_source_unit);
                let efl = template.emit(&mesh, blend, emitter.count, emitter.delay, &keys)?;
                let path = out.push(&format!("e{selector}"), particle::EFL, efl);
                paths.push(path.clone());
                out.index.effects.push(Layer {
                    id,
                    config,
                    renderer,
                    texture,
                    selector,
                    path,
                    mesh,
                    atlas,
                    frames,
                    delay: emitter.delay,
                    count: emitter.count,
                    interval: emitter.interval,
                    emissions: emitter.emissions,
                    max_concurrent: emitter.max_concurrent,
                });
            }
        }
    }
    if !paths.is_empty() {
        out.index.particles = Some(out.push("particles", particle::PEL, template.list(&paths)?));
    }
    Ok(())
}
