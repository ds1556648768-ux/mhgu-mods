//! Build GU 0x22 materials from static diffuse templates in a native MRL.
use crate::{arc::TEXTURE, binary::Fields};
use anyhow::{Context, Result, ensure};
use std::collections::BTreeMap;

const ALBEDO: u32 = 0xcd06f371;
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
        row[20..24].copy_from_slice(&0x923331d0u32.to_le_bytes());
    }
    Ok(())
}
/// Retarget a stock GU model-particle material to a Frontier atlas.
pub fn effect(template: &[u8], name: &str, atlas: &str, wrap: bool) -> Result<Vec<u8>> {
    ensure!(
        template.starts_with(b"MRL\0\x22\0\0\0")
            && word(template, 8)? == 1
            && word(template, 12)? == 1,
        "expected single-atlas effect material"
    );
    let texture = word(template, 20)? as usize;
    let material = word(template, 24)? as usize;
    ensure!(
        word(template, texture)? == TEXTURE && atlas.len() < 64,
        "invalid effect texture"
    );
    let mut out = template.to_vec();
    let path = out
        .get_mut(texture + 12..texture + 76)
        .context("short effect material path")?;
    path.fill(0);
    path[..atlas.len()].copy_from_slice(atlas.as_bytes());
    out.get_mut(material + 4..material + 8)
        .context("short material hash")?
        .copy_from_slice(&(!crc32fast::hash(name.as_bytes())).to_le_bytes());
    let block = word(template, material + 52)? as usize;
    for i in 0..(word(template, material + 24)? & 0xfff) as usize {
        let p = block + 12 * i;
        // Preserve the precompiled cm153_000 shader permutation. It reads
        // CBPrimEflEmu when paired with the stock IANonSkinBC vertex format.
        if word(template, p)? & 15 == 2 && word(template, p + 8)? == 0xcaa79222 {
            // AppShaderPackage's SSWrapLinear and SSClampLinear descriptors.
            out.patch(p + 4, if wrap { 0x7100317eu32 } else { 0x11dae184 });
        }
    }
    Ok(out)
}
/// Set CBMaterial.fDiffuseColor for each draw in an effect MRL. Keep
/// fTransparency, UV transforms and all shader permutations intact.
pub fn set_effect_diffuse(mrl: &mut [u8], colors: &[[f32; 4]]) -> Result<()> {
    ensure!(word(mrl, 8)? as usize == colors.len(), "effect material count mismatch");
    let start = word(mrl, 24)? as usize;
    for (i, color) in colors.iter().enumerate() {
        ensure!(color.iter().all(|v| v.is_finite()), "nonfinite effect diffuse");
        let row = start + 60 * i;
        let block = word(mrl, row + 52)? as usize;
        let mut found = false;
        for j in 0..(word(mrl, row + 24)? & 0xfff) as usize {
            let command = block + 12 * j;
            if word(mrl, command)? & 15 == 1 && word(mrl, command + 8)? == CB_MATERIAL_HASH {
                let offset = block + word(mrl, command + 4)? as usize;
                let dest = mrl.get_mut(offset..offset + 16).context("short effect CBMaterial")?;
                for (channel, value) in dest.as_chunks_mut::<4>().0.iter_mut().zip(color) {
                    channel.copy_from_slice(&value.to_le_bytes());
                }
                found = true;
                break;
            }
        }
        ensure!(found, "effect material {i} has no CBMaterial");
    }
    Ok(())
}

/// Assemble the stock model-particle shader for every draw strip of one FX mesh.
pub fn effect_set(
    template: &[u8],
    names: &[String],
    paths: &[String],
    wrap: bool,
) -> Result<Vec<u8>> {
    ensure!(
        !names.is_empty() && names.len() == paths.len(),
        "missing FX material binding"
    );
    if names.len() == 1 {
        return effect(template, &names[0], &paths[0], wrap);
    }
    let count = names.len();
    let rows = 28 + 76 * count;
    let mut out = template.get(..28).context("short effect MRL")?.to_vec();
    out.resize(rows + 60 * count, 0);
    out.patch(8, u32::try_from(count)?);
    out.patch(12, u32::try_from(count)?);
    out.patch(20, 28u32);
    out.patch(24, u32::try_from(rows)?);
    for (i, (name, path)) in names.iter().zip(paths).enumerate() {
        let single = effect(template, name, path, wrap)?;
        let texture = word(&single, 20)? as usize;
        let source_row = word(&single, 24)? as usize;
        let source_block = word(&single, source_row + 52)? as usize;
        let size = word(&single, source_row + 8)? as usize;
        let row = rows + 60 * i;
        out[28 + 76 * i..28 + 76 * (i + 1)].copy_from_slice(&single[texture..texture + 76]);
        out[row..row + 60].copy_from_slice(&single[source_row..source_row + 60]);
        out.resize(out.len().next_multiple_of(16), 0);
        let block = out.len();
        out.extend_from_slice(
            single
                .get(source_block..source_block + size)
                .context("short FX material block")?,
        );
        out.patch(row + 52, u32::try_from(block)?);
        // The original MRL has one bound texture. Keep unbound samplers at zero.
        for param in 0..(word(&out, row + 24)? & 0xfff) as usize {
            let field = block + param * 12;
            if word(&out, field)? & 15 == 3 && word(&out, field + 4)? == 1 {
                out.patch(field + 4, u32::try_from(i + 1)?);
            }
        }
    }
    Ok(out)
}

