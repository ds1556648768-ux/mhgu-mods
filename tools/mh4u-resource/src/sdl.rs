//! MH4U 3DS `SDL\0` (`rScheduler`) v21 -> MHGU Switch `SDL\0` v22 converter.
use crate::{cstr_at, u16_le, u32_le};
use anyhow::{Result, bail, ensure};

pub const MH4U_SDL_VERSION: u16 = 21;
pub const MHGU_SDL_VERSION: u16 = 22;

#[derive(Clone, Debug)]
pub struct SdlNode {
    pub node_type: u8,
    pub prop_type: u8,
    pub key_count: u16,
    pub parent: u32,
    pub name: String,
    pub class_hash: u32,
    pub time_bytes: Vec<u8>,
    pub value_bytes: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct SdlFile {
    pub header_hash: u32,
    pub duration: u32,
    pub unk10: u32,
    pub nodes: Vec<SdlNode>,
}

fn remap_node_type_v21_to_v22(nt: u8) -> Result<u8> {
    match nt {
        1 => Ok(1),
        2 => Ok(2),
        3 => Ok(3),
        4 => Ok(4),
        5 => Ok(5),
        6 => Ok(6),
        7 => Ok(8),  // Vector3/4 / Color
        8 => Ok(9),  // Float
        9 => Ok(11), // Bool
        10 => Ok(12), // Object ref
        11 => Ok(13), // Resource path
        13 => Ok(15), // Event / method
        other => bail!("unmapped MH4U SDL v21 node_type {other}"),
    }
}

/// Byte size of one value entry in an SDL v21/v22 node's value table.
fn value_stride(nt_v21: u8, pt: u8) -> Result<usize> {
    match (nt_v21, pt) {
        (6, 4 | 5 | 6 | 10) => Ok(4), // s32 / u32 / enum
        (7, 15 | 20) => Ok(16),       // vec4 / color4f
        (8, 12) => Ok(4),             // f32
        (9, 3) => Ok(1),              // bool
        (10, 2) => Ok(4),             // object index (u32)
        (11, 128) => Ok(4),           // string offset (u32 into string table)
        (13, 24 | 28) => Ok(4),       // event arg (u32 / string offset / void)
        _ => bail!("unknown MH4U SDL value stride for nt={nt_v21} pt={pt}"),
    }
}

/// Convert a MH4U `SDL\0` v21 binary directly into a valid MHGU `SDL\0` v22 binary,
/// expanding 24-byte node rows to 32-byte rows, remapping node type enums, and
/// rewriting string table entries via `rewrite_str`.
pub fn convert_v21_to_v22(data: &[u8], mut rewrite_str: impl FnMut(&str) -> String) -> Result<Vec<u8>> {
    ensure!(
        data.len() >= 24 && &data[..4] == b"SDL\0",
        "expected MH4U SDL\\0 header"
    );
    let version = u16_le(data, 4)?;
    ensure!(
        version == MH4U_SDL_VERSION,
        "expected MH4U SDL v{MH4U_SDL_VERSION}, got v{version}"
    );
    let node_count = usize::from(u16_le(data, 6)?);
    let header_hash = u32_le(data, 8)?;
    let duration = u32_le(data, 12)?;
    let unk10 = u32_le(data, 16)?;
    let str_off = u32_le(data, 20)? as usize;
    ensure!(
        24 + node_count * 24 <= str_off && str_off <= data.len(),
        "invalid MH4U SDL v21 layout"
    );

    // Collect original node rows and measure the exact byte span of every time/value block
    // by sorting all non-zero offsets against `str_off`, preserving raw payloads identically
    // while cleanly rewriting string offsets inside string-bearing nodes (`nt == 11`).
    struct RawNode {
        nt21: u8,
        pt: u8,
        kc: u16,
        parent: u32,
        name_off: u32,
        class_hash: u32,
        toff: u32,
        voff: u32,
    }
    let mut raw_nodes = Vec::with_capacity(node_count);
    for i in 0..node_count {
        let off = 24 + i * 24;
        raw_nodes.push(RawNode {
            nt21: data[off],
            pt: data[off + 1],
            kc: u16_le(data, off + 2)?,
            parent: u32_le(data, off + 4)?,
            name_off: u32_le(data, off + 8)?,
            class_hash: u32_le(data, off + 12)?,
            toff: u32_le(data, off + 16)?,
            voff: u32_le(data, off + 20)?,
        });
    }

    let data_block_start = 24 + node_count * 24;
    // Preserve exact 16-byte alignment of the keyframe/value block when node_count is odd!
    let raw_v22_block_start = 24 + node_count * 32;
    let new_data_block_start =
        raw_v22_block_start + ((16 + (data_block_start % 16) - (raw_v22_block_start % 16)) % 16);
    let delta = (new_data_block_start - data_block_start) as u32;

    // Collect every referenced string offset (node names + resource-path node values).
    // Note: resource-path entries (`nt21 == 11, pt == 128`) store a 4-byte binary resource
    // type hash (e.g. `0x58a15856` for rModel) immediately before the NUL-terminated ASCII path!
    // We MUST preserve those 4 raw bytes verbatim and only rewrite the path slice after them.
    let mut new_strings = Vec::<u8>::new();
    let mut name_map = std::collections::BTreeMap::<u32, u32>::new();
    let mut res_map = std::collections::BTreeMap::<u32, u32>::new();

    for rn in &raw_nodes {
        if !name_map.contains_key(&rn.name_off) {
            let abs = str_off + rn.name_off as usize;
            ensure!(abs < data.len(), "SDL name offset 0x{:x} out of bounds", rn.name_off);
            let s = cstr_at(data, abs)?;
            let new_rel = new_strings.len() as u32;
            name_map.insert(rn.name_off, new_rel);
            new_strings.extend_from_slice(s.as_bytes());
            new_strings.push(0);
        }
    }

    // Copy the keyframe/value data block verbatim, then patch string offsets in `nt21 == 11` (resource path).
    let mut payload = data[data_block_start..str_off].to_vec();

    for rn in &raw_nodes {
        if rn.nt21 == 11 && rn.voff != 0 && rn.kc > 0 {
            let base = (rn.voff as usize)
                .checked_sub(data_block_start)
                .ok_or_else(|| anyhow::anyhow!("SDL voff before payload"))?;
            let stride = value_stride(rn.nt21, rn.pt)?;
            for k in 0..usize::from(rn.kc) {
                let pos = base + k * stride;
                if pos + 4 <= payload.len() {
                    let old_rel = u32::from_le_bytes(payload[pos..pos + 4].try_into()?);
                    let new_rel = if let Some(&mapped) = res_map.get(&old_rel) {
                        mapped
                    } else {
                        let abs = str_off + old_rel as usize;
                        ensure!(
                            abs + 4 < data.len(),
                            "SDL resource offset 0x{old_rel:x} out of bounds"
                        );
                        let type_hash = &data[abs..abs + 4];
                        let path = cstr_at(data, abs + 4)?;
                        let rewritten = rewrite_str(&path);
                        let mapped = new_strings.len() as u32;
                        res_map.insert(old_rel, mapped);
                        new_strings.extend_from_slice(type_hash);
                        new_strings.extend_from_slice(rewritten.as_bytes());
                        new_strings.push(0);
                        mapped
                    };
                    payload[pos..pos + 4].copy_from_slice(&new_rel.to_le_bytes());
                }
            }
        }
    }

    let new_str_off = new_data_block_start + payload.len();

    let mut out = Vec::with_capacity(new_str_off + new_strings.len());
    out.extend_from_slice(b"SDL\0");
    out.extend_from_slice(&MHGU_SDL_VERSION.to_le_bytes());
    out.extend_from_slice(&(node_count as u16).to_le_bytes());
    out.extend_from_slice(&header_hash.to_le_bytes());
    out.extend_from_slice(&duration.to_le_bytes());
    out.extend_from_slice(&unk10.to_le_bytes());
    out.extend_from_slice(&(new_str_off as u32).to_le_bytes());

    for rn in &raw_nodes {
        let nt22 = remap_node_type_v21_to_v22(rn.nt21)?;
        let new_name_off = *name_map
            .get(&rn.name_off)
            .ok_or_else(|| anyhow::anyhow!("missing SDL node name offset 0x{:x}", rn.name_off))?;
        let new_toff = if rn.toff == 0 { 0 } else { rn.toff + delta };
        let new_voff = if rn.voff == 0 { 0 } else { rn.voff + delta };
        out.push(nt22);
        out.push(rn.pt);
        out.extend_from_slice(&rn.kc.to_le_bytes());
        out.extend_from_slice(&rn.parent.to_le_bytes());
        out.extend_from_slice(&new_name_off.to_le_bytes());
        out.extend_from_slice(&rn.class_hash.to_le_bytes());
        // GU SDL v22 inserts 8 zero bytes between class_hash (+12) and toff (+24).
        out.extend_from_slice(&0u64.to_le_bytes());
        out.extend_from_slice(&new_toff.to_le_bytes());
        out.extend_from_slice(&new_voff.to_le_bytes());
    }
    while out.len() < new_data_block_start {
        out.push(0);
    }

    out.extend_from_slice(&payload);
    out.extend_from_slice(&new_strings);
    Ok(out)
}

/// Transfer single-key properties between v22 schedulers without replacing
/// GU-only nodes (shadow cameras, light indices and object references).
pub fn copy_static_properties(
    dst: &mut [u8],
    src: &[u8],
    properties: &[(&str, &str, &[&str])],
) -> Result<()> {
    fn fields(data: &[u8]) -> Result<std::collections::BTreeMap<(String, String), (u8, u8, usize)>> {
        ensure!(data.starts_with(b"SDL\0\x16\0"), "expected SDL v22");
        let count = usize::from(u16_le(data, 6)?);
        let strings = u32_le(data, 20)? as usize;
        ensure!(24 + 32 * count <= strings && strings <= data.len(), "invalid SDL table");
        let name = |i: usize| cstr_at(data, strings + u32_le(data, 24 + i * 32 + 8)? as usize);
        let mut fields = std::collections::BTreeMap::new();
        for i in 0..count {
            let row = 24 + 32 * i;
            if !matches!(data[row], 6 | 8 | 9 | 11) || u16_le(data, row + 2)? != 1 {
                continue;
            }
            let parent = u32_le(data, row + 4)? as usize;
            ensure!(parent < count, "invalid SDL parent");
            let offset = u32_le(data, row + 28)? as usize;
            let kind = data[row];
            let size = match kind { 8 => 16, 11 => 1, _ => 4 };
            ensure!(offset >= 24 + 32 * count && offset + size <= strings, "invalid SDL key");
            fields.insert((name(parent)?, name(i)?), (kind, data[row + 1], offset));
        }
        Ok(fields)
    }
    let source = fields(src)?;
    let target = fields(dst)?;
    for &(from, to, props) in properties {
        for &prop in props {
            let &(kind, ty, a) = source.get(&(from.into(), prop.into()))
                .ok_or_else(|| anyhow::anyhow!("missing {from}.{prop}"))?;
            let &(other, dst_ty, b) = target.get(&(to.into(), prop.into()))
                .ok_or_else(|| anyhow::anyhow!("missing {to}.{prop}"))?;
            ensure!((kind, ty) == (other, dst_ty), "incompatible {to}.{prop}");
            let size = match kind { 8 => 16, 11 => 1, _ => 4 };
            dst[b..b + size].copy_from_slice(&src[a..a + size]);
        }
    }
    Ok(())
}
