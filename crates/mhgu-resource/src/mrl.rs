//! Switch MRL v0x22 materials for model particles, skinned meshes and stages.
pub mod animation;
mod particle;
mod stage;
pub use stage::{StageSurface, encode_lit_stage};

use crate::{arc::TEXTURE, binary::Fields};
use anyhow::{Context, Result, ensure};
pub use particle::{EffectCull, EffectMaterial, encode_effects};
use std::collections::BTreeMap;

const APP_SHADER_PACKAGE: u32 = 0xb2d3_4c60;
const GLOBALS: u32 = 0x7b2c_216d;
// AppShaderPackage.mfx uses a 20-bit name hash and a 12-bit descriptor
// index. B458EC resolves these keys and relocates the two buffer offsets.
fn shader(index: u32, name: &str) -> u32 {
    (!crc32fast::hash(name.as_bytes()) << 12) | index
}

const ALBEDO: u32 = 0xcd06f371;
const ALBEDO2: u32 = 0xff5b_e372;
const NORMAL: u32 = 0x2266_0374;
const SPHERE: u32 = 0x343f_4382;
const SPECULAR: u32 = 0x0ed1b385;
fn word(b: &[u8], p: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(
        b.get(p..p + 4).context("short MRL field")?.try_into()?,
    ))
}
pub struct Material {
    pub name: String,
    pub albedo: usize,
    pub cutout: bool,
}

/// Use the native RSMeshCN rasterizer for a mesh that exposes both faces.
pub fn show_backfaces(mrl: &mut [u8]) -> Result<()> {
    let start = word(mrl, 24)? as usize;
    let count = word(mrl, 8)? as usize;
    for row in mrl.get_mut(start..start + 60 * count).context("short MRL material table")?.chunks_exact_mut(60) {
        row[20..24].copy_from_slice(&RS_MESH_CN.to_le_bytes());
    }
    Ok(())
}

struct Template<'a> {
    row: &'a [u8],
    block: &'a [u8],
    slots: Vec<(usize, u32)>,
    cb_material: Option<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SkinTemplate {
    Standard,
    Unlit,
    DualAlbedo,
    Sphere,
    Normal,
    ConstantFog,
}

fn templates(src: &[u8], mode: SkinTemplate) -> Result<[Option<Template<'_>>; 2]> {
    ensure!(src.starts_with(b"MRL\0\x22\0\0\0"), "expected GU MRL v0x22");
    let mut variants = [None, None];
    let count = word(src, 8)? as usize;
    let start = word(src, 24)? as usize;
    for row in src
        .get(start..start + 60 * count)
        .context("invalid MRL material table")?
        .as_chunks::<60>()
        .0
        .iter()
    {
        if word(row, 48)? != 0
            && !matches!(
                mode,
                SkinTemplate::ConstantFog | SkinTemplate::Normal | SkinTemplate::DualAlbedo
            )
        {
            continue;
        }
        if mode == SkinTemplate::Normal && word(row, 12)? != BS_SOLID {
            continue;
        }
        let start = word(row, 52)? as usize;
        let block = src
            .get(start..start + word(row, 8)? as usize)
            .context("invalid MRL parameter block")?;
        let n = (word(row, 24)? & 0xfff) as usize;
        let mut slots = vec![];
        let mut cb_material = None;
        let mut vertex_color = false;
        let mut vertex_alpha = false;
        for i in 0..n {
            let kind = word(block, 12 * i)? & 15;
            if kind == 3 {
                slots.push((12 * i + 4, word(block, 12 * i + 8)?));
            } else if kind == 1 && word(block, 12 * i + 8)? == CB_MATERIAL_HASH {
                cb_material = Some(word(block, 12 * i + 4)? as usize);
            } else if mode == SkinTemplate::Unlit && kind == 0 {
                let feature = word(block, 12 * i + 4)?;
                vertex_color |= feature == FEAT_CONSTANT_COLOR;
                vertex_alpha |= feature == FEAT_TRANSPARENCY_ALPHA_CONST;
            }
        }
        if mode == SkinTemplate::Unlit
            && !(word(row, 0)? == MAT_STAGE_CONSTANT && vertex_color && vertex_alpha)
        {
            continue;
        }
        if mode == SkinTemplate::ConstantFog && word(row, 0)? != MAT_STAGE_CONSTANT_FOG {
            continue;
        }
        if slots.iter().any(|&(_, h)| h == SPHERE) != (mode == SkinTemplate::Sphere)
            || slots.iter().any(|&(_, h)| h == ALBEDO2) != (mode == SkinTemplate::DualAlbedo)
            || slots.iter().any(|&(_, h)| h == NORMAL) != (mode == SkinTemplate::Normal)
        {
            continue;
        }
        if slots.iter().any(|&(_, h)| h == ALBEDO)
            && slots
                .iter()
                .all(|&(_, h)| matches!(h, ALBEDO | ALBEDO2 | SPECULAR | SPHERE | NORMAL))
        {
            let cut = ((word(row, 28)? >> 24) & 1) as usize;
            variants[cut].get_or_insert(Template {
                row,
                block,
                slots,
                cb_material,
            });
        }
    }
    Ok(variants)
}

