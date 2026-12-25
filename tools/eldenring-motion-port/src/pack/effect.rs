//! Bake FXR v5 renderers (600 point sprite, 603 billboard, 604 oriented quad,
//! 605 3D effect FLVER mesh, 606 beam/lightning pillar) to GU model particles.
//! The index retains the emission schedule separately from the per-particle curves.
use super::{Error, Files, Output, Result, gu, material::Textures};
use crate::retarget::vector;
use eldenring_resource::{
    flver::Flver,
    fxr::{Action, Curve, Fxr, FxrError},
};
use glam::{Vec2, Vec3, Vec4};
use mhgu_resource::{
    arc,
    model::{self, MeshGroup, Vertex},
    mrl,
    particle::{self, Blend, Key, Orientation, Template},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Effect {
    pub file: String,
    /// Finite lifetime in seconds for particles that inherit an external stop.
    pub duration: Option<f32>,
    /// Optional cap on either dimension when encoding atlas textures.
    #[serde(default)]
    pub max_texture_dim: Option<u32>,
    /// Optional uniform multiplier applied to this effect's baked dimensions.
    #[serde(default)]
    pub scale: Option<f32>,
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

/// Vertical crossed-quad anchored at Y=0..1 for FXR 606 lightning/beam pillars.
fn cross_pillar(uv: Vec2, name: &str) -> Result<Vec<u8>> {
    let mut vertices = Vec::with_capacity(8);
    let mut indices = Vec::with_capacity(9);
    for (plane, (dx, dz)) in [(0.5f32, 0.0f32), (0.0, 0.5)].into_iter().enumerate() {
        let base = (plane * 4) as u16;
        for (u, v, x, y, z) in [
            (0., 0., -dx, 1., -dz),
            (0., 1., -dx, 0., -dz),
            (1., 0., dx, 1., dz),
            (1., 1., dx, 0., dz),
        ] {
            vertices.push(Vertex {
                position: Vec3::new(x, y, z),
                normal: Vec3::new(-dz * 2., 0., dx * 2.),
                uv: Vec2::new(u, v) * uv,
                tangent: Vec3::new(dx * 2., 0., dz * 2.),
                bitangent: Vec3::NEG_Y,
                bones: [0; 4],
                weights: [1., 0., 0., 0.],
            });
        }
        if plane > 0 {
            indices.push(u16::MAX);
        }
        indices.extend([base, base + 1, base + 2, base + 3]);
    }
    let mesh = MeshGroup {
        vertices,
        strips: BTreeMap::from([(0, indices)]),
    };
    gu(model::particle_mesh(&mesh, &[name.to_owned()], None))
}

/// Convert a static FXR 605 FLVER model into a GU particle MOD mesh (in source units).
fn flver_particle_mesh(bytes: &[u8], name: &str) -> Result<(Vec<u8>, Option<String>)> {
    let f = Flver::parse(bytes)?;
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    let mut first_tex = None;
    for mat in &f.materials {
        if first_tex.is_some() {
            break;
        }
        for tex in f.material_textures(mat)? {
            let path = f.name(tex.path_offset)?;
            if !path.is_empty() {
                first_tex = Some(path);
                break;
            }
        }
    }
    for mesh in &f.meshes {
        let base = vertices.len();
        let src_verts = f.vertices(mesh)?;
        if base + src_verts.len() > 65535 {
            return Err(Error::Invalid("FXR FLVER exceeds GU particle vertex limit".into()));
        }
        for v in &src_verts {
            let n = vector(v.normal).normalize_or_zero();
            let t = vector(v.tangent.truncate()).normalize_or_zero();
            vertices.push(Vertex {
                position: vector(v.position),
                normal: n,
                uv: v.uv[0],
                tangent: t,
                bitangent: n.cross(t) * -v.tangent.w,
                bones: [0; 4],
                weights: [1., 0., 0., 0.],
            });
        }
        for face in f
            .face_sets(mesh)?
            .into_iter()
            .filter(|s| s.is_primary() && s.index_count != 0)
        {
            for [a, b, c] in f.triangles(face, src_verts.len())? {
                if !indices.is_empty() {
                    indices.push(u16::MAX);
                }
                indices.extend([
                    (base + a as usize) as u16,
                    (base + c as usize) as u16,
                    (base + b as usize) as u16,
                ]);
            }
        }
    }
    if vertices.is_empty() || indices.is_empty() {
        return Err(Error::Invalid("empty FXR FLVER mesh".into()));
    }
    let mesh = MeshGroup {
        vertices,
        strips: BTreeMap::from([(0, indices)]),
    };
    Ok((
        gu(model::particle_mesh(&mesh, &[name.to_owned()], None))?,
        first_tex,
    ))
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

/// Preserve hue when Elden Ring HDR bloom multipliers push RGB above 1.0.
fn hdr_rgba8(color: Vec4) -> [u8; 4] {
    let rgb = color.truncate().max(Vec3::ZERO);
    let peak = rgb.max_element();
    let rgb = if peak > 1. { rgb / peak } else { rgb };
    let alpha = color.w.clamp(0., 1.);
    [rgb.x, rgb.y, rgb.z, alpha].map(|x| (x * 255.).round() as u8)
}

fn decode_blend(mode: i32, id: u32, config: usize, notes: &mut Vec<String>) -> Blend {
    match mode {
        0 | 4 | 7 => Blend::Add,
        5 => Blend::ReverseSubtract,
        2 => Blend::Alpha,
        other => {
            notes.push(format!(
                "FXR {id} config {config} blend {other} approximated by alpha"
            ));
            Blend::Alpha
        }
    }
}

fn resolve_texture(
    effect: &Effect,
    textures: &Textures<'_>,
    texture: u32,
    fallback: Option<&str>,
) -> String {
    effect
        .textures
        .get(&texture.to_string())
        .cloned()
        .or_else(|| textures.lookup(&format!("s{texture:05}")))
        .or_else(|| textures.lookup(&format!("s{texture:05}_a")))
        .or_else(|| textures.lookup(&format!("s{texture:08}")))
        .or_else(|| textures.lookup(&format!("s{texture:08}_a")))
        .or_else(|| fallback.and_then(|name| textures.lookup(name)))
        .unwrap_or_else(|| format!("s{texture:08}"))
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
                    emitter.count = p[1].sample(0.)[0].round().max(1.) as u16;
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
                let width = scalar(if self.billboard { 5 } else { 2 }).max(0.001);
                let height = if self.uniform {
                    width
                } else {
                    scalar(6).max(0.001)
                };
                let mut uv = Vec2::ZERO;
                if self.billboard {
                    offset += Vec3::new(scalar(2), scalar(3), scalar(4));
                    for (axis, a) in angle.iter_mut().enumerate() {
                        let speed = 14 + axis * 2;
                        *a += scalar(speed) * scalar(speed + 1) * (t - previous);
                    }
                    let index = (scalar(21) + scalar(22)).floor().max(0.) as u32 % self.tiles;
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
                    color: hdr_rgba8(color),
                    uv: uv.to_array(),
                }
            })
            .collect()
    }
}

