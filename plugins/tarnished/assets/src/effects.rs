use crate::{
    Gravity, asset,
    motion::{PULL_FRAMES, attack_frame},
    template,
};
use anyhow::Result;
use glam::{Vec2, Vec3, vec2};
use mhgu_resource::{
    arc::{self, Asset},
    model::{self, MeshGroup, Vertex},
    mrl,
    particle::{self, Blend, Key, Template},
    tex,
};
use std::{fs, path::Path};

fn sprite(name: &str, f: impl Fn(Vec2) -> f32, assets: &mut Vec<Asset>) -> Result<String> {
    let path = format!(r"effect\tarnished\{name}");
    let mut rgba = vec![];
    for y in 0..128 {
        for x in 0..128 {
            let p = (vec2(x as f32, y as f32) - Vec2::splat(63.5)) / 64.;
            let taper = ((1. - p.length()) * 10.).clamp(0., 1.);
            let v = (255. * f(p).clamp(0., 1.) * taper).round() as u8;
            rgba.extend([v; 4]);
        }
    }
    let mat = mrl::EffectMaterial {
        name,
        atlas: path.clone(),
        wrap: false,
        cull: mrl::EffectCull::None,
        color: [1.; 4],
        emission: [0.; 3],
    };
    let quad = MeshGroup {
        vertices: [Vec2::ZERO, Vec2::Y, Vec2::X, Vec2::ONE]
            .into_iter()
            .map(|uv| Vertex {
                position: Vec3::new(uv.x - 0.5, 0.5 - uv.y, 0.),
                normal: Vec3::Z,
                uv,
                tangent: Vec3::X,
                bitangent: Vec3::NEG_Y,
                bones: [0; 4],
                weights: [1., 0., 0., 0.],
            })
            .collect(),
        strips: [(0, vec![0, 1, 2, 3])].into(),
    };
    assets.push(asset(
        &path,
        arc::TEXTURE,
        tex::rgba8_unmipped(128, 128, &rgba)?,
    ));
    assets.push(asset(&path, arc::MATERIAL, mrl::encode_effects(&[mat])?));
    assets.push(asset(
        &path,
        arc::MODEL,
        model::particle_mesh(&quad, &[name.into()], None)?,
    ));
    Ok(path)
}

fn key(frame: u32, diameter: f32, aspect: f32, angle: f32, color: [u8; 4]) -> Key {
    Key {
        frame,
        position: [0.; 3],
        rotation: [0., 0., angle],
        scale: [diameter, diameter * aspect, 1.],
        color,
        uv: [0.; 2],
    }
}

pub fn bake(root: &Path, output: &Path, assets: &mut Vec<Asset>, gravity: Gravity) -> Result<()> {
    let name = r"effect\pl\w00\w00_000";
    let pel = template(
        root,
        "player/quest/w00.arc",
        particle::PEL,
        r"effect\pel\pl\w00_000",
    )?;
    let efl = template(root, "player/quest/w00.arc", particle::EFL, name)?;
    let base = Template::read(&pel, name, &efl)?;
    // The bright edge lies inside the sprite. Match its width to each hit sphere.
    const EDGE: f32 = 0.80;
    let pull = gravity.pull * 2. / EDGE;
    let shock = gravity.shock * 2. / EDGE;
    let lead = u32::from(attack_frame(4));
    let contraction = u32::from(attack_frame(PULL_FRAMES));
    let ring = sprite(
        "vortex",
        |p| {
            let a = p.y.atan2(p.x);
            let d = p.length() - EDGE - 0.015 * (13. * a).sin() - 0.019 * (19. * a).sin();
            let rays = (a * 26. + p.length() * 3.).cos().powi(8);
            (-45. * d.abs()).exp() + (0.5 + 0.44 * rays) * (-8. * d.abs()).exp()
        },
        assets,
    )?;
    let star = sprite(
        "star",
        |p| {
            let radial = (-3.6 * p.length()).exp();
            radial + (-70. * (p.x * p.y).abs()).exp() * (1. - p.length())
        },
        assets,
    )?;
    let mut paths = vec![];
    let mut routes = Vec::new();
    let mut route = |layers: &[(&str, u32, [Key; 3])]| -> Result<()> {
        routes.extend((paths.len() as u16).to_le_bytes());
        routes.extend((layers.len() as u16).to_le_bytes());
        for &(mesh, delay, keys) in layers {
            let path = format!(r"effect\tarnished\e{}", paths.len());
            assets.push(asset(
                &path,
                particle::EFL,
                base.emit(mesh, Blend::Add, 1, delay, &keys)?,
            ));
            paths.push(path);
        }
        Ok(())
    };
    const CLEAR: [u8; 4] = [0; 4];
    const CORE: [u8; 4] = [237, 215, 255, 235];
    const PURPLE: [u8; 4] = [167, 92, 255, 200];
    const GOLD: [u8; 4] = [255, 204, 128, 154];
    // The first route follows the blades. The other two remain at the cast position.
    route(&[
        (
            &star,
            0,
            [
                key(0, 30., 1., 0., CLEAR),
                key(6, 110., 1., 0.4, CORE),
                key(28, 45., 1., 1.6, CLEAR),
            ],
        ),
        (
            &ring,
            0,
            [
                key(0, 68., 1., 0., PURPLE),
                key(12, 32., 1., 1., CORE),
                key(20, 12., 1., 2., CLEAR),
            ],
        ),
    ])?;
    route(&[
        (
            &ring,
            0,
            [
                key(0, pull * 1.06, 0.4, 0., CLEAR),
                key(lead, pull, 0.4, 0., PURPLE),
                key(lead + contraction, 25., 0.5, 0., CLEAR),
            ],
        ),
        (
            &ring,
            lead,
            [
                key(0, pull * 0.78, 0.45, 0., CLEAR),
                key(3, pull * 0.70, 0.45, 0., PURPLE),
                key(contraction, 40., 0.5, 0., CLEAR),
            ],
        ),
        (
            &star,
            0,
            [
                key(0, 60., 1., 0., CLEAR),
                key(5, 330., 0.5, 0., CORE),
                key(18, 150., 1., 0., CLEAR),
            ],
        ),
    ])?;
    route(&[
        (
            &star,
            0,
            [
                key(0, 85., 1., 0., GOLD),
                key(3, 380., 1., 0.1, CORE),
                key(17, 235., 1., 0.3, CLEAR),
            ],
        ),
        (
            &ring,
            0,
            [
                key(0, 65., 0.4, 0., CORE),
                key(4, shock, 0.37, 0., PURPLE),
                key(23, shock * 1.05, 0.33, 0., CLEAR),
            ],
        ),
        (
            &ring,
            4,
            [
                key(0, 50., 0.5, 0., CORE),
                key(7, shock * 0.65, 0.5, 0., GOLD),
                key(18, shock, 0.5, 0., CLEAR),
            ],
        ),
    ])?;
    assets.push(asset(
        r"effect\pel\tarnished\starscourge",
        particle::PEL,
        base.list(&paths)?,
    ));
    fs::write(output.join("routes.bin"), routes)?;
    Ok(())
}