pub fn encode(
    template: &[u8],
    paths: &[String],
    materials: &[Material],
    specular: usize,
) -> Result<Vec<u8>> {
    encode_skin(template, paths, materials, specular, &BTreeMap::new(), None)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SkinBlend {
    Alpha,
    AddAlpha,
    Add,
    ReverseSubtract,
    InverseComposite,
    /// Native translucent monster overlay (GU em003_00 and em013_02).
    MonsterOverlay,
    /// A complemented map with the vertex intensity in RGB and alpha yields
    /// D * (1 - T * V) using GU's (DST_COLOR, INV_SRC_ALPHA) RGB blend.
    InverseSourceColor,
}

impl SkinBlend {
    pub fn uses_source_alpha(self) -> bool {
        matches!(self, Self::Alpha | Self::AddAlpha | Self::InverseComposite | Self::MonsterOverlay)
    }
}

pub fn encode_skin(
    template: &[u8],
    paths: &[String],
    materials: &[Material],
    specular: usize,
    blends: &BTreeMap<u32, SkinBlend>,
    unlit_template: Option<&[u8]>,
) -> Result<Vec<u8>> {
    encode_skin_with_maps(template, paths, materials, specular, blends, unlit_template, None)
}

/// GU FBumpNormalMap with a separate scalar specular map.
pub struct NormalMappedSkin {
    pub normal: usize,
    pub specular: usize,
    pub diffuse: [f32; 4],
    pub double_sided: bool,
}

/// Textured MaterialConstant with vertex colour and continuous opacity.
pub struct UnlitSkin {
    pub uv_anim: StageUvAnim,
    pub color: [f32; 4],
    pub double_sided: bool,
    pub depth_bias: u8,
}

// GU MFX: RSMesh, RSMeshBias1..12 are consecutive at 1c2..1ce.
// Double-sided materials store their bias in the pass word.
fn mesh_raster(double_sided: bool, bias: u32) -> Result<u32> {
    ensure!(bias <= 12, "unsupported mesh depth bias {bias}");
    Ok(if double_sided {
        RS_MESH_CN
    } else if bias == 0 {
        RS_MESH
    } else {
        shader((RS_MESH & 0xfff) + bias, &format!("RSMeshBias{bias}"))
    })
}

impl UnlitSkin {
    fn raster(&self) -> Result<(u32, u32)> {
        let bias = u32::from(self.depth_bias);
        ensure!(!self.double_sided || bias == 0, "unsupported unlit skin rasterizer");
        let state = mesh_raster(self.double_sided, bias)?;
        let flags = if self.double_sided {
            0x9190_0000
        } else {
            0x9180_0000 | (bias << 16)
        };
        Ok((state, flags))
    }
}

/// Native shader variants and texture indices for each skinned draw material.
pub struct SkinMaps<'a> {
    pub template: &'a [u8],
    /// A present entry selects the sphere permutation. A null initial
    /// binding is valid when the animation supplies the texture later.
    pub sphere: BTreeMap<u32, Option<usize>>,
    pub secondary_template: Option<&'a [u8]>,
    pub secondary_albedo: BTreeMap<u32, usize>,
    pub normal: BTreeMap<u32, NormalMappedSkin>,
    pub unlit: BTreeMap<u32, UnlitSkin>,
    /// Per-material CBMaterial diffuse multipliers for the standard skin.
    pub diffuse: BTreeMap<u32, [f32; 4]>,
    pub specular: BTreeMap<u32, usize>,
    /// Override the template's rasterizer for standard skinned materials.
    pub double_sided: BTreeMap<u32, bool>,
    pub constant_fog: std::collections::BTreeSet<u32>,
}

impl<'a> SkinMaps<'a> {
    pub fn new(template: &'a [u8]) -> Self {
        Self {
            template,
            sphere: BTreeMap::new(),
            secondary_template: None,
            secondary_albedo: BTreeMap::new(),
            normal: BTreeMap::new(),
            unlit: BTreeMap::new(),
            diffuse: BTreeMap::new(),
            specular: BTreeMap::new(),
            double_sided: BTreeMap::new(),
            constant_fog: Default::default(),
        }
    }
}