/// FXR 604 oriented quad (horizontal ground ring, shockwave sheet, or blade lightning).
struct OrientedQuad<'a> {
    p: Vec<Curve<'a>>,
    secondary: usize,
    mode: u32,
    texture: u32,
    uniform: bool,
    columns: u32,
    tiles: u32,
}

impl<'a> OrientedQuad<'a> {
    fn read(fx: &'a Fxr<'_>, action: &Action) -> Result<Self> {
        let p = properties(fx, action, 24)?;
        let fields = fx.action_fields(action)?.0;
        let [mode, texture, _, _, uniform, _, columns, tiles, ..] = fields else {
            return Err(Error::Invalid("short FXR 604 fields".into()));
        };
        Ok(Self {
            p,
            secondary: action.property_count as usize,
            mode: *mode,
            texture: *texture,
            uniform: *uniform != 0,
            columns: (*columns).max(1),
            tiles: (*tiles).max(1),
        })
    }

    fn tile_size(&self) -> Vec2 {
        Vec2::new(
            self.columns as f32,
            self.tiles.div_ceil(self.columns) as f32,
        )
        .recip()
    }

    fn orientation(&self) -> Orientation {
        // Mode 0/4/7 or non-zero X pitch (90 deg horizontal rings) stay in world space.
        if matches!(self.mode, 0 | 4 | 7) || self.p[6].sample(0.)[0].abs() > 1. {
            Orientation::World
        } else {
            Orientation::Camera
        }
    }

