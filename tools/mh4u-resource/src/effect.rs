//! MH4U `EFL 0x30111104` -> GU `EFL 0x20120306`, `MEF v9`, LMT effect span extractor, and GU `PEL v15` encoder.
use crate::{f32_le, i16_le, u16_le, u32_le};
use anyhow::{Result, ensure};
use std::collections::BTreeSet;

pub const MH4U_EFL_VERSION: u32 = 0x3011_1104;
pub const GU_EFL_VERSION: u32 = 0x2012_0306;
pub const EFL_KIND: u32 = 0x6d5a_e854;
pub const MEF_KIND: u32 = 0x148b_6f89;
pub const GU_PEL_KIND: u32 = 0x5a52_5c16;
pub const EAN_KIND: u32 = 0x4e39_7417;

/// Dependency path extracted from an MH4U `EFL` generator block.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum EflDep {
    Model(String),
    Texture(String),
    Ean(String),
}

fn read_fixed_cstr(buf: &[u8], off: usize, max_len: usize) -> Option<String> {
    let slice = buf.get(off..off + max_len)?;
    let end = slice.iter().position(|&b| b == 0).unwrap_or(max_len);
    if end == 0 {
        return None;
    }
    std::str::from_utf8(&slice[..end])
        .ok()
        .filter(|s| s.bytes().all(|b| b.is_ascii_graphic() || b == b' '))
        .map(ToOwned::to_owned)
}

fn write_fixed_cstr(buf: &mut [u8], off: usize, max_len: usize, text: &str) -> Result<()> {
    let bytes = text.as_bytes();
    ensure!(
        bytes.len() < max_len,
        "rewritten EFL path too long ({} >= {max_len}): {text}",
        bytes.len()
    );
    buf[off..off + max_len].fill(0);
    buf[off..off + bytes.len()].copy_from_slice(bytes);
    Ok(())
}

/// Convert MH4U `EFL 0x30111104` to GU `EFL 0x20120306`, rewriting internal MOD/TEX/EAN paths
/// and returning `(gu_efl_bytes, referenced_original_dependencies)`.
pub fn efl_4u_to_gu(
    data: &[u8],
    mut rewrite_dep: impl FnMut(&EflDep) -> Option<String>,
) -> Result<(Vec<u8>, BTreeSet<EflDep>)> {
    ensure!(
        data.len() >= 48 && &data[..4] == b"EFL\0" && u32_le(data, 4)? == MH4U_EFL_VERSION,
        "expected MH4U EFL 0x30111104 header"
    );
    let body_size = u32_le(data, 8)? as usize;
    ensure!(48 + body_size == data.len(), "EFL body size mismatch");
    let gen_count = usize::from(u16_le(data, 16)?);
    ensure!(
        48 + gen_count * 16 <= data.len(),
        "truncated EFL generator directory"
    );

    let mut out = data.to_vec();
    out[4..8].copy_from_slice(&GU_EFL_VERSION.to_le_bytes());

    let mut deps = BTreeSet::new();
    let mut visited = BTreeSet::new();
    for i in 0..gen_count {
        let dir = 48 + i * 16;
        let word1 = u32_le(data, dir + 4)?;
        let kind = word1 & 0xFF;
        let payload_rel = (word1 >> 8) as usize;
        let payload_abs = 48 + payload_rel;
        if !visited.insert((kind, payload_abs)) {
            continue;
        }
        match kind {
            0 | 1 | 2 => {
                // Sprite / ribbon / trail generators: TEX at +112..176, EAN at +304..368.
                if payload_abs + 176 <= data.len()
                    && let Some(tex) = read_fixed_cstr(data, payload_abs + 112, 64)
                {
                    let dep = EflDep::Texture(tex);
                    if let Some(new_path) = rewrite_dep(&dep) {
                        write_fixed_cstr(&mut out, payload_abs + 112, 64, &new_path)?;
                    }
                    deps.insert(dep);
                }
                if payload_abs + 368 <= data.len()
                    && let Some(ean) = read_fixed_cstr(data, payload_abs + 304, 64)
                {
                    let dep = EflDep::Ean(ean);
                    if let Some(new_path) = rewrite_dep(&dep) {
                        write_fixed_cstr(&mut out, payload_abs + 304, 64, &new_path)?;
                    }
                    deps.insert(dep);
                }
            }
            5 => {
                // Model particle generator: MOD path at +80..144.
                if payload_abs + 144 <= data.len()
                    && let Some(model) = read_fixed_cstr(data, payload_abs + 80, 64)
                {
                    let dep = EflDep::Model(model);
                    if let Some(new_path) = rewrite_dep(&dep) {
                        write_fixed_cstr(&mut out, payload_abs + 80, 64, &new_path)?;
                    }
                    deps.insert(dep);
                }
            }
            _ => {}
        }
    }
    Ok((out, deps))
}