pub fn encode_skin_with_maps(
    template: &[u8],
    paths: &[String],
    materials: &[Material],
    specular: usize,
    blends: &BTreeMap<u32, SkinBlend>,
    unlit_template: Option<&[u8]>,
    maps: Option<&SkinMaps<'_>>,
) -> Result<Vec<u8>> {
    let choices = templates(template, SkinTemplate::Standard)?;
    let unlit = unlit_template
        .map(|src| templates(src, SkinTemplate::Unlit))
        .transpose()?;
    let sphere = maps
        .map(|m| templates(m.template, SkinTemplate::Sphere))
        .transpose()?;
    let dual = maps
        .and_then(|m| m.secondary_template)
        .map(|src| templates(src, SkinTemplate::DualAlbedo))
        .transpose()?;
    let normal = maps
        .filter(|m| !m.normal.is_empty())
        .map(|m| templates(m.template, SkinTemplate::Normal))
        .transpose()?;
    let mut constant = maps
        .map(|m| templates(m.template, SkinTemplate::ConstantFog))
        .transpose()?;
    if let Some(variants) = &mut constant
        && maps.is_some_and(|m| !m.constant_fog.is_empty())
    {
        for (dst, src) in variants.iter_mut().zip(templates(template, SkinTemplate::ConstantFog)?) {
            if dst.is_none() {
                *dst = src;
            }
        }
    }
    let mat_start = 28 + 76 * paths.len();
    ensure!(specular < paths.len(), "missing specular texture");
    let mut out = b"MRL\0".to_vec();
    for n in [
        0x22,
        materials.len().try_into()?,
        paths.len().try_into()?,
        word(template, 16)?,
        28,
        mat_start.try_into()?,
    ] {
        out.u32(n);
    }
    for p in paths {
        ensure!(
            p.len() < 64 && p.is_ascii() && !p.contains('\0'),
            "invalid MRL texture path"
        );
        out.u32(TEXTURE);
        out.u32(0);
        out.u32(0);
        out.extend(p.bytes());
        out.resize(out.len() + 64 - p.len(), 0);
    }
    out.resize(mat_start + 60 * materials.len(), 0);
    for (i, m) in materials.iter().enumerate() {
        ensure!(m.albedo < paths.len(), "missing albedo for {}", m.name);
        let blend = blends.get(&(i as u32));
        let index = i as u32;
        let env = maps.and_then(|maps| maps.sphere.get(&index).copied());
        let second = maps.and_then(|maps| maps.secondary_albedo.get(&index).copied());
        let surface = maps.and_then(|maps| maps.normal.get(&index));
        let overlay = maps.and_then(|maps| maps.unlit.get(&index));
        let spec = surface
            .map(|s| s.specular)
            .or_else(|| maps.and_then(|maps| maps.specular.get(&index).copied()))
            .unwrap_or(specular);
        ensure!(
            second.is_none() || (env.is_none() && surface.is_none() && overlay.is_none()),
            "incompatible secondary albedo for {}",
            m.name
        );
        ensure!(
            surface.is_none() || (env.is_none() && blend.is_none()),
            "incompatible skin maps for {}",
            m.name
        );
        ensure!(
            overlay.is_none()
                || (env.is_none() && matches!(blend, Some(SkinBlend::Alpha | SkinBlend::AddAlpha))),
            "expected alpha blending for unlit skin {}",
            m.name
        );
        let choice = match blend {
            None if surface.is_some() => {
                normal.as_ref().and_then(|v| v[m.cutout as usize].as_ref())
            }
            // GU uses the alpha-enabled dual layer for both additive and
            // overlay draws. Its second sampler follows the UV1 matrix.
            _ if second.is_some() => dual.as_ref().and_then(|v| v[1].as_ref()),
            _ if env.is_some() => sphere.as_ref().and_then(|v| v[m.cutout as usize].as_ref()),
            None if maps.is_some_and(|maps| maps.constant_fog.contains(&index)) => constant
                .as_ref()
                .and_then(|v| v[m.cutout as usize].as_ref()),
            Some(SkinBlend::InverseSourceColor) => unlit.as_ref().and_then(|t| t[0].as_ref()),
            _ if overlay.is_some() => unlit.as_ref().and_then(|t| t[0].as_ref()),
            Some(mode) if !mode.uses_source_alpha() => choices[0].as_ref(),
            _ => choices[m.cutout as usize].as_ref(),
        };
        let t = choice.with_context(|| {
            format!(
                "no compatible {} material template for {}",
                if m.cutout { "alpha-tested" } else { "opaque" }, m.name
            )
        })?;
        let row = mat_start + i * 60;
        out[row..row + 60].copy_from_slice(t.row);
        out.patch(row + 4, !crc32fast::hash(m.name.as_bytes()));
        if let Some(blend) = blend {
            let state = match blend {
                SkinBlend::MonsterOverlay => 0xc406_419f,
                SkinBlend::Alpha => BS_BLEND_ALPHA,
                SkinBlend::AddAlpha => BS_ADD_ALPHA,
                SkinBlend::Add => 0x04f9_218c, // BSAdd (ONE, ONE)
                SkinBlend::ReverseSubtract => 0x6a58_31a4, // BSRevSub (ONE, ONE)
                SkinBlend::InverseComposite => 0xeb00_e18a, // BSInvComposite (ONE, SRC_ALPHA)
                SkinBlend::InverseSourceColor => 0xb2935210, // BSBlendBlendAddDestColorRGB
            };
            out.patch(row + 12, state);
            out.patch(row + 16, DS_ZTEST);
            let (raster, flags) = match overlay {
                Some(layer) => layer.raster()?,
                None if second.is_some() => (word(t.row, 20)?, word(t.row, 28)?),
                None => (RS_MESH, 0x8f90_0000),
            };
            out.patch(row + 20, raster);
            out.patch(row + 28, flags);
        }
        out.resize(out.len().next_multiple_of(16), 0);
        let pos = out.len();
        // Copy only the static parameters, never the source animation.
        out.patch(row + 48, 0);
        out.patch(row + 52, pos.try_into()?);
        out.patch(row + 56, 0);
        out.extend(t.block);
        if let Some(double_sided) = surface
            .map(|s| s.double_sided)
            .or_else(|| maps.and_then(|m| m.double_sided.get(&index).copied()))
        {
            out.patch(
                row + 20,
                if double_sided {
                    RS_MESH_CN
                } else {
                    RS_MESH
                },
            );
        }
        if let Some(color) = surface
            .map(|s| s.diffuse)
            .or_else(|| overlay.map(|s| s.color))
            .or_else(|| maps.and_then(|m| m.diffuse.get(&index).copied()))
        {
            ensure!(
                color.iter().all(|v| v.is_finite()),
                "invalid skin color for {}",
                m.name
            );
            let n = (word(t.row, 24)? & 0xfff) as usize;
            let offset = t.cb_material.context("missing skin CBMaterial")?;
            ensure!(
                offset >= n * 12 && offset + 16 <= t.block.len(),
                "invalid skin CBMaterial"
            );
            for (i, channel) in color.iter().enumerate() {
                out.patch(pos + offset + 4 * i, channel.to_bits());
            }
        }
        for &(off, h) in &t.slots {
            let idx = match h {
                ALBEDO => m.albedo,
                ALBEDO2 => second.context("missing secondary albedo")?,
                SPECULAR if second.is_some() => {
                    // This variant uses the two albedos and a null specular map.
                    out.patch(pos + off, 0);
                    continue;
                }
                NORMAL => surface.context("missing skin normal map")?.normal,
                SPHERE => match env.context("missing skin sphere map")? {
                    Some(texture) => texture,
                    None => {
                        out.patch(pos + off, 0);
                        continue;
                    }
                },
                _ => spec,
            };
            ensure!(idx < paths.len(), "invalid map for {}", m.name);
            out.patch(pos + off, (idx + 1).try_into()?);
        }
        if let Some(layer) = overlay
            && let Some(track) = encode_uv_anim_block(layer.uv_anim)?
        {
            out.align(16);
            out.patch(row + 48, track.len().try_into()?);
            out.patch(row + 56, out.len().try_into()?);
            out.extend(track);
        }
    }
    Ok(out)
}

