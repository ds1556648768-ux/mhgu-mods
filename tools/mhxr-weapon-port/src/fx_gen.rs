//! Direct port of MHXR native Accel Axe VFX (`acaxe_*.efl`, 3D effect `.mod`/`.mrl`, `.tex` v9, `.ean`)
//! Author / Credit: knivesphere (Bilibili / B站ID: knivesphere)
//! into Switch MHGU `EFL` (0x20120306) + `PEL` (`effect\xr_ax\particles`) + `MOD`/`MRL`/`TEX`/`EAN`.
use anyhow::{Context, Result, bail, ensure};
use glam::{Vec2, Vec3};
use mhgu_resource::{
    arc::{self, Asset},
    model::{self, StaticPart, Vertex},
    mrl, tex,
};
use mhxr_resource::tex_v9;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

pub const EFL_KIND: u32 = 0x6d5ae854;
pub const PEL_KIND: u32 = 0x5a525c16;
pub const EAN_KIND: u32 = 0x4e397417;

/// Logical route, source EFL, XR generator mask and entry frame. Repeated effects share
/// their converted EFL, while each PEL row keeps its own selector and mask.
const VFX_ROUTES: &[(&str, &str, u32, u32)] = &[
    ("BurnerNormal", "acaxe_000", 1, 0),
    ("BurnerFullAccel", "acaxe_000", 2, 0),
    ("ChargeNormal", "acaxe_001", 1, 0),
    ("ChargeFullAccel", "acaxe_001", 2, 0),
    ("JetJump", "acaxe_1021_0", 1, 0),
    ("JetDashStart", "acaxe_1025_0", 1, 0),
    ("JetDashLoop", "acaxe_1026_0", 1, 0),
    ("SlashX1", "acaxe_1101_0", 1, 0),
    ("SlashX2", "acaxe_1102_0", 1, 0),
    ("SlashX3", "acaxe_1103_0", 1, 0),
    ("BurstA1Normal", "acaxe_1104_0", 1, 0),
    ("BurstA1FullAccel", "acaxe_1104_0", 2, 0),
    ("RisingA2", "acaxe_1105_0", 1, 0),
    ("DashSlash", "acaxe_1106_0", 1, 0),
    ("AirSlashX", "acaxe_1107_0", 1, 0),
    ("AirBurstHover", "acaxe_1109_0", 1, 0),
    ("AirBurstDive", "acaxe_1110_0", 1, 0),
    ("AirBurstLand", "acaxe_1111_0", 1, 0),
    ("DashPivot", "acaxe_1112_0", 1, 0),
    ("HyperDashSlash", "acaxe_1114_0", 1, 0),
    ("FullBurstNormal", "acaxe_1120_0", 2, 0),
    ("FullBurstFullAccel", "acaxe_1120_0", 1, 0),
    ("BackAvoid", "acaxe_1121_0", 1, 0),
    ("FullAccel", "acaxe_1122_0", 1, 0),
    ("DrawJetDash", "acaxe_1142_0", 1, 0),
    ("SpinningBurst", "acaxe_1302_0", 1, 0),
    ("AirDashSlash", "acaxe_1301_0", 1, 0),
    ("ChargeStageFlash", "acaxe_010", 1, 0),
    ("ChargeFullFlash", "acaxe_010", 2, 0),
    ("ChargeReleaseFlash", "acaxe_1122_0", 1, 0),
    // Keep existing PEL selectors stable. These actions skip the start of the clip.
    ("DrawSlash", "acaxe_1101_0", 1, 20),
    ("DashCombo2", "acaxe_1102_0", 1, 24),
    ("LateSlashX3", "acaxe_1103_0", 1, 26),
    ("DrawBurstNormal", "acaxe_1104_0", 1, 22),
    ("DrawBurstFullAccel", "acaxe_1104_0", 2, 22),
    ("JetWake", "acaxe_1026_0", 1, 0),
    ("JetCoast", "acaxe_1026_0", 1, 0),
];

fn u16_le(b: &[u8], at: usize) -> Result<u16> {
    Ok(u16::from_le_bytes(
        b.get(at..at + 2).context("short u16")?.try_into()?,
    ))
}
fn i16_le(b: &[u8], at: usize) -> Result<i16> {
    Ok(i16::from_le_bytes(
        b.get(at..at + 2).context("short i16")?.try_into()?,
    ))
}
fn u32_le(b: &[u8], at: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(
        b.get(at..at + 4).context("short u32")?.try_into()?,
    ))
}
fn u64_le(b: &[u8], at: usize) -> Result<usize> {
    Ok(u64::from_le_bytes(b.get(at..at + 8).context("short u64")?.try_into()?) as usize)
}
fn f32_le(b: &[u8], at: usize) -> Result<f32> {
    Ok(f32::from_le_bytes(
        b.get(at..at + 4).context("short f32")?.try_into()?,
    ))
}

