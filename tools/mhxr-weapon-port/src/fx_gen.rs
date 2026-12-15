//! Convert MHXR particle assets and resolve the dependencies of each GU PEL route.
//! Author / Credit: knivesphere (Bilibili / B站ID: knivesphere)
use anyhow::{Context, Result, bail, ensure};
use glam::{Vec2, Vec3};
use mhgu_resource::{
    arc::{self, Asset},
    model::{self, StaticPart, Vertex},
    mrl, tex,
};
use mhxr_resource::{
    mrl::MaterialTable,
    read::{f32_le, i16_le, u16_le, u32_le, u64_le},
    tex_v9,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

pub const EFL_KIND: u32 = 0x6d5ae854;
pub const PEL_KIND: u32 = 0x5a525c16;
pub const EAN_KIND: u32 = 0x4e397417;

/// Logical name, PEL selector, source EFL, generator mask and entry frame.
pub type Route = (&'static str, u16, &'static str, u32, u32);

pub struct Effects {
    pub namespace: &'static str,
    pub source_dir: &'static str,
    pub routes: &'static [Route],
    pub layer: fn(&str, &str, usize) -> Layer,
    pub adjust_model: fn(&str, &mut Model),
    pub adjust_texture: fn(&str, &mut [u8]),
}

/// A model variant only affects references from this layer.
pub struct Layer {
    pub mask: Option<u32>,
    pub once: bool,
    pub scale: f32,
    pub color: Option<[u8; 4]>,
    pub model: Option<&'static ModelVariant>,
}

impl Default for Layer {
    fn default() -> Self {
        Self {
            mask: None,
            once: false,
            scale: 1.,
            color: None,
            model: None,
        }
    }
}

pub struct Model<'a, 'm> {
    pub vertices: &'a mut [Vertex],
    pub colors: &'a mut [[u8; 4]],
    pub materials: &'a mut [mrl::EffectMaterial<'m>],
}

pub struct ModelVariant {
    pub key: &'static str,
    pub adjust: fn(&mut Model),
    pub texture: &'static TextureVariant,
}

pub struct TextureVariant {
    pub key: &'static str,
    pub adjust: fn(&mut [u8]),
}

// Resolve by full XR path and plugin variant. Several models can share one
// texture variant without replacing the unmodified image in other routes.
struct References<T: 'static> {
    prefix: String,
    entries: BTreeMap<(String, &'static str), (String, Option<&'static T>)>,
}

impl<T> References<T> {
    fn new(namespace: &str, prefix: &str) -> Self {
        Self {
            prefix: format!(r"effect\{namespace}\{prefix}"),
            entries: BTreeMap::new(),
        }
    }

    fn bind(&mut self, source: &str, variant: Option<(&'static str, &'static T)>) -> String {
        let id = self.entries.len();
        let key = variant.map_or("", |(key, _)| key);
        self.entries
            .entry((source.to_owned(), key))
            .or_insert_with(|| {
                (
                    format!("{}{id}", self.prefix),
                    variant.map(|(_, value)| value),
                )
            })
            .0
            .clone()
    }

    fn rewrite(
        &mut self,
        slot: &mut [u8],
        variant: Option<(&'static str, &'static T)>,
    ) -> Result<()> {
        let orig = std::str::from_utf8(slot.split(|&b| b == 0).next().unwrap())?;
        if orig.starts_with("effect\\") {
            let dst = self.bind(orig, variant);
            ensure!(dst.len() < slot.len(), "rewritten EFL path too long: {dst}");
            slot.fill(0);
            slot[..dst.len()].copy_from_slice(dst.as_bytes());
        }
        Ok(())
    }
}

struct Resources {
    models: References<ModelVariant>,
    textures: References<TextureVariant>,
    animations: References<()>,
}

