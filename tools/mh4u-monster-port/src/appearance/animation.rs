//! Translate LtShaderPackage tracks to the selected GU skin permutation.
use anyhow::{Context, Result};
use mh4u_resource::mrl::{
    MrlFile, MrlMaterial,
    animation::{Animation as Clip, Color, Track as Source},
};
use mhgu_resource::mrl::{
    Material, SkinMaps,
    animation::{Animation, Channel, Texture, Track, attach},
};
use std::collections::BTreeMap;

pub(super) fn bind(
    out: &mut Vec<u8>,
    materials: &[Material],
    source: &MrlFile,
    textures: &BTreeMap<String, usize>,
    maps: &SkinMaps<'_>,
    animations: Vec<(&MrlMaterial, Vec<Clip>)>,
) -> Result<()> {
    anyhow::ensure!(
        materials.len() == animations.len(),
        "material and animation counts differ"
    );
    for (index, (material, (original, animations))) in materials.iter().zip(animations).enumerate()
    {
        let mut clips = Vec::new();
        for clip in animations {
            let mut tracks = Vec::new();
            for src in clip.tracks {
                match src {
                    Source::Color(color, interpolation, mut keys) => {
                        let channel = match color {
                            Color::Constant => Channel::Constant,
                            Color::Diffuse => {
                                // GU em049_00 has separate float3 diffuse and float1 alpha tracks.
                                tracks.push(Track::Transparency(
                                    interpolation,
                                    keys.iter().map(|(t, c)| (*t, c[3])).collect(),
                                ));
                                Channel::Diffuse
                            }
                            Color::Emission => Channel::Emission,
                            Color::Albedo => Channel::Albedo,
                            Color::Reflect => Channel::Reflect,
                            Color::Specular => {
                                // The fourth 4U component scales RGB. The GU property has
                                // only three components; keep the shader's gloss exponent.
                                for (_, value) in &mut keys {
                                    let strength = value[3];
                                    for x in &mut value[..3] {
                                        *x *= strength;
                                    }
                                }
                                Channel::Specular
                            }
                        };
                        tracks.push(Track::Color(channel, interpolation, keys));
                    }
                    Source::Uv {
                        set,
                        interpolation,
                        mut keys,
                    } => {
                        for (_, value) in &mut keys {
                            value[1] = -value[1]; // V was inverted when converting the model.
                        }
                        tracks.push(Track::Uv {
                            set,
                            interpolation,
                            keys,
                        });
                    }
                    Source::Texture { sphere, mut keys } => {
                        for (_, id) in &mut keys {
                            if *id == 0 {
                                continue;
                            }
                            let texture = source
                                .textures
                                .get(*id as usize - 1)
                                .context("bad animated texture index")?;
                            *id = (1 + textures
                                .get(&texture.path)
                                .context("unmapped animated texture")?)
                            .try_into()?;
                        }
                        if !sphere && maps.specular.get(&(index as u32)) == Some(&material.albedo) {
                            tracks.push(Track::Texture(Texture::Specular, keys.clone()));
                        }
                        let binding = if !sphere {
                            Texture::Albedo
                        } else if maps.secondary_albedo.contains_key(&(index as u32)) {
                            Texture::SecondaryAlbedo
                        } else {
                            Texture::Sphere
                        };
                        tracks.push(Track::Texture(binding, keys));
                    }
                }
            }
            clips.push(Animation {
                duration: clip.duration,
                name: clip.name,
                looping: clip.looping,
                auto_play: clip.auto_play,
                tracks,
            });
        }
        attach(out, index, original.group, &clips)
            .with_context(|| format!("material animation {}", material.name))?;
    }
    Ok(())
}
