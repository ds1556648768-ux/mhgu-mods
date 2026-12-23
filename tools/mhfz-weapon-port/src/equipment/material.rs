//! Convert weapon object controllers separately from the emitter bank.
//! A draw and its translucent overlay can reference the same FMOD material.
use crate::read;
use anyhow::{Context, Result, ensure};
use mhfz_resource::{fmod::Fmod, image, model, pac};
use mhgu_resource::{
    arc::{self, Asset},
    mrl::{
        self, SkinBlend,
        animation::{self, Animation, Interpolation::Linear, Track, UvSet},
    },
    tex,
};
use std::{collections::BTreeMap, path::Path};

pub(super) struct Templates {
    skin: Vec<u8>,
    unlit: Vec<u8>,
}

impl Templates {
    pub fn read(root: &Path) -> Result<Self> {
        let get = |path: &str, name: &str| {
            let data = read(&root.join(path))?;
            arc::entries(&data)?
                .iter()
                .find(|e| e.kind == arc::MATERIAL && e.name == name)
                .with_context(|| format!("missing {name} in {path}"))?
                .unpack()
        };
        Ok(Self {
            skin: get("weapon/w00/005.arc", r"weapon\w00\two005\two005")?,
            unlit: get("stage/m02d/a00.arc", r"stage\m02d\m02a00d\m02a00d")?,
        })
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Style {
    blend: Option<SkinBlend>,
    invert_alpha: bool,
    pulse: Option<(u32, f32, f32)>,
    scroll: Option<(u32, [f32; 2])>,
}

impl Style {
    pub fn overlay(&self) -> bool {
        self.blend.is_some()
    }

    pub fn read(model: &Fmod<'_>, index: usize, controllers: &[(u16, &[u8; 180])]) -> Result<Self> {
        let mut style = Self::default();
        let mut blend = model
            .rendering_block(index)?
            .map(|r| (r.words[11], r.words[12]));
        // 819467BE selects the first matching object controller and applies
        // the blend override in 81F81F7E. 14 leaves the FMOD setting alone.
        for &(id, b) in controllers
            .iter()
            .filter(|(_, b)| usize::from(b[13]) == index)
        {
            let signed = |at: usize| i16::from_le_bytes([b[at], b[at + 1]]);
            // Inactive visibility (alpha test 255) belongs to the
            // equipment manifest's draw-group binding.
            if b[145] == 255 {
                continue;
            }
            ensure!(
                matches!(b[12], 0 | 3),
                "unsupported material condition in row {id}"
            );
            match b[120] {
                2 => blend = Some((2, 1)),
                4 => blend = Some((2, 3)),
                14 => (),
                mode => anyhow::bail!("unsupported material blend {mode} in row {id}"),
            }
            if signed(140) != 0 && signed(142) > 0 {
                ensure!(
                    signed(140) == -1 && b[144] != 0 && b[12] == 0,
                    "unsupported opacity curve {id}"
                );
                style.pulse = Some((
                    signed(142) as u32,
                    f32::from(signed(136)) / 255.,
                    f32::from(signed(138)) / 255.,
                ));
            }
            if signed(154) != 0 && signed(152) > 0 {
                ensure!(signed(154) == 1 && b[12] == 3, "unsupported UV curve {id}");
                let ticks = signed(152) as u32;
                let delta = [signed(148), signed(150)].map(|n| {
                    if n == 0 {
                        0.
                    } else {
                        ticks as f32 / f32::from(n)
                    }
                });
                style.scroll = Some((ticks, delta));
            }
        }
        style.blend = match blend {
            None => None,
            Some((2, 3)) => Some(SkinBlend::Alpha),
            Some((2, 1)) => Some(SkinBlend::AddAlpha),
            Some((3, 1)) => {
                style.invert_alpha = true;
                Some(SkinBlend::AddAlpha)
            }
            _ => anyhow::bail!("unmapped weapon object {index} blend {blend:?}"),
        };
        Ok(style)
    }

    fn clips(&self) -> Vec<Animation> {
        if let Some((half, a, b)) = self.pulse {
            return vec![Animation {
                name: 0,
                duration: 2 * half,
                looping: true,
                auto_play: true,
                tracks: vec![Track::Transparency(
                    Linear,
                    vec![(0, a), (half, b), (2 * half, a)],
                )],
            }];
        }
        if let Some((ticks, [u, v])) = self.scroll {
            let identity = [0., 0., 1., 1., 0.];
            let clip = |duration, keys| Animation {
                name: 0,
                duration,
                looping: false,
                auto_play: false,
                tracks: vec![Track::Uv {
                    set: UvSet::First,
                    interpolation: Linear,
                    keys,
                }],
            };
            return vec![
                clip(1, vec![(0, identity)]),
                clip(ticks, vec![(0, identity), (ticks, [u, v, 1., 1., 0.])]),
            ];
        }
        vec![]
    }
}

#[derive(Default)]
pub(super) struct Materials {
    rows: Vec<(mrl::Material, Style, [f32; 4])>,
    textures: Vec<Vec<u8>>,
    images: BTreeMap<(u16, u32, bool), (usize, bool)>,
}

impl Materials {
    pub fn add(
        &mut self,
        model: &Fmod<'_>,
        images: &[u8],
        source: u16,
        index: u32,
        style: &Style,
    ) -> Result<u32> {
        let mat = model
            .materials()
            .nth(index as usize)
            .context("missing weapon material")?;
        let [texture] = mat.texture_indices.as_slice() else {
            anyhow::bail!("expected one weapon albedo");
        };
        let binding = model
            .textures()
            .nth(*texture as usize)
            .context("missing weapon texture")?;
        let id = binding.image_id;
        let key = (source, id, style.invert_alpha);
        let (albedo, cutout) = if let Some(&entry) = self.images.get(&key) {
            entry
        } else {
            let mut img = image::decode(&pac::member(images, id as usize)?)?;
            ensure!(
                (img.width, img.height) == (binding.width, binding.height),
                "weapon texture dimensions"
            );
            if style.invert_alpha {
                // The shield's INV_SRC_ALPHA + ONE uses a separate atlas.
                for a in img.rgba.iter_mut().skip(3).step_by(4) {
                    *a = 255 - *a;
                }
            }
            let entry = (
                self.textures.len(),
                img.rgba.chunks_exact(4).any(|p| p[3] != 255),
            );
            self.textures
                .push(tex::rgba8(img.width, img.height, &img.rgba)?);
            self.images.insert(key, entry);
            entry
        };
        let slot = self.rows.len();
        self.rows.push((
            mrl::Material {
                name: model::material_name(slot),
                albedo,
                cutout,
            },
            *style,
            mat.diffuse_rgba(),
        ));
        Ok(slot.try_into()?)
    }

    pub fn encode(self, name: &str, templates: &Templates) -> Result<(Vec<Asset>, Vec<String>)> {
        let specular = self.textures.len();
        let mut assets = Vec::new();
        let mut paths = Vec::new();
        for (id, data) in self
            .textures
            .into_iter()
            .chain([tex::rgba8(1, 1, &[0, 0, 0, 255])?])
            .enumerate()
        {
            let path = format!("{name}_t{id}");
            paths.push(path.clone());
            assets.push(Asset {
                name: path,
                kind: arc::TEXTURE,
                data,
            });
        }
        let mut maps = mrl::SkinMaps::new(&templates.skin);
        let mut blends = BTreeMap::new();
        let mut animations = Vec::new();
        let mut rows = Vec::new();
        for (i, (mat, style, color)) in self.rows.into_iter().enumerate() {
            let slot = i as u32;
            if let Some(blend) = style.blend {
                blends.insert(slot, blend);
                maps.unlit.insert(
                    slot,
                    mrl::UnlitSkin {
                        uv_anim: mrl::StageUvAnim::None,
                        color,
                        double_sided: true,
                        depth_bias: 0,
                    },
                );
                let clips = style.clips();
                if !clips.is_empty() {
                    animations.push((i, clips));
                }
            } else {
                maps.diffuse.insert(slot, color);
            }
            rows.push(mat);
        }
        let mut data = mrl::encode_skin_with_maps(
            &templates.skin,
            &paths,
            &rows,
            specular,
            &blends,
            Some(&templates.unlit),
            Some(&maps),
        )?;
        for (i, clips) in animations {
            animation::attach(&mut data, i, 0, &clips)?;
        }
        assets.push(Asset {
            name: name.to_owned(),
            kind: arc::MATERIAL,
            data,
        });
        Ok((assets, rows.into_iter().map(|m| m.name).collect()))
    }
}