struct Template<'a> {
    row: &'a [u8],
    block: &'a [u8],
    slots: Vec<(usize, u32)>,
    has_cb_material: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SkinTemplate { Standard, Unlit, Sphere, ConstantFog }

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
        if word(row, 48)? != 0 && mode != SkinTemplate::ConstantFog {
            continue;
        }
        let start = word(row, 52)? as usize;
        let block = src
            .get(start..start + word(row, 8)? as usize)
            .context("invalid MRL parameter block")?;
        let n = (word(row, 24)? & 0xfff) as usize;
        let mut slots = vec![];
        let mut vertex_color = false;
        let mut vertex_alpha = false;
        for i in 0..n {
            if word(block, 12 * i)? & 15 == 3 {
                slots.push((12 * i + 4, word(block, 12 * i + 8)?));
            } else if mode == SkinTemplate::Unlit && word(block, 12 * i)? & 15 == 0 {
                let feature = word(block, 12 * i + 4)?;
                vertex_color |= feature == FEAT_CONSTANT_COLOR;
                vertex_alpha |= feature == FEAT_TRANSPARENCY_ALPHA_CONST;
            }
        }
        if mode == SkinTemplate::Unlit && !(word(row, 0)? == MAT_STAGE_CONSTANT && vertex_color && vertex_alpha) {
            continue;
        }
        if mode == SkinTemplate::ConstantFog && word(row, 0)? != MAT_STAGE_CONSTANT_FOG {
            continue;
        }
        if slots.iter().any(|&(_, h)| h == SPHERE) != (mode == SkinTemplate::Sphere) {
            continue;
        }
        if slots.iter().any(|&(_, h)| h == ALBEDO)
            && slots.iter().all(|&(_, h)| matches!(h, ALBEDO | SPECULAR | SPHERE))
        {
            let cut = ((word(row, 28)? >> 24) & 1) as usize;
            variants[cut].get_or_insert(Template {
                row,
                block,
                slots,
                has_cb_material: false,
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

/// Native shader variants and texture indices for each skinned draw material.
pub struct SkinMaps<'a> {
    pub template: &'a [u8],
    pub sphere: BTreeMap<u32, usize>,
    pub specular: BTreeMap<u32, usize>,
    pub constant_fog: std::collections::BTreeSet<u32>,
}

impl<'a> SkinMaps<'a> {
    pub fn new(template: &'a [u8]) -> Self {
        Self {
            template,
            sphere: BTreeMap::new(),
            specular: BTreeMap::new(),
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
    let unlit = unlit_template.map(|src| templates(src, SkinTemplate::Unlit)).transpose()?;
    let sphere = maps.map(|m| templates(m.template, SkinTemplate::Sphere)).transpose()?;
    let mut constant = maps.map(|m| templates(m.template, SkinTemplate::ConstantFog)).transpose()?;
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
        let spec = maps.and_then(|maps| maps.specular.get(&index).copied()).unwrap_or(specular);
        let choice = match blend {
            None if env.is_some() => sphere.as_ref().and_then(|v| v[m.cutout as usize].as_ref()),
            None if maps.is_some_and(|maps| maps.constant_fog.contains(&index)) =>
                constant.as_ref().and_then(|v| v[m.cutout as usize].as_ref()),
            Some(SkinBlend::InverseSourceColor) => unlit.as_ref().and_then(|t| t[0].as_ref()),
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
            out.patch(row + 20, RS_MESH);
            out.patch(row + 28, 0x8f90_0000u32);
        }
        out.resize(out.len().next_multiple_of(16), 0);
        let pos = out.len();
        // Copy only the static parameters, never a donor's eye animation.
        out.patch(row + 48, 0);
        out.patch(row + 52, pos.try_into()?);
        out.patch(row + 56, 0);
        out.extend(t.block);
        for &(off, h) in &t.slots {
            let idx = match h {
                ALBEDO => m.albedo,
                SPHERE => env.context("missing skin sphere map")?,
                _ => spec,
            };
            ensure!(idx < paths.len(), "invalid map for {}", m.name);
            out.patch(pos + off, (idx + 1).try_into()?);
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

const MAT_STAGE_STD: u32 = 0x5fb0_ebe4; // nDraw::MaterialStd (lit stage terrain)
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
const RS_MESH_BIAS4: u32 = 0x6d68_41c6; // RSMeshBias4 (cull back + bias)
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
            let mut has_cb_material = false;
            for i in 0..n {
                let cmd = word(block, 12 * i)? & 15;
                let val = word(block, 12 * i + 4)?;
                let h = word(block, 12 * i + 8)?;
                if cmd == 3 {
                    slots.push((12 * i + 4, h));
                } else if cmd == 1 && h == CB_MATERIAL_HASH {
                    has_cb_material = true;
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
                has_cb_material,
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
    let mat_start = 28 + 76 * paths.len();
    let mut out = b"MRL\0".to_vec();
    for n in [
        0x22,
        materials.len().try_into()?,
        paths.len().try_into()?,
        header_word16.unwrap_or(0),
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

    for (i, m) in materials.iter().enumerate() {
        ensure!(m.albedo < paths.len(), "missing albedo for {}", m.name);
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

        let is_trans_depth = matches!(m.blend, StageBlendMode::AlphaBlend | StageBlendMode::Additive);
        let bs = match m.blend {
            StageBlendMode::Opaque | StageBlendMode::Cutout => BS_SOLID,
            StageBlendMode::AlphaBlend => BS_BLEND_ALPHA,
            StageBlendMode::Additive => BS_ADD_ALPHA,
        };
        let ds = if is_trans_depth {
            DS_ZTEST
        } else {
            DS_ZTEST_WRITE
        };
        let rs = if m.two_sided {
            RS_MESH_CN
        } else if is_trans_depth {
            RS_MESH_BIAS4
        } else {
            RS_MESH
        };
        let pass_word = match m.blend {
            StageBlendMode::Opaque => 0x8c80_0000,
            StageBlendMode::Cutout => 0x8d90_8000,
            StageBlendMode::AlphaBlend | StageBlendMode::Additive => {
                if m.two_sided {
                    0x8f90_0000
                } else {
                    0x8f94_0000
                }
            }
        };

        let row = mat_start + i * 60;
        out[row..row + 60].copy_from_slice(t.row);
        out.patch(row + 4, !crc32fast::hash(m.name.as_bytes()));
        out.patch(row + 12, bs);
        out.patch(row + 16, ds);
        out.patch(row + 20, rs);
        out.patch(row + 28, pass_word);

        out.resize(out.len().next_multiple_of(16), 0);
        let pos = out.len();
        out.patch(row + 52, pos.try_into()?);
        out.patch(row + 56, 0);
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
            if word(&out, p)? & 15 == 2 && word(&out, p + 8)? == SAMPLER_ALBEDO_HASH {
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

        if let Some(anim_bytes) = encode_uv_anim_block(m.uv_anim)? {
            ensure!(
                t.has_cb_material,
                "stage MRL template for {} missing CBMaterial (0x6c801214)",
                m.name
            );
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
    fn effect_diffuse_keeps_materials_separate_and_preserves_uv() {
        let mut template = synthetic_template_mrl(&[(MAT_STAGE_STD, 0, &[], false)]);
        let row = word(&template, 24).unwrap() as usize;
        let base = word(&template, row + 52).unwrap() as usize;
        template.resize(base + 0xa0 + 128, 0);
        template.patch(row + 8, 0xa0u32 + 128);
        let mut data = effect_set(&template, &["a".into(), "b".into()], &["ta".into(), "tb".into()], true).unwrap();
        let mut expected = data.clone();
        let colors = [[0.7, 0.7, 0.7, 1.], [0.8, 0.9, 0.8, 1.]];
        set_effect_diffuse(&mut data, &colors).unwrap();
        for (index, color) in colors.iter().enumerate() {
            let row = word(&expected, 24).unwrap() as usize + index * 60;
            let offset = word(&expected, row + 52).unwrap() as usize + 0xa0;
            for (i, value) in color.iter().enumerate() {
                expected.patch(offset + i * 4, value.to_bits());
            }
        }
        assert_eq!(data, expected);
        assert!(set_effect_diffuse(&mut data, &colors[..1]).is_err());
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