fn load_pel_proof(mhgu_romfs: &Path) -> Result<[u8; 160]> {
    let w00_arc = mhgu_romfs.join("nativeNX/arc/player/quest/w00.arc");
    let raw = fs::read(&w00_arc).with_context(|| format!("read {}", w00_arc.display()))?;
    let pel = arc::entries(&raw)?
        .into_iter()
        .find(|e| e.kind == PEL_KIND && e.name == r"effect\pel\pl\w00_000")
        .context("missing effect\\pel\\pl\\w00_000 in w00.arc")?
        .unpack()?;
    ensure!(
        pel.starts_with(b"PEL\0\x0f\0\0\0"),
        "unexpected GU PEL version"
    );
    let mut tail = &pel[8..];
    for _ in 0..3 {
        let count = u32_le(tail, 0)?;
        tail = &tail[4..];
        for _ in 0..count {
            let nl = usize::from(*tail.first().context("short PEL name")?);
            let name = &tail[1..1 + nl];
            tail = &tail[1 + nl..];
            let sl = usize::from(*tail.first().context("short PEL script")?);
            tail = &tail[1 + sl..];
            let body = &tail[..160];
            tail = &tail[160..];
            if name == br"effect\pl\w00\w00_000"
                && body[61] == 0
                && body[72..76] == 1u32.to_le_bytes()
            {
                let mut proof: [u8; 160] = body.try_into()?;
                proof[..32].fill(0);
                for i in 0..3 {
                    proof[32 + i * 4..36 + i * 4].copy_from_slice(&1.0f32.to_le_bytes());
                }
                proof[54] = 0; // native parent/joint attachment
                proof[56] = 0; // follow hunter facing / joint rotation
                proof[58] = 0; // end cleanly with child particles
                return Ok(proof);
            }
        }
    }
    bail!("could not locate w00_000 generator 0 proof in PEL")
}

/// Convert MHXR EAN (0x20100924) -> Switch MHGU EAN (0x20120224).
fn convert_ean(raw: &[u8]) -> Result<Vec<u8>> {
    ensure!(
        raw.len() >= 16 && &raw[..4] == b"EAN\0",
        "expected MHXR EAN"
    );
    let mut out = raw.to_vec();
    out[4..8].copy_from_slice(&0x2012_0224u32.to_le_bytes());
    out[15] = 1;
    Ok(out)
}

fn scale_f32_le(buf: &mut [u8], at: usize, factor: f32) -> Result<()> {
    let v = f32_le(buf, at)?;
    if v.is_finite() && v != 0.0 {
        buf[at..at + 4].copy_from_slice(&(v * factor).to_le_bytes());
    }
    Ok(())
}

/// Convert XR EFL 0x20120814 to GU 0x20120306. Several generator
/// headers can refer to one particle block, so rewrite those blocks once.
fn convert_efl(
    mut out: Vec<u8>,
    layer: impl Fn(usize) -> Layer,
    refs: &mut Resources,
) -> Result<Vec<u8>> {
    ensure!(
        out.len() >= 48 && out.starts_with(b"EFL\0"),
        "expected MHXR EFL"
    );
    out[4..8].copy_from_slice(&0x2012_0306u32.to_le_bytes());
    let count = usize::from(u16_le(&out, 16)?);
    let body = &mut out[48..];
    let mut visited = BTreeSet::new();
    for gi in 0..count {
        let edit = layer(gi);
        let block = (u32_le(body, gi * 16)? >> 12) as usize * 16;
        if let Some(mask) = edit.mask {
            body.get_mut(block..block + 4)
                .context("short EFL generator")?
                .copy_from_slice(&mask.to_le_bytes());
        }
        if edit.once {
            let flags = u32_le(body, block + 8)? & !4;
            body[block + 8..block + 12].copy_from_slice(&flags.to_le_bytes());
        }
        let word = u32_le(body, gi * 16 + 4)?;
        let kind = word as u8;
        let offset = (word >> 8) as usize;
        if !visited.insert(word) {
            continue;
        }
        let size = match kind {
            5 => 144,
            0 | 1 | 2 | 20 => 368,
            _ => continue,
        };
        let particle = body
            .get_mut(offset..offset + size)
            .context("short EFL particle")?;
        if let Some(color) = edit.color {
            particle[72..76].copy_from_slice(&color);
            particle[76..80].copy_from_slice(&color);
        }
        if edit.scale != 1. {
            for at in [40, 44, 48, 52] {
                scale_f32_le(particle, at, edit.scale)?;
            }
        }
        if kind == 5 {
            refs.models
                .rewrite(&mut particle[80..144], edit.model.map(|m| (m.key, m)))?;
        } else {
            refs.textures.rewrite(&mut particle[112..176], None)?;
            refs.animations.rewrite(&mut particle[304..368], None)?;
        }
    }
    Ok(out)
}