    fn keys(&self, frames: u32, origin: Vec3, scale: f32) -> Vec<Key> {
        let steps = frames.min(254);
        let p = &self.p;
        let init_rot = [
            p[6].sample(0.)[0].to_radians(),
            p[7].sample(0.)[0].to_radians(),
            p[8].sample(0.)[0].to_radians(),
        ];
        // Horizontal ground rings (mode 4 with zero pitch, e.g. 450111/450116) lie flat on XZ.
        let base_pitch = if self.mode == 4 && init_rot[0].abs() < 1e-3 {
            std::f32::consts::FRAC_PI_2
        } else {
            init_rot[0]
        };
        let mut spin = [0.; 3];
        let mut previous = 0.;
        (0..=steps)
            .map(|step| {
                let frame = (u64::from(step) * u64::from(frames) / u64::from(steps)) as u32;
                let t = frame as f32 / 60.;
                let scalar = |i: usize| p[i].sample(t)[0];
                let width = scalar(4).max(0.001);
                let height = if self.uniform {
                    width
                } else {
                    scalar(5).max(0.001)
                };
                for (axis, s) in spin.iter_mut().enumerate() {
                    let speed = 9 + axis * 2;
                    *s += scalar(speed) * scalar(speed + 1) * (t - previous);
                }
                previous = t;
                let index = (scalar(22) + scalar(23)).floor().max(0.) as u32 % self.tiles;
                let uv = self.tile_size()
                    * Vec2::new((index % self.columns) as f32, (index / self.columns) as f32);
                let multiplier =
                    |i: usize| p.get(self.secondary + i).map_or(1., |c| c.sample(t)[0]);
                let rgb = multiplier(0);
                let color = Vec4::from(p[15].sample(t))
                    * Vec4::from(p[16].sample(0.))
                    * Vec4::from(p[17].sample(t))
                    * Vec4::new(rgb, rgb, rgb, multiplier(1));
                Key {
                    frame,
                    position: (vector(origin) * scale).to_array(),
                    rotation: [
                        base_pitch + spin[0].to_radians(),
                        init_rot[1] + spin[1].to_radians(),
                        init_rot[2] + spin[2].to_radians(),
                    ],
                    scale: [width * scale, height * scale, 1.],
                    color: hdr_rgba8(color),
                    uv: uv.to_array(),
                }
            })
            .collect()
    }
}

/// FXR 605 3D effect FLVER mesh (e.g. Starscourge shockwave dome s83041).
struct MeshEffect<'a> {
    p: Vec<Curve<'a>>,
    secondary: usize,
    model_id: u32,
}

impl<'a> MeshEffect<'a> {
    fn read(fx: &'a Fxr<'_>, action: &Action) -> Result<Self> {
        let p = properties(fx, action, 17)?;
        let model_id = p[0].sample(0.)[0].round().max(0.) as u32;
        Ok(Self {
            p,
            secondary: action.property_count as usize,
            model_id,
        })
    }

