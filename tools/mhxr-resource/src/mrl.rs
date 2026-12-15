//! Android MRL v0x32 model-particle bindings. Texture indices in commands
//! are one-based and independent of the order of both material tables.
use crate::read::{f32_le, u32_le, u64_le};
use anyhow::{Context, Result, bail, ensure};
use mhgu_resource::mrl::EffectCull;

const CB_MATERIAL: u32 = 0x6c80_1083;
const CB_STATIC: u32 = 0x3509_0084;
const ALBEDO: u32 = 0xcd06_f0b4;
const SAMPLER: u32 = 0xcaa7_9089;
const CLAMP: u32 = 0x9238_808a;

pub struct MaterialTable<'a> {
    data: &'a [u8],
    textures: &'a [[u8; 80]],
    materials: &'a [[u8; 48]],
}

#[derive(Debug, PartialEq)]
pub struct ParticleMaterial<'a> {
    pub albedo: &'a str,
    pub wrap: bool,
    pub cull: EffectCull,
    pub opacity: f32,
    pub emission: [f32; 3],
}

fn rows<const N: usize>(data: &[u8], start: usize, count: usize) -> Result<&[[u8; N]]> {
    data.get(start..)
        .and_then(|tail| tail.as_chunks::<N>().0.get(..count))
        .with_context(|| format!("short XR MRL table at {start:#x}"))
}

impl<'a> MaterialTable<'a> {
    pub fn parse(data: &'a [u8]) -> Result<Self> {
        ensure!(
            data.starts_with(b"MRL\0\x32\0\0\0"),
            "expected XR MRL v0x32"
        );
        Ok(Self {
            data,
            textures: rows(data, u64_le(data, 24)?, u32_le(data, 12)? as usize)?,
            materials: rows(data, u64_le(data, 32)?, u32_le(data, 8)? as usize)?,
        })
    }

    pub fn particle(&self, name: &str) -> Result<ParticleMaterial<'a>> {
        let crc = (!crc32fast::hash(name.as_bytes())).to_le_bytes();
        let row = self
            .materials
            .iter()
            .find(|r| r[8..12] == crc)
            .with_context(|| format!("missing XR particle material {name}"))?;
        let count = (u32_le(row, 16)? & 0xfff) as usize;
        // rMaterial::loadEnd -> cDraw::setRasterizerState (2461504).
        // cGLRenderer::setDrawState (2662CB0) maps modes 2/1 to back/front.
        let cull = match (u32_le(row, 20)? >> 12) & 15 {
            1 | 5 => EffectCull::Back,
            3 => EffectCull::Front,
            _ => EffectCull::None,
        };
        let start = u64_le(row, 32)?;
        let commands = rows::<24>(self.data, start, count)?;
        let mut albedo = None;
        let mut wrap = None;
        let mut material = None;
        let mut emission_enabled = true;
        for cmd in commands {
            let value = u32_le(cmd, 8)?;
            match (cmd[0] & 15, u32_le(cmd, 16)?) {
                (2, ALBEDO) => {
                    let slot = value.checked_sub(1).context("unbound XR albedo")? as usize;
                    let path = &self.textures.get(slot).context("invalid XR albedo slot")?[16..];
                    let path = std::str::from_utf8(path.split(|&b| b == 0).next().unwrap())?;
                    ensure!(!path.is_empty(), "empty XR albedo path");
                    albedo = Some(path);
                }
                (1, SAMPLER) => {
                    wrap = Some(match value {
                        SAMPLER => true,
                        CLAMP => false,
                        _ => bail!("unknown XR albedo sampler {value:#x}"),
                    })
                }
                (0, slot @ (CB_MATERIAL | CB_STATIC)) => {
                    let offset = u64_le(cmd, 8)?;
                    ensure!(
                        offset >= count * 24,
                        "XR constants overlap material commands"
                    );
                    let cb = self.data[start..]
                        .get(offset..)
                        .context("invalid XR constant offset")?;
                    if slot == CB_STATIC {
                        // bEmissionEnable exists only on the static material class.
                        emission_enabled = u32_le(cb, 0)? != 0;
                    } else {
                        material = Some(cb);
                    }
                }
                _ => {}
            }
        }
        // cPrim::drawModelCmn (26C5EB0) writes the live particle colour to
        // fDiffuseColor. It leaves fEmissiveColor in the material buffer.
        let cb = material.context("missing XR CBMaterial")?;
        let emission = [f32_le(cb, 16)?, f32_le(cb, 20)?, f32_le(cb, 24)?];
        Ok(ParticleMaterial {
            albedo: albedo.context("missing XR tAlbedoMap")?,
            wrap: wrap.context("missing XR SSAlbedoMap")?,
            cull,
            opacity: f32_le(cb, 12)?,
            emission: if emission_enabled { emission } else { [0.; 3] },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_image_keeps_per_material_state() -> Result<()> {
        // Two named materials bind one texture. The second command list has
        // an extra static buffer that disables a nonzero emission colour.
        let mut data = [0_u8; 608];
        data[..8].copy_from_slice(b"MRL\0\x32\0\0\0");
        data[56..61].copy_from_slice(b"atlas");
        let mut word = |at: usize, val: u32| data[at..at + 4].copy_from_slice(&val.to_le_bytes());
        word(8, 2);
        word(12, 1);
        word(24, 40);
        word(32, 120);
        for (i, name) in ["front", "back"].into_iter().enumerate() {
            let row = 120 + i * 48;
            let start = 224 + i * 192;
            word(row + 8, !crc32fast::hash(name.as_bytes()));
            word(row + 16, 0x1000 | (3 + i as u32));
            word(row + 20, [3, 1][i] << 12);
            word(row + 32, start as u32);
            for (j, (kind, value, slot)) in [
                (2, 1, ALBEDO),
                (1, [CLAMP, SAMPLER][i], SAMPLER),
                (0, 96, CB_MATERIAL),
                (0, 160, CB_STATIC),
            ]
            .into_iter()
            .enumerate()
            {
                let cmd = start + j * 24;
                word(cmd, kind);
                word(cmd + 8, value);
                word(cmd + 16, slot);
            }
            word(start + 96 + 12, 0.5f32.to_bits());
            word(start + 96 + 20, 0.75f32.to_bits());
        }
        let table = MaterialTable::parse(&data)?;
        let back = table.particle("back")?;
        let front = table.particle("front")?;
        assert_eq!((back.albedo, front.albedo), ("atlas", "atlas"));
        assert!(back.wrap && !front.wrap);
        assert_eq!(
            (back.cull, front.cull),
            (EffectCull::Back, EffectCull::Front)
        );
        assert_eq!(front.opacity, 0.5);
        assert_eq!(front.emission, [0., 0.75, 0.]);
        assert_eq!(back.emission, [0.; 3]);
        data[224 + 8] = 2;
        assert!(MaterialTable::parse(&data)?.particle("front").is_err());
        Ok(())
    }
}