/// GU 0xAEB390 initializes each joint's wait from +100. The EFL starts
/// when the clip is entered, so only the unplayed part of that wait remains.
fn skip_joint_waits(efl: &mut [u8], start: u32) -> Result<()> {
    let generators = usize::from(u16_le(efl, 16)?);
    let joints = usize::from(u16_le(efl, 18)?);
    let table = 48 + generators * 16;
    let mut visited = BTreeSet::new();
    for i in 0..joints {
        let joint = 48 + u32_le(efl, table + i * 4)? as usize;
        ensure!(
            joint >= table + 4 * joints && joint + 112 <= efl.len(),
            "invalid EFL joint {i}"
        );
        if visited.insert(joint) {
            let delay = u32_le(efl, joint + 100)?.saturating_sub(start);
            efl[joint + 100..joint + 104].copy_from_slice(&delay.to_le_bytes());
        }
    }
    Ok(())
}

/// Convert an MHXR static effect `.mod` v5 (`bones = 0`, `stride = 24` or `28`) + `.mrl`
/// into a GU model and particle material, collecting newly referenced textures.
fn convert_effect_mod(
    mod_bytes: &[u8],
    mrl_bytes: &[u8],
    src_mod_path: &str,
    dst_mod_path: &str,
    edit: fn(&str, &mut Model),
    variant: Option<&ModelVariant>,
    tex_refs: &mut References<TextureVariant>,
) -> Result<(Asset, Asset)> {
    ensure!(
        mod_bytes.len() >= 0xA0 && &mod_bytes[..4] == b"MOD\0" && u16_le(mod_bytes, 4)? == 5,
        "expected MHXR effect MOD v5"
    );
    let mesh_cnt = u16_le(mod_bytes, 8)? as usize;
    let mat_cnt = u16_le(mod_bytes, 10)? as usize;
    let mat_off = u64_le(mod_bytes, 0x38)?;
    let mesh_off = u64_le(mod_bytes, 0x40)?;
    let vbuf_off = u64_le(mod_bytes, 0x48)?;
    let ibuf_off = u64_le(mod_bytes, 0x50)?;

    let mut orig_mat_names = Vec::with_capacity(mat_cnt);
    for i in 0..mat_cnt {
        let s = &mod_bytes[mat_off + i * 128..mat_off + (i + 1) * 128];
        let end = s.iter().position(|&b| b == 0).unwrap_or(s.len());
        orig_mat_names.push(String::from_utf8_lossy(&s[..end]).into_owned());
    }
    let source = MaterialTable::parse(mrl_bytes)?;

    let mut verts: Vec<Vertex> = Vec::new();
    let mut colors = Vec::new();
    let mut draws = Vec::with_capacity(mesh_cnt);

    for m in 0..mesh_cnt {
        let mo = mesh_off + m * 56;
        let vcnt = u16_le(mod_bytes, mo + 2)? as usize;
        let mat_word = u32_le(mod_bytes, mo + 4)?;
        let group = (mat_word & 0xfff) as u16;
        let material = (mat_word >> 12) & 0xfff;
        let stride = mod_bytes[mo + 10] as usize;
        let vert_base = u32_le(mod_bytes, mo + 12)? as usize;
        let vert_byte_off = u32_le(mod_bytes, mo + 16)? as usize;
        let vfmt = u32_le(mod_bytes, mo + 20)?;
        let idx_start = u32_le(mod_bytes, mo + 24)? as usize;
        let idx_cnt = u32_le(mod_bytes, mo + 28)? as usize;
        if vcnt == 0 || idx_cnt < 3 {
            continue;
        }
        let base_out = verts.len();
        ensure!(
            base_out + vcnt < u16::MAX as usize,
            "effect MOD vertex overflow"
        );
        // +16 selects the vertex stream, +12 the first vertex within it.
        let vstart = vbuf_off + vert_byte_off + vert_base * stride;
        ensure!(
            vstart + vcnt * stride <= ibuf_off && ibuf_off <= mod_bytes.len(),
            "invalid vertex range for FX group {group}"
        );
        for i in 0..vcnt {
            let vo = vstart + i * stride;
            let pos = Vec3::new(
                f32_le(mod_bytes, vo)?,
                f32_le(mod_bytes, vo + 4)?,
                f32_le(mod_bytes, vo + 8)?,
            );
            let normal = Vec3::new(
                (mod_bytes[vo + 12] as i8) as f32 / 127.0,
                (mod_bytes[vo + 13] as i8) as f32 / 127.0,
                (mod_bytes[vo + 14] as i8) as f32 / 127.0,
            )
            .normalize_or_zero();
            let u = f32::from(i16_le(mod_bytes, vo + 20)?) / 1024.0;
            let v = f32::from(i16_le(mod_bytes, vo + 22)?) / 1024.0;
            let rgba = match (stride, vfmt) {
                (28, 0x49b4_f00e) => [
                    f32::from(mod_bytes[vo + 24]) / 255.0,
                    f32::from(mod_bytes[vo + 25]) / 255.0,
                    f32::from(mod_bytes[vo + 26]) / 255.0,
                    f32::from(mod_bytes[vo + 27]) / 255.0,
                ],
                (24, 0xd829_700d) => [1.0, 1.0, 1.0, 1.0],
                _ => bail!("unsupported effect MOD v5 stride={stride} vfmt=0x{vfmt:08x}"),
            };
            verts.push(Vertex {
                position: pos,
                normal: if normal == Vec3::ZERO {
                    Vec3::Y
                } else {
                    normal
                },
                uv: Vec2::new(u, v),
                tangent: Vec3::ZERO,
                bitangent: Vec3::ZERO,
                bones: [0; 4],
                weights: [1.0, 0.0, 0.0, 0.0],
            });
            colors.push(model::particle_rgba(rgba));
        }
        let mut strip = Vec::with_capacity(idx_cnt);
        for i in 0..idx_cnt {
            let raw = u16_le(mod_bytes, ibuf_off + (idx_start + i) * 2)?;
            if raw == u16::MAX {
                strip.push(raw);
                continue;
            }
            let local = usize::from(raw)
                .checked_sub(vert_base)
                .filter(|&index| index < vcnt)
                .with_context(|| format!("invalid vertex {raw} for FX group {group}"))?;
            strip.push((base_out + local) as u16);
        }
        // Two EFL frames can use the same material and different geometry.
        draws.push((group, material, strip));
    }

    let groups: BTreeSet<_> = draws.iter().map(|draw| draw.0).collect();
    ensure!(
        groups.iter().copied().eq(0..groups.len() as u16),
        "missing XR particle draw group"
    );

    let mut materials = Vec::with_capacity(mat_cnt);
    for name in &orig_mat_names {
        let binding = source.particle(name)?;
        materials.push(mrl::EffectMaterial {
            name,
            atlas: tex_refs.bind(binding.albedo, variant.map(|v| (v.texture.key, v.texture))),
            wrap: binding.wrap,
            cull: binding.cull,
            color: [1., 1., 1., binding.opacity],
            emission: binding.emission,
        });
    }

    let mut model = Model {
        vertices: &mut verts,
        colors: &mut colors,
        materials: &mut materials,
    };
    edit(src_mod_path, &mut model);
    if let Some(variant) = variant {
        (variant.adjust)(&mut model);
    }

    let parts: Vec<_> = draws
        .iter()
        .map(|&(group, material, ref strip)| StaticPart {
            group,
            material,
            strip,
        })
        .collect();
    let mrl_out = mrl::encode_effects(&materials)?;
    let mod_out = model::particle_parts(&verts, &parts, &orig_mat_names, Some(&colors))?;

    Ok((
        Asset {
            name: dst_mod_path.to_owned(),
            kind: arc::MODEL,
            data: mod_out,
        },
        Asset {
            name: dst_mod_path.to_owned(),
            kind: arc::MATERIAL,
            data: mrl_out,
        },
    ))
}