    fn keys(&self, frames: u32, origin: Vec3, scale: f32) -> Vec<Key> {
        let steps = frames.min(254);
        let p = &self.p;
        let init_rot = [
            p[4].sample(0.)[0].to_radians(),
            p[5].sample(0.)[0].to_radians(),
            p[6].sample(0.)[0].to_radians(),
        ];
        (0..=steps)
            .map(|step| {
                let frame = (u64::from(step) * u64::from(frames) / u64::from(steps)) as u32;
                let t = frame as f32 / 60.;
                let sx = (p[1].sample(t)[0] * scale).max(0.01);
                let sy = (p[2].sample(t)[0] * p[1].sample(t)[0] * scale).max(0.01);
                let sz = (p[3].sample(t)[0] * p[1].sample(t)[0] * scale).max(0.01);
                let multiplier =
                    |i: usize| p.get(self.secondary + i).map_or(1., |c| c.sample(t)[0]);
                let rgb = multiplier(0);
                let color = Vec4::from(p[14].sample(t))
                    * Vec4::from(p[15].sample(0.))
                    * Vec4::from(p[16].sample(t))
                    * Vec4::new(rgb, rgb, rgb, multiplier(1));
                Key {
                    frame,
                    position: (vector(origin) * scale).to_array(),
                    rotation: init_rot,
                    scale: [sx, sy, sz],
                    color: hdr_rgba8(color),
                    uv: [0.; 2],
                }
            })
            .collect()
    }
}

/// FXR 606 lightning/beam strip baked as a vertical crossed-quad pillar.
struct BeamPillar<'a> {
    p: Vec<Curve<'a>>,
    secondary: usize,
    texture: u32,
}

impl<'a> BeamPillar<'a> {
    fn read(fx: &'a Fxr<'_>, action: &Action) -> Result<Self> {
        let p = properties(fx, action, 9)?;
        let texture = p[0].sample(0.)[0].round().max(0.) as u32;
        Ok(Self {
            p,
            secondary: action.property_count as usize,
            texture,
        })
    }