/// Use compact GU names, keyed by full source paths to avoid stem collisions.
fn effect_path(map: &mut BTreeMap<String, String>, source: &str, prefix: &str) -> String {
    let id = map.len();
    map.entry(source.to_owned())
        .or_insert_with(|| format!(r"effect\xr_ax\{prefix}{id}"))
        .clone()
}

fn crc32_ieee(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn load_effect_mrl_template(mhgu_romfs: &Path) -> Result<Vec<u8>> {
    let em_arc = mhgu_romfs.join("nativeNX/arc/enemy/em003_00.arc");
    let raw = fs::read(&em_arc).with_context(|| format!("read {}", em_arc.display()))?;
    let entry = arc::entries(&raw)?
        .into_iter()
        .find(|e| e.kind == arc::MATERIAL && e.name == r"effect\base\cm153_000")
        .context("missing effect\\base\\cm153_000 MRL template in em003_00.arc")?;
    entry.unpack()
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

/// Read a null-terminated ASCII path from a 64-byte fixed EFL slot, rewrite it in place,
/// and return the original path if non-empty.
fn rewrite_efl_slot(
    slot: &mut [u8],
    prefix: &str,
    collected: &mut BTreeMap<String, String>,
) -> Result<()> {
    let end = slot.iter().position(|&b| b == 0).unwrap_or(slot.len());
    if end == 0 {
        return Ok(());
    }
    let orig = std::str::from_utf8(&slot[..end])
        .context("non-UTF8 EFL asset path")?
        .to_owned();
    if !orig.starts_with("effect\\") {
        return Ok(());
    }
    let dst = effect_path(collected, &orig, prefix);
    ensure!(dst.len() < slot.len(), "rewritten EFL path too long: {dst}");
    slot.fill(0);
    slot[..dst.len()].copy_from_slice(dst.as_bytes());
    Ok(())
}

/// Calibrated VFX brightness + opacity + spatial scale presets selectable via `VFX_PRESET=A|B|C`.
#[derive(Clone, Copy)]
struct VfxPreset {
    name: &'static str,
    scale_slash: f32,
    scale_burst: f32,
    scale_aura: f32,
    /// Texture pixel RGB & Alpha multipliers (normal & high-glare flash assets)
    tex_rgb: f32,
    tex_alpha: f32,
    tex_glare_rgb: f32,
    tex_glare_alpha: f32,
    white_core_thresh: u8,
    white_core_damp: f32,
    /// EFL particle `po+72`/`po+76` RGB & Alpha multipliers + heavy multi-layer floor (`n0 >= 12`)
    efl_rgb: f32,
    efl_alpha: f32,
    efl_heavy_floor: f32,
    /// 3D FX MOD vertex color RGB & Alpha multipliers
    mod_rgb: f32,
    mod_alpha: f32,
    mod_glare_rgb: f32,
    mod_glare_alpha: f32,
}

fn active_vfx_preset() -> VfxPreset {
    match std::env::var("VFX_PRESET")
        .unwrap_or_else(|_| "A+".to_owned())
        .trim()
        .to_ascii_uppercase()
        .as_str()
    {
        // 方案 A：柔和防泛光版（保留完整火光层次，压掉白核刺眼过曝与多层叠加泛白）
        "A" => VfxPreset {
            name: "A-柔和防泛光",
            scale_slash: 0.72,
            scale_burst: 0.66,
            scale_aura: 0.62,
            tex_rgb: 0.62,
            tex_alpha: 0.65,
            tex_glare_rgb: 0.48,
            tex_glare_alpha: 0.38,
            white_core_thresh: 180,
            white_core_damp: 0.72,
            efl_rgb: 0.78,
            efl_alpha: 0.78,
            efl_heavy_floor: 0.62,
            mod_rgb: 0.80,
            mod_alpha: 0.72,
            mod_glare_rgb: 0.56,
            mod_glare_alpha: 0.36,
        },
        // 方案 B：通透护眼版（清晰通透不糊眼，兼顾爆破爽感与怪物动作可读性）
        "B" => VfxPreset {
            name: "B-通透护眼",
            scale_slash: 0.66,
            scale_burst: 0.60,
            scale_aura: 0.58,
            tex_rgb: 0.50,
            tex_alpha: 0.50,
            tex_glare_rgb: 0.38,
            tex_glare_alpha: 0.28,
            white_core_thresh: 170,
            white_core_damp: 0.65,
            efl_rgb: 0.66,
            efl_alpha: 0.62,
            efl_heavy_floor: 0.50,
            mod_rgb: 0.68,
            mod_alpha: 0.58,
            mod_glare_rgb: 0.46,
            mod_glare_alpha: 0.26,
        },
        // 方案 C：极简清爽微光版（低亮度+高通透，贴近 MHGU 本家半透明刀光质感，视野最清爽）
        "C" => VfxPreset {
            name: "C-极简清爽微光",
            scale_slash: 0.60,
            scale_burst: 0.54,
            scale_aura: 0.52,
            tex_rgb: 0.38,
            tex_alpha: 0.36,
            tex_glare_rgb: 0.28,
            tex_glare_alpha: 0.18,
            white_core_thresh: 160,
            white_core_damp: 0.58,
            efl_rgb: 0.54,
            efl_alpha: 0.48,
            efl_heavy_floor: 0.42,
            mod_rgb: 0.58,
            mod_alpha: 0.44,
            mod_glare_rgb: 0.36,
            mod_glare_alpha: 0.18,
        },
        // 方案 A+（当前默认）：1:1 对齐斧刃轨迹（scale_slash/burst = 1.0，改为网格内缘收窄不缩半径！）
        _ => VfxPreset {
            name: "A+-炮击喷火增强斩击修身",
            scale_slash: 1.0,
            scale_burst: 1.0,
            scale_aura: 0.95,
            tex_rgb: 0.70,
            tex_alpha: 0.88,
            tex_glare_rgb: 0.54,
            tex_glare_alpha: 0.56,
            white_core_thresh: 185,
            white_core_damp: 0.76,
            efl_rgb: 0.86,
            efl_alpha: 0.94,
            efl_heavy_floor: 0.78,
            mod_rgb: 0.86,
            mod_alpha: 0.92,
            mod_glare_rgb: 0.62,
            mod_glare_alpha: 0.54,
        },
    }
}

fn preset_efl_scale(efl_stem: &str, p: VfxPreset) -> f32 {
    match efl_stem {
        // Item 17: Weaken slash VFX via smaller spatial width/scale (NOT lower opacity!)
        "acaxe_1101_0" | "acaxe_1102_0" | "acaxe_1103_0" | "acaxe_1106_0" | "acaxe_1107_0" => {
            p.scale_slash
        }
        // Item 17: Boost burst/explosion VFX presence!
        "acaxe_1104_0" | "acaxe_1105_0" | "acaxe_1111_0" | "acaxe_1114_0" | "acaxe_1120_0"
        | "acaxe_1301_0" | "acaxe_1302_0" | "acaxe_1121_0" | "acaxe_1021_0" => p.scale_burst,
        // Item 3 & 17: 3-nozzle axe flames (`acaxe_000`) & charge stage flashes (`acaxe_010`)
        "acaxe_000" => 1.0,
        "acaxe_010" => 0.85,
        // Dash startup/pivot thrusters keep true world placement behind the axe.
        "acaxe_1025_0" | "acaxe_1112_0" | "acaxe_1142_0" => p.scale_aura * 0.95,
        _ => p.scale_aura,
    }
}

fn is_glare_flash_asset(name: &str) -> bool {
    name.contains("qe010_hit")
        || name.contains("qe010_maru")
        || name.contains("qe010_bom")
        || name.contains("qe000_40")
        || name.contains("qe000_41")
}

/// Apply active preset brightness (RGB) + opacity (Alpha) + white-core anti-Bloom curve to FX TEX.
fn tune_fx_texture(rgba: &mut [u8], source: &str, p: VfxPreset) {
    let glare = is_glare_flash_asset(source);
    let (rgb_mul, a_mul) = if glare {
        (p.tex_glare_rgb, p.tex_glare_alpha)
    } else {
        (p.tex_rgb, p.tex_alpha)
    };
    // Mobile jet sheets carry bright RGB even in fully transparent padding.
    // Keep that padding out of GU's filtered edges without changing the tint
    // or applying the alpha curve twice to the visible part of the flame.
    let jet = source.ends_with("qe003_803_01_BM")
        || source.ends_with("qe003_006_BM")
        || source.contains("qe010_hit");
    for px in rgba.chunks_exact_mut(4) {
        let a = (f32::from(px[3]) * a_mul).round().clamp(0.0, 255.0) as u8;
        if px[3] == 0 || (jet && a == 0) {
            if jet {
                px.fill(0);
            }
            continue;
        }
        let min_c = px[0].min(px[1]).min(px[2]);
        let white_damp = if min_c > p.white_core_thresh {
            p.white_core_damp
        } else {
            1.0f32
        };
        let rm = rgb_mul * white_damp;
        px[0] = ((f32::from(px[0]) * rm).round().clamp(0.0, 255.0)) as u8;
        px[1] = ((f32::from(px[1]) * rm).round().clamp(0.0, 255.0)) as u8;
        px[2] = ((f32::from(px[2]) * rm).round().clamp(0.0, 255.0)) as u8;
        px[3] = a;
    }
}

fn scale_efl_rgba(slot: &mut [u8], rgb_mul: f32, a_mul: f32) {
    let r = slot[0];
    let g = slot[1];
    let b = slot[2];
    let a = slot[3];
    if (r | g | b | a) == 0 {
        return;
    }
    let min_c = r.min(g).min(b);
    // Compress pure-white emitter tints extra gently so saturation stays vivid while glare vanishes
    let white_damp = if min_c > 200 { 0.85 } else { 1.0 };
    let rm = rgb_mul * white_damp;
    slot[0] = (f32::from(r) * rm).round().clamp(0.0, 255.0) as u8;
    slot[1] = (f32::from(g) * rm).round().clamp(0.0, 255.0) as u8;
    slot[2] = (f32::from(b) * rm).round().clamp(0.0, 255.0) as u8;
    slot[3] = (f32::from(a) * a_mul).round().clamp(1.0, 255.0) as u8;
}

fn scale_f32_le(buf: &mut [u8], at: usize, factor: f32) -> Result<()> {
    let v = f32_le(buf, at)?;
    if v.is_finite() && v != 0.0 {
        buf[at..at + 4].copy_from_slice(&(v * factor).to_le_bytes());
    }
    Ok(())
}

/// Convert an MHXR `EFL` (0x20120814) to MHGU `EFL` (0x20120306), rewriting all embedded
/// `MOD` / `TEX` / `EAN` references into `effect\xr_ax\...` and applying preset scale + RGBA damping.
fn convert_efl(
    efl_stem: &str,
    raw: &[u8],
    scale: f32,
    p: VfxPreset,
    mod_refs: &mut BTreeMap<String, String>,
    tex_refs: &mut BTreeMap<String, String>,
    ean_refs: &mut BTreeMap<String, String>,
) -> Result<Vec<u8>> {
    ensure!(
        raw.len() >= 48 && &raw[..4] == b"EFL\0",
        "expected MHXR EFL"
    );
    let mut out = raw.to_vec();
    out[4..8].copy_from_slice(&0x2012_0306u32.to_le_bytes());
    let n0 = usize::from(u16_le(&out, 16)?);
    let nj = usize::from(u16_le(&out, 18)?);
    // Multi-layer additive damping: heavy finisher EFLs (20–66 layers like 1120_0 / 1114_0 / 1302_0)
    // stack additively into MHGU Bloom unless alpha & RGB are attenuated smoothly by layer count!
    let layer_damp = if n0 > 10 {
        (10.0 / (n0 as f32)).sqrt().clamp(p.efl_heavy_floor, 1.0)
    } else {
        1.0
    };
    let efl_rgb = p.efl_rgb * (0.5 + 0.5 * layer_damp);
    let efl_alpha = p.efl_alpha * layer_damp;
    let body = &mut out[48..];

    // V5 Items 1, 2 & 24: Specialized EFL shaping for:
    // - `acaxe_001`: Floor expanding ring ONLY (`G04`), zero body flames!
    // - `acaxe_000`: 3 CRISP, DISTINCT nozzle flames on `+Y` open hatch (`G03..05` Orange, `G11..13` Blue);
    //   disable ALL oversized sphere blobs (`G00,G06,G07,G08,G14,G15(-Y backwards blue!),G16,G17,G18`)!
    // - `acaxe_010`: Disable `G00` (persistent PINK orb with loop bit `0x4`!), `G01` (huge trail),
    //   `G02` (53x giant sphere), `G03`, and clear persistent `0x4` loop bit on ALL blocks so charge
    //   stage/complete flashes NEVER stick to the hunter!
    if efl_stem == "acaxe_001" && n0 == 12 {
        for gi in 0..n0 {
            let w0 = u32_le(body, gi * 16)?;
            let blk = ((w0 >> 12) as usize) * 16;
            let mask: u32 = if gi == 4 { 3 } else { 0 };
            body[blk..blk + 4].copy_from_slice(&mask.to_le_bytes());
        }
    } else if efl_stem == "acaxe_000" && n0 == 19 && nj == 15 {
        // Keep ONLY 3 distinct orange flames (`G03..05` + subtle smoke `G02`) & 3 distinct blue flames
        // (`G11..13` + subtle smoke `G10`)! Disable ALL giant sphere blobs (`G00,G01,G06,G07,G08,G09,G14,
        // G15 @ Y=-20 blade side!, G16, G17, G18`) that merged the 3 flames into 1 blob & bled blue behind!
        // IMPORTANT: Preserve Capcom's EXACT original `J02..J10` positions (`Y=+60` Orange, `Y=+180` Blue):
        // in MT Framework `pt=1`, the emitter anchor is at the flame TIP and extends inward along `q*(0,0,+1) = -Y`
        // so all 3 orange flames (`43cm`) and 3 blue flames (`163cm`) land their roots right on the 3 open `+Y`
        // metallic nozzles (`Y=+17.5`, `Z=88/105/122`) and fan cleanly OUTWARD along `+Y`!
        for gi in 0..n0 {
            let keep = matches!(gi, 2 | 3 | 4 | 5 | 10 | 11 | 12 | 13);
            if !keep {
                let w0 = u32_le(body, gi * 16)?;
                let blk = ((w0 >> 12) as usize) * 16;
                body[blk..blk + 4].copy_from_slice(&0u32.to_le_bytes());
            }
        }
    } else if efl_stem == "acaxe_010" && n0 == 15 {
        for gi in 0..n0 {
            let w0 = u32_le(body, gi * 16)?;
            let blk = ((w0 >> 12) as usize) * 16;
            // Clear persistent loop bit `0x4` on `blk + 8` everywhere in `acaxe_010`!
            let flags = u32_le(body, blk + 8)?;
            body[blk + 8..blk + 12].copy_from_slice(&(flags & !0x4).to_le_bytes());
            // Strip G00 (pink persistent orb!), G01 (giant ribbon), G02 (53x sphere), G03 (core sphere)
            if matches!(gi, 0 | 1 | 2 | 3) {
                body[blk..blk + 4].copy_from_slice(&0u32.to_le_bytes());
            }
        }
    }

    let mut visited_pt = BTreeSet::new();
    for gi in 0..n0 {
        let w1 = u32_le(body, gi * 16 + 4)?;
        let pt = (w1 & 0xff) as u8;
        let po = (w1 >> 8) as usize;
        if !visited_pt.insert((pt, po)) {
            continue;
        }
        // Per-generator scale tuning for `acaxe_000` (3 distinct expressive jets, zero merge-blob!)
        // and `acaxe_001` (crisp expanding floor shockwave ring).
        let g_scale = if efl_stem == "acaxe_000" {
            match gi {
                3..=5 => 1.0,   // 3 crisp distinct orange nozzle flames (exact Capcom length/anchor!)
                11..=13 => 1.0, // 3 crisp distinct blue overdrive nozzle flames (exact Capcom length/anchor!)
                _ => 0.45,      // subtle exhaust smoke
            }
        } else if efl_stem == "acaxe_001" && gi == 4 {
            scale * 1.15
        } else {
            scale
        };
        let (g_rgb, g_alpha) = if efl_stem == "acaxe_000" && matches!(gi, 3..=5 | 11..=13) {
            (1.0, 1.0)
        } else {
            (efl_rgb, efl_alpha)
        };
        match pt {
            5 => {
                // Model particle: RGBA at +72/+76, MOD path at +80..+144, scale at +40..+56
                scale_efl_rgba(&mut body[po + 72..po + 76], g_rgb, g_alpha);
                scale_efl_rgba(&mut body[po + 76..po + 80], g_rgb, g_alpha);
                rewrite_efl_slot(&mut body[po + 80..po + 144], "m", mod_refs)?;
                for off in [40, 44, 48, 52] {
                    scale_f32_le(body, po + off, g_scale)?;
                }
            }
            0 | 1 | 2 | 20 => {
                // Billboard / Ribbon / Trail: RGBA at +72/+76, TEX at +112..+176, EAN at +304..+368
                scale_efl_rgba(&mut body[po + 72..po + 76], g_rgb, g_alpha);
                scale_efl_rgba(&mut body[po + 76..po + 80], g_rgb, g_alpha);
                rewrite_efl_slot(&mut body[po + 112..po + 176], "t", tex_refs)?;
                rewrite_efl_slot(&mut body[po + 304..po + 368], "a", ean_refs)?;
                for off in [40, 44, 48, 52] {
                    scale_f32_le(body, po + off, g_scale)?;
                }
            }
            _ => {}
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

/// Parse MHXR MRL v0x32 to map `(!crc32(mat_name)) -> texture path`.
fn parse_mhxr_mrl_textures(mrl_bytes: &[u8]) -> Result<BTreeMap<u32, String>> {
    ensure!(
        mrl_bytes.len() >= 40 && &mrl_bytes[..4] == b"MRL\0",
        "expected MHXR MRL"
    );
    let mat_cnt = u32_le(mrl_bytes, 8)? as usize;
    let tex_cnt = u32_le(mrl_bytes, 12)? as usize;
    let tex_off = u64_le(mrl_bytes, 24)?;
    let mat_off = u64_le(mrl_bytes, 32)?;
    let mut texs = Vec::with_capacity(tex_cnt);
    for i in 0..tex_cnt {
        let to = tex_off + i * 80;
        let slice = mrl_bytes
            .get(to + 16..to + 80)
            .context("short MHXR MRL tex")?;
        let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
        texs.push(String::from_utf8_lossy(&slice[..end]).into_owned());
    }
    let mut map = BTreeMap::new();
    for i in 0..mat_cnt {
        let mo = mat_off + i * 48;
        let crc = u32_le(mrl_bytes, mo + 8)?;
        if let Some(t) = texs.get(i) {
            map.insert(crc, t.clone());
        }
    }
    Ok(map)
}

/// Convert an MHXR static effect `.mod` v5 (`bones = 0`, `stride = 24` or `28`) + `.mrl`
/// into Switch MHGU `static_colored` MOD + `effect_set` MRL, returning any newly referenced textures.
fn convert_effect_mod(
    mod_bytes: &[u8],
    mrl_bytes: &[u8],
    mrl_template: &[u8],
    src_mod_path: &str,
    dst_mod_path: &str,
    p: VfxPreset,
    tex_refs: &mut BTreeMap<String, String>,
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
    let mrl_tex_map = parse_mhxr_mrl_textures(mrl_bytes)?;

    let mut verts: Vec<Vertex> = Vec::new();
    let mut colors: Vec<[f32; 4]> = Vec::new();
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
            colors.push(rgba);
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

    let mut final_tex_paths = Vec::with_capacity(mat_cnt);
    for name in &orig_mat_names {
        let crc = !crc32_ieee(name.as_bytes());
        let orig_tex = mrl_tex_map
            .get(&crc)
            .with_context(|| format!("effect MRL missing texture binding for {name}"))?;
        final_tex_paths.push(effect_path(tex_refs, orig_tex, "t"));
    }

    let glare_mod = src_mod_path.contains("qe010_bom") || src_mod_path.contains("qe010_000");
    let (mr, ma) = if glare_mod {
        (p.mod_glare_rgb, p.mod_glare_alpha)
    } else {
        (p.mod_rgb, p.mod_alpha)
    };
    for c in &mut colors {
        c[0] *= mr;
        c[1] *= mr;
        c[2] *= mr;
        c[3] = (c[3] * ma).min(1.0);
    }

    // Keep the outer edge of the 3D crescent slash arcs (`m_acaxe_000` / `m_acaxe_001`) locked at
    // 100.0% radius (`~225cm`, dead-on the axe blade!) while slimming ONLY the inner ribbon band
    // width to 58% so slashes look sleek & never detach from the axe!
    if src_mod_path.ends_with("acaxe_000") || src_mod_path.ends_with("acaxe_001") {
        let r_max = verts
            .iter()
            .map(|v| v.position.y.hypot(v.position.z))
            .fold(0.0f32, f32::max);
        if r_max > 0.1 {
            for v in &mut verts {
                let r = v.position.y.hypot(v.position.z);
                if r > 1e-4 {
                    let r_new = r_max - (r_max - r) * 0.58;
                    let ratio = r_new / r;
                    v.position.y *= ratio;
                    v.position.z *= ratio;
                }
                v.position.x *= 0.72;
            }
        }
    }

    let parts: Vec<_> = draws
        .iter()
        .map(|&(group, material, ref strip)| StaticPart {
            group,
            material,
            strip,
        })
        .collect();
    let mut mrl_out = mrl::effect_set(mrl_template, &orig_mat_names, &final_tex_paths, true)?;
    mrl::show_backfaces(&mut mrl_out)?;
    let mod_out = model::static_colored_parts(&verts, &parts, &orig_mat_names, Some(&colors))?;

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

/// Build all MHXR Accel Axe native VFX assets (TEX -> EAN -> MRL -> MOD -> EFL -> PEL)
/// in strict bottom-up sequential dependency order required by GU's archive parser!
pub fn build_all(
    extracted_ios: &Path,
    extracted_and: &Path,
    mhgu_romfs: &Path,
    out: &Path,
) -> Result<Vec<Asset>> {
    let preset = active_vfx_preset();
    let mrl_template = load_effect_mrl_template(mhgu_romfs)?;
    let base_proof = load_pel_proof(mhgu_romfs)?;

    let mut mod_refs: BTreeMap<String, String> = BTreeMap::new();
    let mut tex_refs: BTreeMap<String, String> = BTreeMap::new();
    let mut ean_refs: BTreeMap<String, String> = BTreeMap::new();
    let mut efl_assets: Vec<Asset> = Vec::new();
    let mut mrl_assets: Vec<Asset> = Vec::new();
    let mut mod_assets: Vec<Asset> = Vec::new();
    let mut ean_assets: Vec<Asset> = Vec::new();
    let mut tex_assets: Vec<Asset> = Vec::new();
    let mut built_efls = BTreeMap::new();
    let mut outer_wake = None;
    let mut routes = Vec::new();
    let mut starts = Vec::new();
    let mut bindings =
        String::from("#[repr(usize)]\n#[derive(Clone, Copy, PartialEq, Eq)]\npub enum Route {\n");

    // 1. Parse & convert all unique MHXR EFL files (discovers MOD/TEX/EAN refs) + build PEL rows
    let mut pel_rows: Vec<u8> = Vec::new();
    for (route_idx, &(label, efl_stem, mask, start)) in VFX_ROUTES.iter().enumerate() {
        // Preserve existing PEL selectors, including the gap for retired rear flames.
        let selector = match label {
            "JetWake" => 46,
            "JetCoast" => 47,
            _ => u16::try_from(route_idx + usize::from(route_idx >= 7))?,
        };
        bindings.push_str(&format!("    {label} = {route_idx},\n"));
        starts.push(start);
        routes.extend(selector.to_le_bytes());
        routes.extend(1u16.to_le_bytes());
        let (variant, size, brightness, opacity) = match label {
            "JetDashLoop" => ("", 1.32, 1.28, 1.36),
            "JetWake" => ("wake", 1.0, 1.0, 1.0),
            "JetCoast" => ("coast", 0.82, 0.75, 0.12),
            _ => ("", 1.0, 1.0, 1.0),
        };
        let key = format!("{efl_stem}@{start}{variant}");
        let dst_efl_path = effect_path(&mut built_efls, &key, "e");
        if built_efls.len() > efl_assets.len() {
            let src = extracted_ios.join(format!("effect/efl/wp/acaxe/{efl_stem}.efl"));
            let raw = fs::read(&src).with_context(|| format!("read {}", src.display()))?;
            // Concentric model wakes must not overlap on the same surface.
            let scale = preset_efl_scale(efl_stem, preset) * size;
            let mut converted = convert_efl(
                efl_stem,
                &raw,
                scale,
                preset,
                &mut mod_refs,
                &mut tex_refs,
                &mut ean_refs,
            )
            .with_context(|| format!("convert EFL {efl_stem}"))?;
            if start != 0 {
                skip_joint_waits(&mut converted, start)?;
            }
            if efl_stem == "acaxe_1026_0" {
                let word = u32_le(&converted, 52)?;
                ensure!(u16_le(&converted, 16)? == 1 && word & 255 == 5);
                let at = 48 + (word >> 8) as usize;
                if label == "JetDashLoop" {
                    outer_wake = Some((efl_assets.len(), at + 80));
                }
                for offset in [72, 76] {
                    scale_efl_rgba(
                        &mut converted[at + offset..at + offset + 4],
                        brightness,
                        opacity,
                    );
                }
            }
            efl_assets.push(Asset {
                name: dst_efl_path.clone(),
                kind: EFL_KIND,
                data: converted,
            });
        }
        let mut proof = base_proof;
        // Selector index at +48, EFL generator bitmask at +72..+76!
        proof[48..50].copy_from_slice(&selector.to_le_bytes());
        proof[72..76].copy_from_slice(&mask.to_le_bytes());
        pel_rows.push(u8::try_from(dst_efl_path.len())?);
        pel_rows.extend_from_slice(dst_efl_path.as_bytes());
        pel_rows.push(0); // empty script
        pel_rows.extend_from_slice(&proof);
    }

    // Encode PEL (`effect\xr_ax\particles`): group 0 = 0, group 1 = VFX_ROUTES.len(), group 2 = 0
    let mut pel = Vec::with_capacity(20 + pel_rows.len());
    pel.extend_from_slice(b"PEL\0\x0f\0\0\0");
    pel.extend_from_slice(&0u32.to_le_bytes());
    pel.extend_from_slice(&(VFX_ROUTES.len() as u32).to_le_bytes());
    pel.extend_from_slice(&pel_rows);
    pel.extend_from_slice(&0u32.to_le_bytes());
    let pel_asset = Asset {
        name: r"effect\xr_ax\particles".to_owned(),
        kind: PEL_KIND,
        data: pel,
    };

    // 2. Convert all 3D effect MODs + MRLs (also discovers their texture references!)
    // The wake mesh is shared with other effects. Allocate a separate
    // outer shell after resolving all source paths to keep their IDs stable.
    let (effect, offset) = outer_wake.context("missing outer wake")?;
    let slot = &mut efl_assets[effect].data[offset..offset + 64];
    let shared = std::str::from_utf8(slot)?.trim_end_matches('\0').to_owned();
    let outer = format!(r"effect\xr_ax\m{}", mod_refs.len());
    ensure!(mod_refs.values().any(|path| path == &shared) && outer.len() < slot.len());
    slot.fill(0);
    slot[..outer.len()].copy_from_slice(outer.as_bytes());
    for (orig_mod, dst_mod) in &mod_refs {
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
            &mrl_template,
            orig_mod,
            dst_mod,
            preset,
            &mut tex_refs,
        )
        .with_context(|| format!("convert effect MOD {orig_mod}"))?;
        if *dst_mod == shared {
            let (model, material) = convert_effect_mod(
                &mod_bytes,
                &mrl_bytes,
                &mrl_template,
                orig_mod,
                &outer,
                VfxPreset {
                    mod_rgb: preset.mod_rgb * 1.45,
                    mod_alpha: preset.mod_alpha * 1.65,
                    ..preset
                },
                &mut tex_refs,
            )?;
            mod_assets.push(model);
            mrl_assets.push(material);
        }
        mrl_assets.push(mrl_asset);
        mod_assets.push(mod_asset);
    }

    // 3. Convert all EAN sprite-sheet animations
    for (orig_ean, dst_ean) in &ean_refs {
        let rel = orig_ean.replace('\\', "/");
        let src = extracted_ios.join(format!("{rel}.ean"));
        let raw = fs::read(&src).with_context(|| format!("read {}", src.display()))?;
        ean_assets.push(Asset {
            name: dst_ean.clone(),
            kind: EAN_KIND,
            data: convert_ean(&raw)?,
        });
    }

    // 4. Convert all effect TEX v9 -> Switch RGBA8 unmipped TEX
    for (orig_tex, dst_tex) in &tex_refs {
        let rel = orig_tex.replace('\\', "/");
        let ios_p = extracted_ios.join(format!("{rel}.tex"));
        let and_p = extracted_and.join(format!("{rel}.tex"));
        let src = if ios_p.is_file() { ios_p } else { and_p };
        let raw = fs::read(&src).with_context(|| format!("read {}", src.display()))?;
        let mut img =
            tex_v9::decode(&raw).with_context(|| format!("decode effect TEX {orig_tex}"))?;
        tune_fx_texture(&mut img.rgba, orig_tex, preset);
        tex_assets.push(Asset {
            name: dst_tex.clone(),
            kind: arc::TEXTURE,
            data: tex::rgba8_unmipped(img.width, img.height, &img.rgba)?,
        });
    }

    // CRITICAL: Emit in strict GU sequential dependency order:
    //   TEX -> EAN -> MRL (uses TEX) -> MOD (uses MRL) -> EFL (uses MOD/TEX/EAN) -> PEL (uses EFL)!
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

    println!(
        "  [VFX Preset {}] Ported {} MHXR EFLs ({} routes), {} 3D FX MODs, {} EANs, {} FX TEXs -> PEL effect\\xr_ax\\particles",
        preset.name,
        built_efls.len(),
        VFX_ROUTES.len(),
        mod_refs.len() + 1,
        ean_refs.len(),
        tex_refs.len(),
    );

    bindings.push_str("}\n");
    bindings.push_str(&format!(
        "impl Route {{\n    pub const fn start_frame(self) -> f32 {{\n        {starts:?}[self as usize] as f32\n    }}\n}}\n"
    ));
    fs::write(out.join("routes.rs"), bindings)?;
    fs::write(out.join("routes.bin"), routes)?;
    Ok(assets)
}
