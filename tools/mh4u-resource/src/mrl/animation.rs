//! MH4U v0x20 material tracks. Decode only on request: e.g. stage UV
//! animations use a much smaller subset of the same container.
use super::{CB_MATERIAL_CONSTANT, CB_MATERIAL_STD, MrlMaterial, TEX_SLOT_ALBEDO, TEX_SLOT_SPHERE};
use crate::{f32_le, u32_le};
use anyhow::{Result, bail, ensure};
use mhgu_resource::mrl::animation::{Interpolation, UvSet};

#[derive(Clone, Copy, Debug)]
pub enum Color {
    Constant,
    Diffuse,
    Specular,
    Reflect,
    Emission,
    Albedo,
}

#[derive(Debug)]
pub enum Track {
    Color(Color, Interpolation, Vec<(u32, [f32; 4])>),
    Uv {
        set: UvSet,
        interpolation: Interpolation,
        keys: Vec<(u32, [f32; 5])>,
    },
    /// 1-based texture IDs, zero for a null binding.
    Texture {
        sphere: bool,
        keys: Vec<(u32, u32)>,
    },
}

#[derive(Debug)]
pub struct Animation {
    pub name: u32,
    pub duration: u32,
    pub looping: bool,
    pub auto_play: bool,
    pub tracks: Vec<Track>,
}

fn keys<const N: usize>(data: &[u8], count: usize) -> Result<Vec<(u32, [f32; N])>> {
    let mut result = Vec::new();
    for i in 0..count {
        let start = 12 + i * (N + 1) * 4;
        let mut values = [0.; N];
        for (j, v) in values.iter_mut().enumerate() {
            *v = f32_le(data, start + 4 + j * 4)?;
            ensure!(v.is_finite(), "non-finite MRL key");
        }
        result.push((u32_le(data, start)?, values));
    }
    Ok(result)
}

fn track(data: &[u8]) -> Result<Track> {
    let buffer = u32_le(data, 0)?;
    let flags = u32_le(data, 4)?;
    let count = (flags >> 8) as usize;
    ensure!((1..=255).contains(&count), "invalid MRL key count");
    if flags & 255 == 3 {
        ensure!(
            matches!(buffer, TEX_SLOT_ALBEDO | TEX_SLOT_SPHERE),
            "unknown MRL texture channel"
        );
        let mut keys = Vec::new();
        for i in 0..count {
            keys.push((u32_le(data, 8 + 8 * i)?, u32_le(data, 12 + 8 * i)?));
        }
        return Ok(Track::Texture {
            sphere: buffer == TEX_SLOT_SPHERE,
            keys,
        });
    }
    let interpolation = match (flags >> 4) & 15 {
        0 => Interpolation::Step,
        1 => Interpolation::Linear,
        2 => Interpolation::Curve,
        other => bail!("unknown MRL interpolation {other}"),
    };
    let var = u32_le(data, 8)?;
    // CBMaterialStd and CBMaterialConstant use different layouts, even
    // for their first vector. Keep the alpha until the GU shader is known.
    let color = match (buffer, flags & 15, var) {
        (CB_MATERIAL_CONSTANT, 1, 0x4a40_0c01) => Color::Constant,
        (CB_MATERIAL_STD, 1, 0x4980_0c01) => Color::Emission,
        (CB_MATERIAL_STD, 1, 0x4980_4c01) => Color::Diffuse,
        (CB_MATERIAL_STD, 1, 0x4980_8c01) => Color::Specular,
        (CB_MATERIAL_STD, 1, 0x4980_cc01) => Color::Reflect,
        (CB_MATERIAL_STD, 1, 0x4981_4c01) => Color::Albedo,
        (0x6c80_1109, 6, 0x4240_0d01 | 0x4240_8d01) => {
            return Ok(Track::Uv {
                set: if var == 0x4240_0d01 {
                    UvSet::First
                } else {
                    UvSet::Second
                },
                interpolation,
                keys: keys(data, count)?,
            });
        }
        _ => bail!("unknown MRL track {buffer:#x}/{flags:#x}/{var:#x}"),
    };
    Ok(Track::Color(color, interpolation, keys(data, count)?))
}

impl MrlMaterial {
    pub fn animations(&self) -> Result<Vec<Animation>> {
        let data = &self.animation;
        if data.is_empty() {
            return Ok(Vec::new());
        }
        let mut animations = Vec::new();
        for index in 0..u32_le(data, 0)? as usize {
            let entry = u32_le(data, 4 + index * 4)? as usize;
            let flags = u32_le(data, entry + 4)?;
            let count = ((flags >> 2) & 0xffff) as usize;
            let buffers = u32_le(data, entry + 8)? as usize;
            ensure!(
                buffers + ((flags >> 18) * 4) as usize <= data.len(),
                "short MRL buffer list"
            );
            let mut tracks = Vec::new();
            for i in 0..count {
                let pos = u32_le(data, entry + 16 + 4 * i)? as usize;
                ensure!(pos < data.len(), "invalid MRL track offset");
                tracks.push(track(&data[pos..])?);
            }
            animations.push(Animation {
                name: u32_le(data, entry + 12)?,
                duration: u32_le(data, entry)?,
                looping: flags & 1 != 0,
                // 6384FC and 638728 initialize up to four active slots.
                auto_play: flags & 2 != 0,
                tracks,
            });
        }
        Ok(animations)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_reflection_curves_and_secondary_uv() -> Result<()> {
        fn words(data: &[u32]) -> Vec<u8> {
            data.iter().flat_map(|x| x.to_le_bytes()).collect()
        }

        let reflection = words(&[CB_MATERIAL_STD, 0x111, 0x4980_cc01, 15, 0, 0, 0, 0]);
        assert!(matches!(
            track(&reflection)?,
            Track::Color(Color::Reflect, Interpolation::Linear, _)
        ));
        let curve = words(&[CB_MATERIAL_CONSTANT, 0x121, 0x4a40_0c01, 30, 0, 0, 0, 0]);
        assert!(matches!(
            track(&curve)?,
            Track::Color(Color::Constant, Interpolation::Curve, _)
        ));
        let mut uv = words(&[0x6c80_1109, 0x116, 0x4240_8d01, 60, 0, 0, 0, 0, 0]);
        assert!(matches!(
            track(&uv)?,
            Track::Uv {
                set: UvSet::Second,
                interpolation: Interpolation::Linear,
                ..
            }
        ));
        uv[4] = 0x36;
        assert!(track(&uv).is_err());
        uv[4] = 0x26;
        assert!(matches!(
            track(&uv)?,
            Track::Uv {
                interpolation: Interpolation::Curve,
                ..
            }
        ));
        uv[8] = 0;
        assert!(track(&uv).is_err());
        Ok(())
    }

    #[test]
    fn texture_keys_have_no_variable_word() {
        let data: Vec<_> = [TEX_SLOT_ALBEDO, 0x103, 0, 8]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect();
        let Track::Texture { sphere, keys } = track(&data).unwrap() else {
            panic!()
        };
        assert!(!sphere);
        assert_eq!(keys, [(0, 8)]);
        assert!(track(&data[..15]).is_err());
    }
}