/// GU applies PEC to a whole unit. If dry dust shares an EFL with an
/// elemental layer, give its dry bit a separate GU selector. 4U C08060
/// uses only bits 0..6. Retain every generator, its layer and other surfaces.
pub const DRY_DUST: u32 = 1 << 7;

#[derive(Default)]
pub struct DustLayers {
    pub dust: u32,
    pub other: u32,
}

pub fn separate_dry_dust(efl: &mut [u8]) -> Result<DustLayers> {
    let mut layers = DustLayers::default();
    let mut surfaces = BTreeSet::new();
    for i in 0..usize::from(u16_le(efl, 16)?) {
        let generator = (u32_le(efl, 48 + i * 16)? >> 8) as usize;
        if generator == 0 {
            continue;
        }
        let mask = u32_le(efl, 48 + generator)?;
        let at = 48 + generator + 4;
        let terrain = u32_le(efl, at)?;
        if terrain == 0x22 {
            layers.dust |= mask;
        } else if terrain & 3 != 0 {
            layers.other |= mask;
        }
        surfaces.insert(at);
    }
    if layers.dust != 0 && layers.other != 0 {
        for at in surfaces {
            let terrain = u32_le(efl, at)?;
            let separated = if terrain == 0x22 {
                (terrain & !2) | DRY_DUST
            } else {
                terrain & !DRY_DUST
            };
            efl[at..at + 4].copy_from_slice(&separated.to_le_bytes());
        }
    }
    Ok(layers)
}

/// Convert MH4U `EAN 0x20100924` to GU `EAN 0x20120224` (preserving table body when layout matches).
pub fn ean_4u_to_gu(data: &[u8]) -> Result<Vec<u8>> {
    ensure!(
        data.len() >= 16 && &data[..4] == b"EAN\0",
        "expected EAN\\0 header"
    );
    let mut out = data.to_vec();
    out[4..8].copy_from_slice(&0x2012_0224u32.to_le_bytes());
    Ok(out)
}

/// Parsed 72-byte `MEF v9` effect trigger definition (verified against MH4U `0x398FBC`).
#[derive(Clone, Copy, Debug)]
pub struct MefDef {
    pub key: u16,
    pub gate: u8,
    pub mode: u8,
    pub aux: u8,
    pub kind: u8,
    pub bank: u16,
    pub efl_id: u16,
    pub joint: i16,
    pub flags: u32,
    pub layer: i32,
    pub offset: [f32; 3],
    pub rotation: [f32; 3],
    pub scale: [f32; 3],
}

impl MefDef {
    /// MH4U 0x391EE0 passes the selected layer to 0xC08060. The unsigned
    /// comparison also maps the -1 sentinel to all generators.
    pub fn generator_mask(&self) -> u32 {
        1u32.checked_shl(self.layer as u32).unwrap_or(u32::MAX)
    }
}

/// MH4U 391B50 resolves MEF overrides before C08060 selects the common
/// generators (bit 0) and just one surface (bits 1..6). C07440 uses the
/// same mask for shells. GU 9BE8C4 tests this separately from the layer.
pub fn surface_mask(flags: u32, surface: u8) -> Result<u32> {
    ensure!(surface <= 5, "invalid effect surface {surface}");
    let selected = [0, 3, 1, 2, 4, 5]
        .into_iter()
        .find(|&i| flags & (0x1000 << i) != 0)
        .unwrap_or(surface);
    Ok(1 | (2 << selected))
}

pub fn parse_mef(data: &[u8]) -> Result<Vec<MefDef>> {
    ensure!(
        data.len() >= 12 && &data[..4] == b"MEF\0" && u32_le(data, 4)? == 9,
        "expected MH4U MEF v9 header"
    );
    let count = u32_le(data, 8)? as usize;
    ensure!(12 + count * 72 == data.len(), "MEF record size mismatch");
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let o = 12 + i * 72;
        out.push(MefDef {
            gate: data[o],
            mode: data[o + 1],
            aux: data[o + 2],
            kind: data[o + 3],
            key: u16_le(data, o + 4)?,
            bank: u16_le(data, o + 6)?,
            efl_id: u16_le(data, o + 8)?,
            joint: i16_le(data, o + 10)?,
            flags: u32_le(data, o + 12)?,
            layer: u32_le(data, o + 16)? as i32,
            offset: [
                f32_le(data, o + 24)?,
                f32_le(data, o + 28)?,
                f32_le(data, o + 32)?,
            ],
            rotation: [
                f32_le(data, o + 40)?,
                f32_le(data, o + 44)?,
                f32_le(data, o + 48)?,
            ],
            scale: [
                f32_le(data, o + 56)?,
                f32_le(data, o + 60)?,
                f32_le(data, o + 64)?,
            ],
        });
    }
    Ok(out)
}