impl Effects {
    pub(crate) fn build(
        &self,
        extracted_ios: &Path,
        extracted_and: &Path,
        mhgu_romfs: &Path,
        out: &Path,
    ) -> Result<Vec<Asset>> {
        let base_proof = load_pel_proof(mhgu_romfs)?;
        let mut refs = Resources {
            models: References::new(self.namespace, "m"),
            textures: References::new(self.namespace, "t"),
            animations: References::new(self.namespace, "a"),
        };
        let mut efl_assets: Vec<Asset> = Vec::new();
        let mut mrl_assets: Vec<Asset> = Vec::new();
        let mut mod_assets: Vec<Asset> = Vec::new();
        let mut ean_assets: Vec<Asset> = Vec::new();
        let mut tex_assets: Vec<Asset> = Vec::new();
        let mut routes = Vec::new();
        let mut starts = Vec::new();
        let mut bindings = String::from(
            "#[repr(usize)]\n#[derive(Clone, Copy, PartialEq, Eq)]\npub enum Route {\n",
        );

        let mut pel_rows: Vec<u8> = Vec::new();
        for (route_idx, &(label, selector, stem, mask, start)) in self.routes.iter().enumerate() {
            bindings.push_str(&format!("    {label} = {route_idx},\n"));
            starts.push(start);
            routes.extend(selector.to_le_bytes());
            routes.extend(1u16.to_le_bytes());
            let src = extracted_ios
                .join(self.source_dir)
                .join(format!("{stem}.efl"));
            let raw = fs::read(&src).with_context(|| format!("read {}", src.display()))?;
            let mut converted = convert_efl(raw, |gi| (self.layer)(label, stem, gi), &mut refs)
                .with_context(|| format!("convert EFL {stem} for {label}"))?;
            if start != 0 {
                skip_joint_waits(&mut converted, start)?;
            }
            // Two selectors may have different masks but identical EFL data.
            let dst_efl_path = if let Some(asset) = efl_assets.iter().find(|a| a.data == converted)
            {
                asset.name.clone()
            } else {
                let name = format!(r"effect\{}\e{}", self.namespace, efl_assets.len());
                efl_assets.push(Asset {
                    name: name.clone(),
                    kind: EFL_KIND,
                    data: converted,
                });
                name
            };
            let mut proof = base_proof;
            // Selector index at +48, EFL generator bitmask at +72..+76!
            proof[48..50].copy_from_slice(&selector.to_le_bytes());
            proof[72..76].copy_from_slice(&mask.to_le_bytes());
            pel_rows.push(u8::try_from(dst_efl_path.len())?);
            pel_rows.extend_from_slice(dst_efl_path.as_bytes());
            pel_rows.push(0); // empty script
            pel_rows.extend_from_slice(&proof);
        }

        let mut pel = Vec::with_capacity(20 + pel_rows.len());
        pel.extend_from_slice(b"PEL\0\x0f\0\0\0");
        pel.extend_from_slice(&0u32.to_le_bytes());
        pel.extend_from_slice(&(self.routes.len() as u32).to_le_bytes());
        pel.extend_from_slice(&pel_rows);
        pel.extend_from_slice(&0u32.to_le_bytes());
        let pel_asset = Asset {
            name: format!(r"effect\{}\particles", self.namespace),
            kind: PEL_KIND,
            data: pel,
        };

        for ((orig_mod, _), (dst_mod, variant)) in &refs.models.entries {
            let rel = orig_mod.replace('\\', "/");
            let mod_path = extracted_ios.join(format!("{rel}.mod"));
            let mrl_path = extracted_ios.join(format!("{rel}.mrl"));
            let mod_bytes =
                fs::read(&mod_path).with_context(|| format!("read {}", mod_path.display()))?;
            let mrl_bytes =
                fs::read(&mrl_path).with_context(|| format!("read {}", mrl_path.display()))?;
            let (mod_asset, mrl_asset) = convert_effect_mod(
                &mod_bytes,
                &mrl_bytes,
                orig_mod,
                dst_mod,
                self.adjust_model,
                *variant,
                &mut refs.textures,
            )
            .with_context(|| format!("convert effect MOD {orig_mod}"))?;
            mrl_assets.push(mrl_asset);
            mod_assets.push(mod_asset);
        }

        for ((orig_ean, _), (dst_ean, _)) in &refs.animations.entries {
            let rel = orig_ean.replace('\\', "/");
            let src = extracted_ios.join(format!("{rel}.ean"));
            let raw = fs::read(&src).with_context(|| format!("read {}", src.display()))?;
            ean_assets.push(Asset {
                name: dst_ean.clone(),
                kind: EAN_KIND,
                data: convert_ean(&raw)?,
            });
        }

        for ((orig_tex, _), (dst_tex, variant)) in &refs.textures.entries {
            let rel = orig_tex.replace('\\', "/");
            let ios_p = extracted_ios.join(format!("{rel}.tex"));
            let and_p = extracted_and.join(format!("{rel}.tex"));
            let src = if ios_p.is_file() { ios_p } else { and_p };
            let raw = fs::read(&src).with_context(|| format!("read {}", src.display()))?;
            let mut img =
                tex_v9::decode(&raw).with_context(|| format!("decode effect TEX {orig_tex}"))?;
            (self.adjust_texture)(orig_tex, &mut img.rgba);
            if let Some(variant) = variant {
                (variant.adjust)(&mut img.rgba);
            }
            tex_assets.push(Asset {
                name: dst_tex.clone(),
                kind: arc::TEXTURE,
                data: tex::rgba8_unmipped(img.width, img.height, &img.rgba)?,
            });
        }

        println!(
            "  [VFX] {} EFLs ({} routes), {} models, {} EANs, {} textures -> {}",
            efl_assets.len(),
            self.routes.len(),
            mod_assets.len(),
            ean_assets.len(),
            tex_assets.len(),
            pel_asset.name
        );

        // GU resolves dependencies sequentially as it loads the archive.
        let mut assets = Vec::with_capacity(
            tex_assets.len()
                + ean_assets.len()
                + mrl_assets.len()
                + mod_assets.len()
                + efl_assets.len()
                + 1,
        );
        assets.extend(tex_assets);
        assets.extend(ean_assets);
        assets.extend(mrl_assets);
        assets.extend(mod_assets);
        assets.extend(efl_assets);
        assets.push(pel_asset);

        bindings.push_str("}\n");
        bindings.push_str(&format!(
            "impl Route {{\n    pub const fn start_frame(self) -> f32 {{\n        {starts:?}[self as usize] as f32\n    }}\n}}\n"
        ));
        fs::write(out.join("routes.rs"), bindings)?;
        fs::write(out.join("routes.bin"), routes)?;
        Ok(assets)
    }
}