    fn keys(&self, frames: u32, origin: Vec3, scale: f32) -> Vec<Key> {
        let steps = frames.min(254);
        let p = &self.p;
        let width_base = (p[2].sample(0.)[0] + p[3].sample(0.)[0]).max(0.4);
        let height_base = (width_base * 4.5).clamp(1.8, 5.0);
        (0..=steps)
            .map(|step| {
                let frame = (u64::from(step) * u64::from(frames) / u64::from(steps)) as u32;
                let t = frame as f32 / 60.;
                let life = frame as f32 / frames.max(1) as f32;
                let grow = (life * 5.).min(1.);
                let fade = ((1. - life) * 1.6).clamp(0., 1.);
                let multiplier =
                    |i: usize| p.get(self.secondary + i).map_or(1., |c| c.sample(t)[0]);
                let rgb = multiplier(0);
                let mut color = Vec4::from(p[6].sample(t))
                    * Vec4::from(p[7].sample(0.))
                    * Vec4::from(p[8].sample(t))
                    * Vec4::new(rgb, rgb, rgb, multiplier(1));
                color.w *= fade;
                Key {
                    frame,
                    position: (vector(origin) * scale).to_array(),
                    rotation: [0., 0., 0.],
                    scale: [
                        width_base * scale * (0.8 + 0.4 * grow),
                        height_base * scale * grow.max(0.25),
                        width_base * scale * (0.8 + 0.4 * grow),
                    ],
                    color: hdr_rgba8(color),
                    uv: [0., (life * 2.).fract()],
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
        let max_dim = effect.max_texture_dim.unwrap_or(0);
        let unit_scale = out.index.units_per_source_unit * effect.scale.unwrap_or(1.);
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
                if !matches!(renderer, 600 | 603 | 604 | 605 | 606) {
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
                let selector = u16::try_from(paths.len())
                    .map_err(|_| Error::Invalid("too many particle layers".into()))?;
                let name = format!("fx{selector}");

                let (texture, blend, orientation, mesh_bytes, keys, wrap) = match renderer {
                    600 | 603 => {
                        let sprite = Sprite::read(&fx, action)?;
                        if sprite.p.iter().any(|c| c.mode == 6) {
                            out.index.notes.push(format!(
                                "FXR {id} config {config} uses normalized tangent lengths for angle curves"
                            ));
                        }
                        let tex_id = sprite.p[0].sample(0.)[0] as u32;
                        let blend = decode_blend(
                            sprite.p[1].sample(0.)[0] as i32,
                            id,
                            config,
                            &mut out.index.notes,
                        );
                        let keys = sprite.keys(frames, emitter.origin, unit_scale);
                        (
                            tex_id,
                            blend,
                            Orientation::Camera,
                            quad(sprite.tile_size(), &name)?,
                            keys,
                            false,
                        )
                    }
                    604 => {
                        let oriented = OrientedQuad::read(&fx, action)?;
                        let blend = decode_blend(
                            oriented.p[0].sample(0.)[0] as i32,
                            id,
                            config,
                            &mut out.index.notes,
                        );
                        let keys = oriented.keys(frames, emitter.origin, unit_scale);
                        (
                            oriented.texture,
                            blend,
                            oriented.orientation(),
                            quad(oriented.tile_size(), &name)?,
                            keys,
                            false,
                        )
                    }
                    605 => {
                        let me = MeshEffect::read(&fx, action)?;
                        let flver_name = format!("s{:05}.flver", me.model_id);
                        let (mesh_bytes, fallback_tex) =
                            flver_particle_mesh(files.get(&flver_name)?, &name)?;
                        let blend = decode_blend(
                            me.p[13].sample(0.)[0] as i32,
                            id,
                            config,
                            &mut out.index.notes,
                        );
                        let keys = me.keys(frames, emitter.origin, unit_scale);
                        let source = resolve_texture(
                            effect,
                            textures,
                            me.model_id,
                            fallback_tex
                                .as_deref()
                                .filter(|name| textures.lookup(name).is_some())
                                .or(Some("s10011_a")),
                        );
                        let atlas = textures.atlas_capped(&source, max_dim, out)?;
                        let material = mrl::EffectMaterial {
                            name: &name,
                            atlas: atlas.clone(),
                            wrap: true,
                            cull: mrl::EffectCull::None,
                            color: [1.; 4],
                            emission: [0.; 3],
                        };
                        out.push(&name, arc::MATERIAL, gu(mrl::encode_effects(&[material]))?);
                        let mesh = out.push(&name, arc::MODEL, mesh_bytes);
                        let efl = template.emit_oriented(
                            &mesh,
                            blend,
                            Orientation::World,
                            emitter.count,
                            emitter.delay,
                            &keys,
                        )?;
                        let path = out.push(&format!("e{selector}"), particle::EFL, efl);
                        paths.push(path.clone());
                        out.index.effects.push(Layer {
                            id,
                            config,
                            renderer,
                            texture: me.model_id,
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
                        continue;
                    }
                    606 => {
                        let beam = BeamPillar::read(&fx, action)?;
                        let blend = decode_blend(
                            beam.p[1].sample(0.)[0] as i32,
                            id,
                            config,
                            &mut out.index.notes,
                        );
                        let keys = beam.keys(frames, emitter.origin, unit_scale);
                        (
                            beam.texture,
                            blend,
                            Orientation::World,
                            cross_pillar(Vec2::ONE, &name)?,
                            keys,
                            true,
                        )
                    }
                    _ => unreachable!(),
                };

                let source = resolve_texture(effect, textures, texture, None);
                let atlas = textures.atlas_capped(&source, max_dim, out)?;
                let material = mrl::EffectMaterial {
                    name: &name,
                    atlas: atlas.clone(),
                    wrap,
                    cull: mrl::EffectCull::None,
                    color: [1.; 4],
                    emission: [0.; 3],
                };
                out.push(&name, arc::MATERIAL, gu(mrl::encode_effects(&[material]))?);
                let mesh = out.push(&name, arc::MODEL, mesh_bytes);
                let efl = template.emit_oriented(
                    &mesh,
                    blend,
                    orientation,
                    emitter.count,
                    emitter.delay,
                    &keys,
                )?;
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
