//! Named rMaterial animation slots for GU skinned models.
use super::{ALBEDO, CB_MATERIAL_HASH, GLOBALS, SPECULAR, SPHERE, word};
use crate::binary::Fields;
use anyhow::{Context, Result, ensure};

pub struct Animation {
    pub name: u32,
    pub duration: u32,
    pub looping: bool,
    pub auto_play: bool,
    pub tracks: Vec<Track>,
}

/// High nibble of the first key descriptor byte. Keep the source
/// interpolation instead of flattening curves into linear segments.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Interpolation {
    Step = 0,
    Linear = 1,
    Curve = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UvSet {
    First,
    Second,
}

pub enum Channel {
    Constant,
    Diffuse,
    Emission,
    Specular,
    Reflect,
    Albedo,
}

pub enum Texture {
    Albedo,
    SecondaryAlbedo,
    Sphere,
    Specular,
}

pub enum Track {
    Color(Channel, Interpolation, Vec<(u32, [f32; 4])>),
    Transparency(Interpolation, Vec<(u32, f32)>),
    Uv {
        set: UvSet,
        interpolation: Interpolation,
        keys: Vec<(u32, [f32; 5])>,
    },
    Texture(Texture, Vec<(u32, u32)>),
}

impl Track {
    fn target(&self) -> (u32, Option<u32>) {
        // GU AppShaderPackage, e.g. em069_00 (constant and emission),
        // em049_00 (diffuse and transparency) and em003_00 (specular).
        match self {
            Self::Color(Channel::Constant, ..) => (GLOBALS, Some(0x5b43_4c01)),
            Self::Color(Channel::Emission, ..) => (GLOBALS, Some(0x5b43_0801)),
            Self::Color(Channel::Specular, ..) => (GLOBALS, Some(0x5b42_c801)),
            Self::Color(Channel::Albedo, ..) => (GLOBALS, Some(0x5b40_1801)),
            Self::Color(Channel::Diffuse, ..) => (CB_MATERIAL_HASH, Some(0x8500_0801)),
            // GU em003_00 uses both the reflect vector and the second UV matrix.
            Self::Color(Channel::Reflect, ..) => (CB_MATERIAL_HASH, Some(0x8500_4801)),
            Self::Transparency(..) => (CB_MATERIAL_HASH, Some(super::ANIM_TARGET_DIFFUSE_ALPHA)),
            Self::Uv {
                set: UvSet::First, ..
            } => (CB_MATERIAL_HASH, Some(super::UV_ANIM_TARGET_UV0)),
            Self::Uv {
                set: UvSet::Second, ..
            } => (CB_MATERIAL_HASH, Some(0x8501_0d01)),
            Self::Texture(Texture::Albedo, _) => (ALBEDO, None),
            Self::Texture(Texture::SecondaryAlbedo, _) => (super::ALBEDO2, None),
            Self::Texture(Texture::Sphere, _) => (SPHERE, None),
            Self::Texture(Texture::Specular, _) => (SPECULAR, None),
        }
    }

    fn write(&self, out: &mut Vec<u8>, textures: u32) -> Result<()> {
        let (binding, variable) = self.target();
        let (kind, interpolation, count) = match self {
            Self::Color(_, mode, keys) => (1, *mode, keys.len()),
            Self::Transparency(mode, keys) => (0, *mode, keys.len()),
            Self::Uv {
                interpolation,
                keys,
                ..
            } => (6, *interpolation, keys.len()),
            Self::Texture(_, keys) => (3, Interpolation::Step, keys.len()),
        };
        ensure!(
            (1..=255).contains(&count),
            "bad material animation key count"
        );
        out.u32(binding);
        out.u32(kind | (interpolation as u32) << 4 | (count as u32) << 8);
        if let Some(var) = variable {
            out.u32(var);
        }
        // Duration controls playback, not the key range. Retail em003_00
        // interpolates a 15-frame clip with keys at 0, 15 and 150.
        let mut previous = None;
        let mut key = |frame, values: &[f32]| -> Result<()> {
            ensure!(previous.is_none_or(|p| frame > p), "bad material key time");
            ensure!(
                values.iter().all(|v| v.is_finite()),
                "non-finite material key"
            );
            previous = Some(frame);
            out.u32(frame);
            out.floats(values.iter().copied());
            Ok(())
        };
        match self {
            Self::Color(_, _, keys) => {
                for (frame, value) in keys {
                    key(*frame, value)?;
                }
            }
            Self::Transparency(_, keys) => {
                for (frame, value) in keys {
                    key(*frame, &[*value])?;
                }
            }
            Self::Uv { keys, .. } => {
                for (frame, value) in keys {
                    key(*frame, value)?;
                }
            }
            Self::Texture(_, keys) => {
                for &(frame, id) in keys {
                    ensure!(
                        id <= textures && previous.is_none_or(|p| frame > p),
                        "invalid material texture key"
                    );
                    previous = Some(frame);
                    out.u32(frame);
                    out.u32(id);
                }
            }
        }
        Ok(())
    }
}