pub fn animate_opacity(mrl: &mut Vec<u8>, material: u32, keys: &[(u32, f32)]) -> Result<()> {
    ensure!(material < word(mrl, 8)?, "unknown MRL material {material}");
    let row = word(mrl, 24)? as usize + 60 * material as usize;
    ensure!(
        word(mrl, row + 48)? == 0,
        "material {material} already animated"
    );
    ensure!(
        (2..=255).contains(&keys.len())
            && keys[0].0 == 0
            && keys.windows(2).all(|pair| pair[0].0 < pair[1].0)
            && keys.iter().all(|(_, alpha)| (0.0..=1.0).contains(alpha)),
        "invalid opacity curve for material {material}"
    );
    let block = word(mrl, row + 52)? as usize;
    let commands = (word(mrl, row + 24)? & 0xfff) as usize;
    let params = mrl
        .get(block..block + 12 * commands)
        .context("short MRL commands")?;
    ensure!(
        params
            .chunks_exact(12)
            .any(|cmd| cmd[0] & 15 == 1 && cmd[8..] == CB_MATERIAL_HASH.to_le_bytes()),
        "material {material} has no CBMaterial"
    );
    mrl.align(16);
    let start = mrl.len();
    let duration = keys[keys.len() - 1].0;
    let linear_scalar = (keys.len() as u32) << 8 | 0x10;
    animation_header(mrl, duration, linear_scalar, ANIM_TARGET_DIFFUSE_ALPHA);
    for &(frame, alpha) in keys {
        mrl.u32(frame);
        mrl.u32(alpha.to_bits());
    }
    mrl.patch(row + 48, u32::try_from(mrl.len() - start)?);
    mrl.patch(row + 56, u32::try_from(start)?);
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum StageBlendMode {
    Opaque,
    Cutout,
    AlphaBlend,
    Additive,
    Multiply,
}

impl StageBlendMode {
    pub fn transparent(self) -> bool {
        matches!(self, Self::AlphaBlend | Self::Additive | Self::Multiply)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum StageUvAnim {
    #[default]
    None,
    Scroll {
        duration: u32,
        delta_u: i32,
        delta_v: i32,
    },
    Flipbook {
        duration: u32,
        grid_cols: u8,
        grid_rows: u8,
        phase_cell: u8,
    },
}

#[derive(Clone, Debug)]
pub struct StageMaterial {
    pub name: String,
    pub albedo: usize,
    pub blend: StageBlendMode,
    pub unlit: bool,
    pub two_sided: bool,
    pub wrap_uv: bool,
    pub uv_anim: StageUvAnim,
}

const MAT_STAGE_STD: u32 = 0x5fb0_ebe4; // nDraw::MaterialStd (lit stage terrain and particles)
const MAT_STAGE_CONSTANT: u32 = 0x2382_3d1b; // nDraw::MaterialConstant (unlit, no fog)
const MAT_STAGE_CONSTANT_FOG: u32 = 0x3c89_94e1; // nDraw::MaterialConstantFog (unlit + fog fallback)

const CB_MATERIAL_HASH: u32 = 0x6c80_1214; // CBMaterial constant buffer (floats 8..15 = UV0 matrix)
const ANIM_HEADER_BITS: u32 = 0x0004_0007; // 1 CB, 1 track, loop + auto-play (`rMaterial::load`)
const ANIM_NAME_HASH: u32 = 0xf05c_f980;
const ANIM_TARGET_DIFFUSE_ALPHA: u32 = 0x8500_3001;
const UV_ANIM_TARGET_UV0: u32 = 0x8500_8d01;

fn animation_header(out: &mut Vec<u8>, duration: u32, keys: u32, target: u32) {
    for value in [
        1,
        8,
        duration,
        ANIM_HEADER_BITS,
        28,
        ANIM_NAME_HASH,
        32,
        CB_MATERIAL_HASH,
        CB_MATERIAL_HASH,
        keys,
        target,
    ] {
        out.u32(value);
    }
}

const BS_SOLID: u32 = 0x62b2_d186; // BSSolid (opaque / alpha-cutout)
const BS_BLEND_ALPHA: u32 = 0x23ba_f188; // BSBlendAlpha (SRC_ALPHA, INV_SRC_ALPHA)
const BS_ADD_ALPHA: u32 = 0xd3b1_d18e; // BSAddAlpha (SRC_ALPHA, ONE)

const DS_ZTEST_WRITE: u32 = 0xb813_91b9; // DSZTestWrite (Z-test + Z-write)
const DS_ZTEST: u32 = 0x7d2f_61bb; // DSZTest (Z-test, Z-write OFF)

const RS_MESH: u32 = 0x108c_f1c2; // RSMesh (cull back)
const RS_MESH_CN: u32 = 0x9233_31d0; // RSMeshCN (cull none / two-sided)

const SAMPLER_ALBEDO_HASH: u32 = 0xcaa7_9222; // SSAlbedoMap (wrap)
const SAMPLER_ALBEDO_CLAMP_HASH: u32 = 0x9238_8223; // SSAlbedoMapClamp (clamp)

const FEAT_TRANSPARENCY_ALPHA: u32 = 0x8e54_a573; // FTransparencyAlpha (MaterialStd)
const FEAT_CONSTANT_COLOR: u32 = 0x36da_5770; // FConstantColor (vertex color enabled)
const FEAT_TRANSPARENCY_ALPHA_CONST: u32 = 0x3ef6_6776; // FTransparencyAlphaConstant (MaterialConstant*)

fn encode_uv_anim_block(anim: StageUvAnim) -> Result<Option<Vec<u8>>> {
    match anim {
        StageUvAnim::None => Ok(None),
        StageUvAnim::Scroll {
            duration,
            delta_u,
            delta_v,
        } => {
            ensure!(
                duration > 0 && (delta_u != 0 || delta_v != 0),
                "invalid StageUvAnim::Scroll(duration={duration}, du={delta_u}, dv={delta_v})"
            );
            let mut out = Vec::with_capacity(44 + 2 * 24);
            animation_header(&mut out, duration, (2 << 8) | 0x16, UV_ANIM_TARGET_UV0);
            out.u32(0);
            out.floats([0.0, 0.0, 1.0, 1.0, 0.0]);
            out.u32(duration);
            out.floats([delta_u as f32, delta_v as f32, 1.0, 1.0, 0.0]);
            Ok(Some(out))
        }
        StageUvAnim::Flipbook {
            duration,
            grid_cols,
            grid_rows,
            phase_cell,
        } => {
            let cols = u32::from(grid_cols);
            let rows = u32::from(grid_rows);
            let cells = cols * rows;
            ensure!(
                duration > 0 && cols > 0 && rows > 0 && (2..=255).contains(&cells),
                "invalid StageUvAnim::Flipbook(duration={duration}, grid={grid_cols}x{grid_rows})"
            );
            let mut out = Vec::with_capacity(44 + cells as usize * 24);
            animation_header(&mut out, duration, (cells << 8) | 6, UV_ANIM_TARGET_UV0);
            let phase = u32::from(phase_cell) % cells;
            for i in 0..cells {
                let frame =
                    ((u64::from(i) * u64::from(duration) + u64::from(cells / 2)) / u64::from(cells))
                        as u32;
                let cell = (i + phase) % cells;
                let u_off = (cell % cols) as f32 / cols as f32;
                let v_off = (cell / cols) as f32 / rows as f32;
                out.u32(frame);
                out.floats([u_off, v_off, 1.0, 1.0, 0.0]);
            }
            Ok(Some(out))
        }
    }
}

/// Encode a stage MRL (`v0x22`) supporting lit terrain, alpha-cutout foliage,
/// unlit sky domes, alpha-blended clouds/water/decals, additive light shafts,
/// and native `CBMaterial` UV0 scroll/flipbook animation blocks.
pub fn encode_stage(
    template_sources: &[&[u8]],
    paths: &[String],
    materials: &[StageMaterial],
    specular: Option<usize>,
) -> Result<Vec<u8>> {
    encode_stage_with_normals(template_sources, paths, materials, specular, &BTreeMap::new())
}

/// Bind native normal samplers by MOD material index. Draws using these
/// materials must also select the matching 32-byte stage vertex stream.
pub fn encode_stage_with_normals(
    template_sources: &[&[u8]],
    paths: &[String],
    materials: &[StageMaterial],
    specular: Option<usize>,
    normals: &BTreeMap<u32, usize>,
) -> Result<Vec<u8>> {
    for (&mat, &tex) in normals {
        ensure!((mat as usize) < materials.len() && tex < paths.len(), "bad stage normal binding");
    }
    let mut normal_opaque = None;
    ensure!(!template_sources.is_empty(), "expected at least one stage MRL template");
    ensure!(!materials.is_empty(), "expected at least one stage material");
    if let Some(sp) = specular {
        ensure!(sp < paths.len(), "specular texture index out of range");
    }

    let mut lit_opaque: Option<Template<'_>> = None;
    let mut lit_cutout: Option<Template<'_>> = None;
    let mut unlit_base: Option<Template<'_>> = None;
    let mut unlit_fog_base: Option<Template<'_>> = None;
    let mut header_word16 = None;

    for &src in template_sources {
        ensure!(src.starts_with(b"MRL\0\x22\0\0\0"), "expected GU MRL v0x22");
        header_word16.get_or_insert(word(src, 16)?);
        let count = word(src, 8)? as usize;
        let start = word(src, 24)? as usize;
        for row in src
            .get(start..start + 60 * count)
            .context("invalid MRL material table")?
            .as_chunks::<60>()
            .0
            .iter()
        {
            if word(row, 48)? != 0 {
                continue;
            }
            let mat_class = word(row, 0)?;
            if !matches!(
                mat_class,
                MAT_STAGE_STD | MAT_STAGE_CONSTANT | MAT_STAGE_CONSTANT_FOG
            ) {
                continue;
            }
            let bstart = word(row, 52)? as usize;
            let block = src
                .get(bstart..bstart + word(row, 8)? as usize)
                .context("invalid MRL parameter block")?;
            let n = (word(row, 24)? & 0xfff) as usize;
            let mut slots = Vec::new();
            let mut has_std_alpha = false;
            let mut has_const_color = false;
            let mut has_const_alpha = false;
            let mut cb_material = None;
            for i in 0..n {
                let cmd = word(block, 12 * i)? & 15;
                let val = word(block, 12 * i + 4)?;
                let h = word(block, 12 * i + 8)?;
                if cmd == 3 {
                    slots.push((12 * i + 4, h));
                } else if cmd == 1 && h == CB_MATERIAL_HASH {
                    cb_material = Some(val as usize);
                } else if cmd == 0 {
                    if val == FEAT_TRANSPARENCY_ALPHA {
                        has_std_alpha = true;
                    } else if val == FEAT_CONSTANT_COLOR {
                        has_const_color = true;
                    } else if val == FEAT_TRANSPARENCY_ALPHA_CONST {
                        has_const_alpha = true;
                    }
                }
            }
            if !slots.iter().any(|&(_, h)| h == ALBEDO)
                || !slots.iter().all(|&(_, h)| matches!(h, ALBEDO | SPECULAR | NORMAL))
            {
                continue;
            }
            let tmpl = Template {
                row,
                block,
                slots,
                cb_material,
            };
            if tmpl.slots.iter().any(|&(_, h)| h == NORMAL) {
                // m16a00d rock01: lit opaque, no alpha test or overlay pass.
                if mat_class == MAT_STAGE_STD && has_std_alpha && word(row, 28)? == 0x8c80_0000 {
                    normal_opaque.get_or_insert(tmpl);
                }
                continue;
            }
            match mat_class {
                MAT_STAGE_STD if has_std_alpha => {
                    if ((word(row, 28)? >> 24) & 1) != 0 {
                        lit_cutout.get_or_insert(tmpl);
                    } else {
                        lit_opaque.get_or_insert(tmpl);
                    }
                }
                MAT_STAGE_CONSTANT if has_const_color && has_const_alpha => {
                    unlit_base.get_or_insert(tmpl);
                }
                MAT_STAGE_CONSTANT_FOG if has_const_color && has_const_alpha => {
                    unlit_fog_base.get_or_insert(tmpl);
                }
                _ => {}
            }
        }
    }

    let lit_opaque = lit_opaque.context("missing static stage lit opaque MRL template")?;
    let unlit_tmpl = unlit_base.or(unlit_fog_base);
    write_stage(paths, materials.iter(), header_word16.unwrap_or(0), |out, row, i, m| {
        let normal = normals.get(&(i as u32));
        let t = if normal.is_some() {
            ensure!(!m.unlit && m.blend == StageBlendMode::Opaque, "expected opaque lit normal material");
            normal_opaque.as_ref().context("missing GU stage normal shader")?
        } else if m.unlit {
            unlit_tmpl.as_ref().unwrap_or(&lit_opaque)
        } else if m.blend == StageBlendMode::Cutout {
            lit_cutout.as_ref().unwrap_or(&lit_opaque)
        } else {
            &lit_opaque
        };

        out[row..row + 60].copy_from_slice(t.row);
        let pos = out.len();
        out.extend(t.block);

        for &(off, h) in &t.slots {
            let one_based = match h {
                ALBEDO => (m.albedo + 1) as u32,
                NORMAL => (*normal.context("missing stage normal map")? + 1) as u32,
                _ => specular.map_or(0, |sp| (sp + 1) as u32),
            };
            out.patch(pos + off, one_based);
        }

        let pcnt = (word(t.row, 24)? & 0xfff) as usize;
        for pi in 0..pcnt {
            let p = pos + 12 * pi;
            if word(out, p)? & 15 == 2 && word(out, p + 8)? == SAMPLER_ALBEDO_HASH {
                out.patch(
                    p + 4,
                    if m.wrap_uv {
                        SAMPLER_ALBEDO_HASH
                    } else {
                        SAMPLER_ALBEDO_CLAMP_HASH
                    },
                );
            }
        }

        ensure!(
            m.uv_anim == StageUvAnim::None || t.cb_material.is_some(),
            "stage MRL template for {} missing CBMaterial (0x6c801214)",
            m.name
        );
        let transparent = m.blend.transparent();
        Ok(StagePass {
            depth: if transparent { StageDepth::Test } else { StageDepth::TestWrite },
            bias: if transparent && !m.two_sided { 4 } else { 0 },
            alpha_ref: if m.blend == StageBlendMode::Cutout { 128 } else { 0 },
        })
    })
}

#[derive(Clone, Copy, Debug)]
pub enum StageDepth {
    Default,
    Test,
    Write,
    TestWrite,
}

#[derive(Clone, Copy, Debug)]
pub struct StagePass {
    pub depth: StageDepth,
    pub bias: u8,
    pub alpha_ref: u8,
}

fn write_stage<'a>(
    paths: &[String],
    materials: impl ExactSizeIterator<Item = &'a StageMaterial>,
    package: u32,
    mut write_block: impl FnMut(&mut Vec<u8>, usize, usize, &StageMaterial) -> Result<StagePass>,
) -> Result<Vec<u8>> {
    let mat_start = 28 + 76 * paths.len();
    let mut out = b"MRL\0".to_vec();
    for n in [
        0x22,
        materials.len().try_into()?,
        paths.len().try_into()?,
        package,
        28,
        mat_start.try_into()?,
    ] {
        out.u32(n);
    }
    for p in paths {
        ensure!(
            p.len() < 64 && p.is_ascii() && !p.contains('\0'),
            "invalid MRL texture path {p:?}"
        );
        out.u32(TEXTURE);
        out.u32(0);
        out.u32(0);
        out.extend(p.bytes());
        out.resize(out.len() + 64 - p.len(), 0);
    }
    out.resize(mat_start + 60 * materials.len(), 0);

    for (i, m) in materials.enumerate() {
        ensure!(m.albedo < paths.len(), "missing albedo for {}", m.name);
        let bs = match m.blend {
            StageBlendMode::Opaque | StageBlendMode::Cutout => BS_SOLID,
            StageBlendMode::AlphaBlend => BS_BLEND_ALPHA,
            StageBlendMode::Additive => BS_ADD_ALPHA,
            StageBlendMode::Multiply => shader(0x18d, "BSMul"),
        };
        let pass_word = match m.blend {
            StageBlendMode::Opaque => 0x8c80_0000,
            StageBlendMode::Cutout => 0x8d90_0000,
            StageBlendMode::AlphaBlend | StageBlendMode::Additive | StageBlendMode::Multiply => {
                0x8f90_0000
            }
        };
        let row = mat_start + i * 60;
        out.align(16);
        let pos = out.len();
        let pass = write_block(&mut out, row, i, m)?;
        let bias = u32::from(pass.bias);
        let ds = match pass.depth {
            StageDepth::Default => shader(0x1b8, "DSDefault"),
            StageDepth::Test => DS_ZTEST,
            StageDepth::Write => shader(0x1bc, "DSZWrite"),
            StageDepth::TestWrite => DS_ZTEST_WRITE,
        };
        let rs = mesh_raster(m.two_sided, bias)?;
        out.patch(row + 4, !crc32fast::hash(m.name.as_bytes()));
        out.patch(row + 12, bs);
        out.patch(row + 16, ds);
        out.patch(row + 20, rs);
        out.patch(row + 28, pass_word | (bias << 16) | (u32::from(pass.alpha_ref) << 8));

        out.patch(row + 52, pos.try_into()?);
        if let Some(anim_bytes) = encode_uv_anim_block(m.uv_anim)? {
            out.resize(out.len().next_multiple_of(16), 0);
            let anim_pos = out.len();
            out.patch(row + 48, u32::try_from(anim_bytes.len())?);
            out.patch(row + 56, u32::try_from(anim_pos)?);
            out.extend_from_slice(&anim_bytes);
        } else {
            out.patch(row + 48, 0);
            out.patch(row + 56, 0);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic_template_mrl(
        rows: &[(u32, u32, &[u32], bool)],
    ) -> Vec<u8> {
        let tex_path = "dummy\\tex";
        let mat_start = 28 + 76;
        let mut out = b"MRL\0".to_vec();
        for n in [
            0x22,
            rows.len() as u32,
            1,
            0,
            28,
            mat_start as u32,
        ] {
            out.u32(n);
        }
        out.u32(TEXTURE);
        out.u32(0);
        out.u32(0);
        out.extend(tex_path.bytes());
        out.resize(28 + 76, 0);
        out.resize(mat_start + 60 * rows.len(), 0);
        for (i, &(mat_class, pass_word, feats, include_spec)) in rows.iter().enumerate() {
            let pcnt = feats.len() + 3 + usize::from(include_spec);
            let bsize = pcnt * 12;
            out.resize(out.len().next_multiple_of(16), 0);
            let bstart = out.len();
            let row = mat_start + i * 60;
            out.patch(row, mat_class);
            out.patch(row + 8, bsize as u32);
            out.patch(row + 12, BS_SOLID);
            out.patch(row + 16, DS_ZTEST_WRITE);
            out.patch(row + 20, RS_MESH);
            out.patch(row + 24, 0x200dc000 | pcnt as u32);
            out.patch(row + 28, pass_word);
            out.patch(row + 52, bstart as u32);

            for &fval in feats {
                out.u32(0);
                out.u32(fval);
                out.u32(0);
            }
            out.u32(1);
            out.u32(0xa0);
            out.u32(CB_MATERIAL_HASH);
            out.u32(3);
            out.u32(1);
            out.u32(ALBEDO);
            if include_spec {
                out.u32(3);
                out.u32(0);
                out.u32(SPECULAR);
            }
            out.u32(2);
            out.u32(SAMPLER_ALBEDO_HASH);
            out.u32(SAMPLER_ALBEDO_HASH);
        }
        out
    }

    #[test]
    fn skin_diffuse_is_finite_and_local_to_one_material() -> Result<()> {
        let mut tpl = synthetic_template_mrl(&[(MAT_STAGE_STD, 0x8c80_0000, &[], true)]);
        let row = word(&tpl, 24)? as usize;
        let block = word(&tpl, row + 52)? as usize;
        tpl.resize(block + 0xb0, 0);
        tpl.patch(row + 8, 0xb0);
        let materials = ["plain", "glowing"].map(|name| Material {
            name: name.into(),
            albedo: 0,
            cutout: false,
        });
        let mut maps = SkinMaps::new(&tpl);
        let encode = |maps: &SkinMaps<'_>| {
            encode_skin_with_maps(
                &tpl,
                &["skin".into()],
                &materials,
                0,
                &BTreeMap::new(),
                None,
                Some(maps),
            )
        };
        let plain = encode(&maps)?;
        let rgba = [2.0, 1.4, 0.0, 1.0];
        maps.diffuse.insert(1, rgba);
        let mut colored = encode(&maps)?;
        let root = word(&colored, 24)? as usize;
        let target = word(&colored, root + 60 + 52)? as usize + 0xa0;
        for (i, value) in rgba.iter().enumerate() {
            assert_eq!(word(&colored, target + 4 * i)?, value.to_bits());
        }
        colored[target..target + 16].copy_from_slice(&plain[target..target + 16]);
        assert_eq!(colored, plain);
        maps.diffuse.insert(1, [f32::NAN; 4]);
        assert!(encode(&maps).is_err());
        Ok(())
    }

    #[test]
    fn skin_samples_alpha_for_either_blend_factor() -> Result<()> {
        let template = synthetic_template_mrl(&[
            (MAT_STAGE_STD, 0x8c80_0000, &[], true),
            (MAT_STAGE_STD, 0x8d90_8000, &[FEAT_TRANSPARENCY_ALPHA], true),
        ]);
        for (mode, samples_alpha) in [
            (SkinBlend::Alpha, true),
            (SkinBlend::AddAlpha, true),
            (SkinBlend::InverseComposite, true),
            (SkinBlend::Add, false),
            (SkinBlend::ReverseSubtract, false),
        ] {
            let material = Material {
                name: "masked".into(),
                albedo: 0,
                cutout: true,
            };
            let encoded = encode_skin(
                &template,
                &["mask".into()],
                &[material],
                0,
                &BTreeMap::from([(0, mode)]),
                None,
            )?;
            let row = word(&encoded, 24)? as usize;
            let block = word(&encoded, row + 52)? as usize;
            assert_eq!(word(&encoded, block + 4)? == FEAT_TRANSPARENCY_ALPHA, samples_alpha);
            assert_eq!(word(&encoded, row + 16)?, DS_ZTEST);
            assert_eq!(word(&encoded, row + 28)?, 0x8f90_0000);
        }
        Ok(())
    }

    #[test]
    fn additive_skin_keeps_texture_alpha_and_plays_only_the_selected_curve() -> Result<()> {
        let template = synthetic_template_mrl(&[
            (MAT_STAGE_STD, 0x8c80_0000, &[], true),
            (MAT_STAGE_STD, 0x8d90_8000, &[FEAT_TRANSPARENCY_ALPHA], true),
        ]);
        let materials = [false, true].map(|cutout| Material {
            name: format!("layer_{cutout}"),
            albedo: 0,
            cutout,
        });
        let blends = BTreeMap::from([(0, SkinBlend::AddAlpha), (1, SkinBlend::AddAlpha)]);
        let mut encoded = encode_skin(&template, &["glow".into()], &materials, 0, &blends, None)?;
        let first = word(&encoded, 24)? as usize;
        let second = first + 60;
        let params = word(&encoded, second + 52)? as usize;
        assert_eq!(word(&encoded, params + 4)?, FEAT_TRANSPARENCY_ALPHA);
        assert_eq!(word(&encoded, second + 12)?, BS_ADD_ALPHA);
        assert_eq!(word(&encoded, second + 16)?, DS_ZTEST);
        assert_eq!(word(&encoded, second + 28)?, 0x8f90_0000);
        let keys = [(0, 0.5), (8, 1.0), (16, 0.5)];
        assert!(animate_opacity(&mut encoded, 2, &keys).is_err());
        assert!(animate_opacity(&mut encoded, 1, &[(0, 0.), (0, 1.)]).is_err());
        assert!(animate_opacity(&mut encoded, 1, &[(0, 0.), (1, f32::NAN)]).is_err());
        animate_opacity(&mut encoded, 1, &keys)?;
        assert!(animate_opacity(&mut encoded, 1, &keys).is_err());
        assert_eq!(word(&encoded, first + 48)?, 0);
        assert_eq!(word(&encoded, second + 48)?, 44 + 3 * 8);
        let start = word(&encoded, second + 56)? as usize;
        assert_eq!(start % 16, 0);
        assert_eq!(word(&encoded, start + 8)?, 16);
        assert_eq!(word(&encoded, start + 36)?, 0x310);
        assert_eq!(word(&encoded, start + 40)?, 0x8500_3001);
        Ok(())
    }

    #[test]
    fn encodes_stage_blend_depth_raster_and_unlit_classes() {
        let tpl = synthetic_template_mrl(&[
            (MAT_STAGE_STD, 0x8c80_0000, &[FEAT_TRANSPARENCY_ALPHA], true),
            (MAT_STAGE_STD, 0x8d90_8000, &[FEAT_TRANSPARENCY_ALPHA], true),
            (MAT_STAGE_CONSTANT_FOG, 0x8c80_0000, &[FEAT_CONSTANT_COLOR, FEAT_TRANSPARENCY_ALPHA_CONST], false),
            (MAT_STAGE_CONSTANT, 0x8c80_0000, &[FEAT_CONSTANT_COLOR, FEAT_TRANSPARENCY_ALPHA_CONST], false),
        ]);
        let paths = vec!["stage\\t0".to_string(), "stage\\t1".to_string()];
        let mats = vec![
            StageMaterial {
                name: "lit_opaque".into(),
                albedo: 0,
                blend: StageBlendMode::Opaque,
                unlit: false,
                two_sided: false,
                wrap_uv: true,
                uv_anim: StageUvAnim::None,
            },
            StageMaterial {
                name: "lit_cutout".into(),
                albedo: 0,
                blend: StageBlendMode::Cutout,
                unlit: false,
                two_sided: true,
                wrap_uv: true,
                uv_anim: StageUvAnim::None,
            },
            StageMaterial {
                name: "lit_alpha".into(),
                albedo: 1,
                blend: StageBlendMode::AlphaBlend,
                unlit: false,
                two_sided: true,
                wrap_uv: true,
                uv_anim: StageUvAnim::None,
            },
            StageMaterial {
                name: "unlit_sky".into(),
                albedo: 0,
                blend: StageBlendMode::Opaque,
                unlit: true,
                two_sided: true,
                wrap_uv: false,
                uv_anim: StageUvAnim::None,
            },
            StageMaterial {
                name: "unlit_cloud".into(),
                albedo: 1,
                blend: StageBlendMode::AlphaBlend,
                unlit: true,
                two_sided: true,
                wrap_uv: true,
                uv_anim: StageUvAnim::None,
            },
            StageMaterial {
                name: "unlit_shaft".into(),
                albedo: 1,
                blend: StageBlendMode::Additive,
                unlit: true,
                two_sided: true,
                wrap_uv: false,
                uv_anim: StageUvAnim::None,
            },
        ];

        let encoded = encode_stage(&[&tpl], &paths, &mats, None).unwrap();
        let mat_start = word(&encoded, 24).unwrap() as usize;
        let row_tuple = |idx: usize| -> (u32, u32, u32, u32, u32, u32) {
            let r = mat_start + idx * 60;
            let bstart = word(&encoded, r + 52).unwrap() as usize;
            let pcnt = (word(&encoded, r + 24).unwrap() & 0xfff) as usize;
            let samp = (0..pcnt)
                .find_map(|pi| {
                    let p = bstart + 12 * pi;
                    ((word(&encoded, p).unwrap() & 15) == 2
                        && word(&encoded, p + 8).unwrap() == SAMPLER_ALBEDO_HASH)
                        .then(|| word(&encoded, p + 4).unwrap())
                })
                .unwrap();
            (
                word(&encoded, r).unwrap(),
                word(&encoded, r + 12).unwrap(),
                word(&encoded, r + 16).unwrap(),
                word(&encoded, r + 20).unwrap(),
                word(&encoded, r + 28).unwrap(),
                samp,
            )
        };

        assert_eq!(
            row_tuple(0),
            (MAT_STAGE_STD, BS_SOLID, DS_ZTEST_WRITE, RS_MESH, 0x8c80_0000, SAMPLER_ALBEDO_HASH)
        );
        assert_eq!(
            row_tuple(1),
            (MAT_STAGE_STD, BS_SOLID, DS_ZTEST_WRITE, RS_MESH_CN, 0x8d90_8000, SAMPLER_ALBEDO_HASH)
        );
        assert_eq!(
            row_tuple(2),
            (MAT_STAGE_STD, BS_BLEND_ALPHA, DS_ZTEST, RS_MESH_CN, 0x8f90_0000, SAMPLER_ALBEDO_HASH)
        );
        assert_eq!(
            row_tuple(3),
            (MAT_STAGE_CONSTANT, BS_SOLID, DS_ZTEST_WRITE, RS_MESH_CN, 0x8c80_0000, SAMPLER_ALBEDO_CLAMP_HASH)
        );
        assert_eq!(
            row_tuple(4),
            (MAT_STAGE_CONSTANT, BS_BLEND_ALPHA, DS_ZTEST, RS_MESH_CN, 0x8f90_0000, SAMPLER_ALBEDO_HASH)
        );
        assert_eq!(
            row_tuple(5),
            (MAT_STAGE_CONSTANT, BS_ADD_ALPHA, DS_ZTEST, RS_MESH_CN, 0x8f90_0000, SAMPLER_ALBEDO_CLAMP_HASH)
        );
    }

    #[test]
    fn encodes_stage_uv_scroll_and_flipbook_anim_blocks() {
        let tpl = synthetic_template_mrl(&[
            (MAT_STAGE_STD, 0x8c80_0000, &[FEAT_TRANSPARENCY_ALPHA], true),
            (
                MAT_STAGE_CONSTANT,
                0x8f90_0000,
                &[FEAT_CONSTANT_COLOR, FEAT_TRANSPARENCY_ALPHA_CONST],
                false,
            ),
        ]);
        let paths = vec!["stage\\t0".to_string()];
        let mats = vec![
            StageMaterial {
                name: "static_row".into(),
                albedo: 0,
                blend: StageBlendMode::Opaque,
                unlit: false,
                two_sided: false,
                wrap_uv: true,
                uv_anim: StageUvAnim::None,
            },
            StageMaterial {
                name: "scroll_cloud".into(),
                albedo: 0,
                blend: StageBlendMode::AlphaBlend,
                unlit: true,
                two_sided: true,
                wrap_uv: true,
                uv_anim: StageUvAnim::Scroll {
                    duration: 21250,
                    delta_u: -1,
                    delta_v: 0,
                },
            },
            StageMaterial {
                name: "flip_torch".into(),
                albedo: 0,
                blend: StageBlendMode::Additive,
                unlit: false,
                two_sided: true,
                wrap_uv: true,
                uv_anim: StageUvAnim::Flipbook {
                    duration: 32,
                    grid_cols: 4,
                    grid_rows: 4,
                    phase_cell: 6,
                },
            },
        ];

        let encoded = encode_stage(&[&tpl], &paths, &mats, None).unwrap();
        let mat_start = word(&encoded, 24).unwrap() as usize;

        // Row 0: static -> anim_size = 0, anim_offset = 0
        assert_eq!(word(&encoded, mat_start + 48).unwrap(), 0);
        assert_eq!(word(&encoded, mat_start + 56).unwrap(), 0);

        // Row 1: Scroll -> 92B, 16-byte aligned
        let s_size = word(&encoded, mat_start + 60 + 48).unwrap() as usize;
        let s_off = word(&encoded, mat_start + 60 + 56).unwrap() as usize;
        assert_eq!(s_size, 92);
        assert_eq!(s_off % 16, 0);
        assert_eq!(word(&encoded, s_off).unwrap(), 1);
        assert_eq!(word(&encoded, s_off + 4).unwrap(), 8);
        assert_eq!(word(&encoded, s_off + 8).unwrap(), 21250);
        assert_eq!(word(&encoded, s_off + 12).unwrap(), ANIM_HEADER_BITS);
        assert_eq!(word(&encoded, s_off + 16).unwrap(), 28);
        assert_eq!(word(&encoded, s_off + 20).unwrap(), ANIM_NAME_HASH);
        assert_eq!(word(&encoded, s_off + 24).unwrap(), 32);
        assert_eq!(word(&encoded, s_off + 28).unwrap(), CB_MATERIAL_HASH);
        assert_eq!(word(&encoded, s_off + 32).unwrap(), CB_MATERIAL_HASH);
        assert_eq!(word(&encoded, s_off + 36).unwrap(), 0x0000_0216);
        assert_eq!(word(&encoded, s_off + 40).unwrap(), UV_ANIM_TARGET_UV0);
        let f = |at: usize| f32::from_bits(word(&encoded, at).unwrap());
        assert_eq!(word(&encoded, s_off + 44).unwrap(), 0);
        assert_eq!((f(s_off + 48), f(s_off + 52), f(s_off + 56), f(s_off + 60)), (0.0, 0.0, 1.0, 1.0));
        assert_eq!(word(&encoded, s_off + 68).unwrap(), 21250);
        assert_eq!((f(s_off + 72), f(s_off + 76), f(s_off + 80), f(s_off + 84)), (-1.0, 0.0, 1.0, 1.0));

        // Row 2: Flipbook -> 428B, 16-byte aligned, phase_cell = 6 -> cell 6 = (0.5, 0.25)
        let f_size = word(&encoded, mat_start + 120 + 48).unwrap() as usize;
        let f_off = word(&encoded, mat_start + 120 + 56).unwrap() as usize;
        assert_eq!(f_size, 428);
        assert_eq!(f_off % 16, 0);
        assert_eq!(word(&encoded, f_off + 36).unwrap(), 0x0000_1006);
        for i in 0..16usize {
            let k = f_off + 44 + i * 24;
            assert_eq!(word(&encoded, k).unwrap(), (i * 2) as u32);
            let cell = (i + 6) % 16;
            assert_eq!(f(k + 4), (cell % 4) as f32 * 0.25);
            assert_eq!(f(k + 8), (cell / 4) as f32 * 0.25);
        }
    }

    #[test]
    fn rejects_invalid_uv_anim_parameters() {
        assert!(encode_uv_anim_block(StageUvAnim::Scroll {
            duration: 0,
            delta_u: 1,
            delta_v: 0,
        })
        .is_err());
        assert!(encode_uv_anim_block(StageUvAnim::Scroll {
            duration: 100,
            delta_u: 0,
            delta_v: 0,
        })
        .is_err());
        assert!(encode_uv_anim_block(StageUvAnim::Flipbook {
            duration: 32,
            grid_cols: 1,
            grid_rows: 1,
            phase_cell: 0,
        })
        .is_err());
    }
}