/// Active effect frame span extracted from LMT v67 event group 2.
#[derive(Clone, Copy, Debug)]
pub struct LmtEffectSpan {
    /// Packed motion ID (`(bank << 8) | slot`, matching GU `play_clip`!).
    pub clip_id: u16,
    /// MSS/MEF decimal key (`bank * 1000 + slot`).
    pub motion_key: u16,
    pub start_frame: u16,
    pub end_frame: u16,
    pub mef_key: u16,
    pub bit: u8,
}

fn lmt_clip_count(lmt: &[u8]) -> Result<usize> {
    ensure!(
        lmt.len() >= 8 && &lmt[..4] == b"LMT\0",
        "expected LMT\\0 header"
    );
    let clip_count = usize::from(u16_le(lmt, 6)?);
    ensure!(
        8 + clip_count * 4 <= lmt.len(),
        "truncated LMT clip directory"
    );
    Ok(clip_count)
}

/// End sample in the LMT v67 clip header. An empty directory slot has no motion.
pub fn lmt_clip_end(lmt: &[u8], slot: u8) -> Result<u32> {
    let slot = usize::from(slot);
    let count = lmt_clip_count(lmt)?;
    ensure!(u16_le(lmt, 4)? == 67, "expected LMT v67");
    ensure!(slot < count, "missing LMT slot {slot}");
    let off = u32_le(lmt, 8 + 4 * slot)? as usize;
    ensure!(
        off >= 8 + count * 4 && off <= lmt.len().saturating_sub(56),
        "missing or invalid LMT clip {slot}"
    );
    u32_le(lmt, off + 8)
}

pub fn extract_lmt_effect_spans(lmt: &[u8], bank: u8) -> Result<Vec<LmtEffectSpan>> {
    let clip_count = lmt_clip_count(lmt)?;
    let mut out = Vec::new();
    for slot in 0..clip_count {
        let clip_off = u32_le(lmt, 8 + slot * 4)? as usize;
        if clip_off == 0 {
            continue;
        }
        ensure!(clip_off + 56 <= lmt.len(), "truncated LMT clip {slot}");
        let events_off = u32_le(lmt, clip_off + 52)? as usize;
        let g = events_off + 2 * 72;
        ensure!(
            g + 72 <= lmt.len(),
            "truncated LMT clip {slot} event group 2"
        );
        let seg_count = u32_le(lmt, g + 64)? as usize;
        let seg_off = u32_le(lmt, g + 68)? as usize;
        ensure!(
            seg_off + seg_count * 8 <= lmt.len(),
            "truncated LMT clip {slot} segments"
        );

        let mut active: [Option<usize>; 32] = [None; 32];
        let mut last_mask = 0u32;
        let mut frame = 0u32;
        for j in 0..=seg_count {
            let (mask, dur) = if j < seg_count {
                (
                    u32_le(lmt, seg_off + j * 8)?,
                    u32_le(lmt, seg_off + j * 8 + 4)?,
                )
            } else {
                (0, 0)
            };
            let diff = mask ^ last_mask;
            for bit in 0..32usize {
                if (diff >> bit) & 1 != 0 {
                    if (mask >> bit) & 1 != 0 {
                        let mef_key = u16_le(lmt, g + 2 * bit)?;
                        let idx = out.len();
                        out.push(LmtEffectSpan {
                            clip_id: (u16::from(bank) << 8) | (slot as u16),
                            motion_key: u16::from(bank) * 1000 + (slot as u16),
                            start_frame: frame.min(u32::from(u16::MAX)) as u16,
                            end_frame: 0,
                            mef_key,
                            bit: bit as u8,
                        });
                        active[bit] = Some(idx);
                    } else if let Some(idx) = active[bit].take() {
                        out[idx].end_frame = frame.min(u32::from(u16::MAX)) as u16;
                    }
                }
            }
            frame = frame.saturating_add(dur);
            last_mask = mask;
        }
    }
    Ok(out)
}