/// Keep the material group's identity even on rows without animations.
/// All entry, buffer-list and track offsets are relative to this row's animation block.
pub fn attach(mrl: &mut Vec<u8>, index: usize, group: u8, animations: &[Animation]) -> Result<()> {
    ensure!(index < word(mrl, 8)? as usize, "unknown MRL material");
    let row = word(mrl, 24)? as usize + index * 60;
    let params = word(mrl, row + 24)?;
    let start = word(mrl, row + 52)? as usize;
    let textures = word(mrl, 12)?;
    ensure!(
        word(mrl, row + 48)? == 0 && word(mrl, row + 56)? == 0,
        "material {index} already animated"
    );
    let commands = mrl
        .get(start..start + 12 * (params & 4095) as usize)
        .context("short MRL commands")?;
    ensure!(
        animations.iter().filter(|a| a.auto_play).count() <= 4,
        "too many autoplay slots"
    );
    let mut out = vec![0; 4 + animations.len() * 4];
    out.patch(0, animations.len().try_into()?);
    for (i, animation) in animations.iter().enumerate() {
        let entry = out.len();
        out.patch(4 + i * 4, entry.try_into()?);
        let n = animation.tracks.len();
        ensure!(
            // Empty named clips are valid resets (e.g. GU em083_04).
            n <= 65535 && animation.duration > 0,
            "invalid material animation"
        );
        let mut buffers = Vec::new();
        for track in &animation.tracks {
            let (binding, variable) = track.target();
            let kind = if variable.is_some() { 1 } else { 3 };
            ensure!(
                commands
                    .chunks_exact(12)
                    .any(|p| p[0] & 15 == kind && p[8..] == binding.to_le_bytes()),
                "animation channel {binding:#x} is not bound on material {index}"
            );
            if variable.is_some() && !buffers.contains(&binding) {
                buffers.push(binding);
            }
        }
        let flags = u32::from(animation.looping)
            | (u32::from(animation.auto_play) << 1)
            | ((n as u32) << 2)
            | ((buffers.len() as u32) << 18);
        out.u32(animation.duration);
        out.u32(flags);
        let cb_start = entry + 16 + 4 * n;
        out.u32(if buffers.is_empty() {
            0
        } else {
            cb_start.try_into()?
        });
        out.u32(animation.name);
        out.resize(cb_start, 0);
        for cb in buffers {
            out.u32(cb);
        }
        for (j, track) in animation.tracks.iter().enumerate() {
            out.patch(entry + 16 + j * 4, out.len().try_into()?);
            track.write(&mut out, textures)?;
        }
    }
    mrl.patch(row + 24, (params & !(255 << 21)) | (u32::from(group) << 21));
    if !animations.is_empty() {
        mrl.align(16);
        mrl.patch(row + 48, out.len().try_into()?);
        mrl.patch(row + 56, mrl.len().try_into()?);
        mrl.extend(out);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserve_curve_mode_trailing_keys_and_empty_clips() -> Result<()> {
        // One material with one bound global buffer. All offsets in the
        // animation directory below are relative to this material's block.
        let mut mrl = vec![0; 28 + 60 + 12];
        mrl.patch(8, 1);
        mrl.patch(24, 28);
        mrl.patch(28 + 24, 1);
        mrl.patch(28 + 52, 88);
        mrl.patch(88, 1);
        mrl.patch(96, GLOBALS);
        let empty = Animation {
            duration: 1,
            name: 11,
            looping: true,
            auto_play: false,
            tracks: vec![],
        };
        let curve = Animation {
            duration: 15,
            name: 12,
            looping: false,
            auto_play: true,
            tracks: vec![Track::Color(
                Channel::Emission,
                Interpolation::Curve,
                vec![(0, [0.; 4]), (15, [1.; 4]), (150, [0.; 4])],
            )],
        };
        attach(&mut mrl, 0, 3, &[empty, curve])?;
        let block = &mrl[word(&mrl, 28 + 56)? as usize..];
        assert_eq!(word(block, 0)?, 2);
        let first = word(block, 4)? as usize;
        assert_eq!(word(block, first + 4)?, 1);
        assert_eq!(word(block, first + 12)?, 11);
        let second = word(block, 8)? as usize;
        assert_eq!(word(block, second)?, 15);
        let track = word(block, second + 16)? as usize;
        assert_eq!(word(block, track + 4)?, 0x321);
        assert_eq!(word(block, track + 52)?, 150);
        Ok(())
    }

    #[test]
    fn reject_bad_keys_and_unbound_textures() {
        for keys in [
            vec![(1, 0.), (1, 1.)],
            vec![(2, 0.), (1, 1.)],
            vec![(0, f32::NAN)],
        ] {
            assert!(
                Track::Transparency(Interpolation::Linear, keys)
                    .write(&mut Vec::new(), 0)
                    .is_err()
            );
        }
        assert!(
            Track::Texture(Texture::Sphere, vec![(0, 2)])
                .write(&mut Vec::new(), 1)
                .is_err()
        );
    }
}