/// One route entry in a GU `PEL v15` (`rProofEffectList`) particle bank.
#[derive(Clone, Debug)]
pub struct PelEntry {
    pub efl_path: String,
    pub index: u16,
    pub offset: [f32; 3],
    pub rotation: [f32; 3],
    pub scale: [f32; 3],
    pub generator_mask: u32,
    pub surface_mask: u32,
    pub stage_color: bool,
}

/// Keep GU's opacity, lifetime, visibility masks and animation defaults.
/// The selector, attachment and transforms come from the caller.
pub fn proof_template(pel: &[u8], path: &[u8]) -> Result<[u8; 160]> {
    ensure!(pel.starts_with(b"PEL\0\x0f\0\0\0"), "expected GU PEL v15");
    let mut pos = 8;
    for group in 0..3 {
        let count = u32_le(pel, pos)?;
        pos += 4;
        for _ in 0..count {
            let len = *pel
                .get(pos)
                .ok_or_else(|| anyhow::anyhow!("short PEL name"))? as usize;
            pos += 1;
            let name = pel
                .get(pos..pos + len)
                .ok_or_else(|| anyhow::anyhow!("short PEL path"))?;
            pos += len;
            pos += 1 + *pel
                .get(pos)
                .ok_or_else(|| anyhow::anyhow!("short PEL script"))?
                as usize;
            let mut record: [u8; 160] = pel
                .get(pos..pos + 160)
                .ok_or_else(|| anyhow::anyhow!("short PEL proof"))?
                .try_into()?;
            pos += 160;
            if group == 1 && name == path && record[61] == 0 && u32_le(&record, 72)? == 1 {
                record[..48].fill(0);
                record[54] = 0;
                record[56] = 0;
                record[58] = 0;
                return Ok(record);
            }
        }
    }
    anyhow::bail!("no native single-generator proof")
}

/// Encode GU `PEL\0` v15 (`0x5a525c16`) consumable directly by `mhgu_sdk::particle::Bank`.
pub fn encode_gu_pel(entries: &[PelEntry], template: &[u8; 160]) -> Result<Vec<u8>> {
    encode_proofs(entries.iter().map(|e| (e, -1)), template, false)
}

/// Group 2 is addressed by uPlayerActor.EffectUniqueID (279F84).
/// The preview supplies the parent; the PEL supplies the joint and pose.
pub fn encode_actor_pel(entries: &[(PelEntry, i16)], template: &[u8; 160]) -> Result<Vec<u8>> {
    encode_proofs(entries.iter().map(|(e, j)| (e, *j)), template, true)
}

fn encode_proofs<'a>(
    entries: impl ExactSizeIterator<Item = (&'a PelEntry, i16)>,
    template: &[u8; 160],
    actor: bool,
) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    out.extend_from_slice(b"PEL\0");
    out.extend_from_slice(&15u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // group 0 count = 0
    if actor {
        out.extend_from_slice(&0u32.to_le_bytes());
    }
    out.extend_from_slice(&u32::try_from(entries.len())?.to_le_bytes());
    for (entry, joint) in entries {
        let bytes = entry.efl_path.as_bytes();
        ensure!(
            bytes.len() <= 255,
            "PEL efl path too long: {}",
            entry.efl_path
        );
        out.push(bytes.len() as u8);
        out.extend_from_slice(bytes);
        out.push(0); // empty script string
        let mut params = *template;
        for (k, &v) in entry.offset.iter().enumerate() {
            params[k * 4..k * 4 + 4].copy_from_slice(&v.to_le_bytes());
        }
        for (k, &v) in entry.rotation.iter().enumerate() {
            params[16 + k * 4..20 + k * 4].copy_from_slice(&v.to_le_bytes());
        }
        for (k, &v) in entry.scale.iter().enumerate() {
            params[32 + k * 4..36 + k * 4].copy_from_slice(&v.to_le_bytes());
        }
        params[48..50].copy_from_slice(&entry.index.to_le_bytes());
        params[50..52].copy_from_slice(&joint.to_le_bytes());
        params[72..76].copy_from_slice(&entry.generator_mask.to_le_bytes());
        params[76..80].copy_from_slice(&entry.surface_mask.to_le_bytes());
        if entry.stage_color {
            // GU 414EC loads the map PEC into slot 7. 3214F0 reads its
            // ground row, then mode 2 multiplies the original RGBA (C48274).
            params[86] = 0;
            params[100..104].copy_from_slice(&[7, 0, 0, 0]);
            params[112] = 1;
            params[113] = 2;
            params[115] = 1;
        }
        out.extend_from_slice(&params);
    }
    if !actor {
        out.extend_from_slice(&0u32.to_le_bytes());
    }
    Ok(out)
}
