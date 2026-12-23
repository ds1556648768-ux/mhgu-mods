//! MHF-Z stage archive (`stage/st*.pac`, `stage/nso*.pac`, `stage-hd/st*-hd.pac`)
//! and `eboot.bin` stage table (`0x8259C2C0`) parsers.
//!
//! Layout established from `research/mhfz/out/decompiled.c`:
//! - `sub_81715F2E` / `sub_81700EE8`: 32-entry top-level `st*.pac` directory:
//!   - `entry[0]`: 3-member PAC (`[0]` FMOD, `[1]` FSKL, `[2]` 234-byte stage env)
//!   - `entry[2]`: 2-member PAC (`[0]` wall `HITS`, `[1]` ground `HITS`)
//!   - `entry[31]`: `NsoBundle` (`sub_81F5F16A`: 28-byte header + `nso_cnt * 12B` index,
//!     `table_a` 60-byte `NsoPlacement` instances, environment block, embedded NSO archives,
//!     and 20-byte `[0xff, 0xfe, .., 0xf0, ref_id]` cross-NSO chunk symlinks)
//! - `sub_81F60B18` / `sub_81F555BC` / `sub_81F58A54`: NSO `type 4` metadata header (16B) +
//!   `c0` 68-byte `NsoSubObject` records (`pos`, `scale`, `rot_rad`, `bone`, `flags`,
//!   `mesh_index`, `alpha_ref`, animation track indices).
//! - `sub_818F70E2` / `sub_81680FFE`: 40-byte `StageTableEntry` at `0x8259C2C0`.

use crate::{Error, Result, hits::Hits, pac, read_u32};
use std::collections::BTreeMap;

pub const STAGE_TABLE_RECORD_LEN: usize = 40;
pub const NSO_SUB_OBJECT_LEN: usize = 68;
pub const NSO_PLACEMENT_LEN: usize = 60;
pub const NSO_TRANSFORM_KEY_LEN: usize = 24;
pub const NSO_COLOR_KEY_LEN: usize = 16;
pub const NSO_META_EVENT_LEN: usize = 16;

fn read_u16(bytes: &[u8], pos: usize) -> Result<u16> {
    let s = bytes
        .get(pos..pos + 2)
        .ok_or_else(|| Error::new(pos, "truncated 16-bit field"))?;
    Ok(u16::from_le_bytes(s.try_into().unwrap()))
}

fn read_i16(bytes: &[u8], pos: usize) -> Result<i16> {
    Ok(read_u16(bytes, pos)? as i16)
}

fn read_i32(bytes: &[u8], pos: usize) -> Result<i32> {
    Ok(read_u32(bytes, pos)? as i32)
}

fn read_f32(bytes: &[u8], pos: usize) -> Result<f32> {
    Ok(f32::from_bits(read_u32(bytes, pos)?))
}

/// 40-byte stage entry in MHF-Z `eboot.bin.elf` (`dword_8259C2C0`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StageTableEntry {
    pub spawn_pos: [f32; 3],
    pub spawn_yaw: u16,
    pub area_map_id: u8,
    pub region_id: u8,
    pub stage_kind: u16,
    pub paired_stage_id: u16,
    pub cond_collision_va: u32,
    pub reserved: [u32; 3],
    pub quadrant_flags_va: u32,
}

impl StageTableEntry {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        if bytes.len() < STAGE_TABLE_RECORD_LEN {
            return Err(Error::new(0, "truncated 40-byte stage table record"));
        }
        Ok(Self {
            spawn_pos: [
                read_f32(bytes, 0x00)?,
                read_f32(bytes, 0x04)?,
                read_f32(bytes, 0x08)?,
            ],
            spawn_yaw: read_u16(bytes, 0x0c)?,
            area_map_id: bytes[0x0e],
            region_id: bytes[0x0f],
            stage_kind: read_u16(bytes, 0x10)?,
            paired_stage_id: read_u16(bytes, 0x12)?,
            cond_collision_va: read_u32(bytes, 0x14)?,
            reserved: [
                read_u32(bytes, 0x18)?,
                read_u32(bytes, 0x1c)?,
                read_u32(bytes, 0x20)?,
            ],
            quadrant_flags_va: read_u32(bytes, 0x24)?,
        })
    }
}

/// 60-byte NSO placement instance inside `Entry[31]` `table_a`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NsoPlacement {
    pub pos: [f32; 3],
    pub scale: [f32; 3],
    pub param6: i32,
    pub flags: u32,
    pub rot: [f32; 4],
    pub angles: [i16; 3],
    pub nso_id: u16,
    pub tail: u32,
}

impl NsoPlacement {
    pub fn parse(bytes: &[u8], base: usize) -> Result<Self> {
        if bytes.get(base..base + NSO_PLACEMENT_LEN).is_none() {
            return Err(Error::new(base, "truncated 60-byte NSO placement"));
        }
        Ok(Self {
            pos: [
                read_f32(bytes, base)?,
                read_f32(bytes, base + 4)?,
                read_f32(bytes, base + 8)?,
            ],
            scale: [
                read_f32(bytes, base + 12)?,
                read_f32(bytes, base + 16)?,
                read_f32(bytes, base + 20)?,
            ],
            param6: read_u32(bytes, base + 24)? as i32,
            flags: read_u32(bytes, base + 28)?,
            rot: [
                read_f32(bytes, base + 32)?,
                read_f32(bytes, base + 36)?,
                read_f32(bytes, base + 40)?,
                read_f32(bytes, base + 44)?,
            ],
            angles: [
                read_i16(bytes, base + 48)?,
                read_i16(bytes, base + 50)?,
                read_i16(bytes, base + 52)?,
            ],
            nso_id: read_u16(bytes, base + 54)?,
            tail: read_u32(bytes, base + 56)?,
        })
    }
}

/// 68-byte sub-object placement & render state inside NSO `type 4` metadata (`sub_81F60B18`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NsoSubObject {
    pub pos: [f32; 3],
    pub scale: [f32; 3],
    pub rot_rad: [f32; 3],
    pub unk_24: [i16; 2],
    pub uv_period: [i16; 2],
    pub uv_seed: u8,
    pub bone: i8,
    pub rot_order: u8,
    pub unk_2f: u8,
    pub flags: u32,
    pub mesh_index: u8,
    pub alpha_ref: u8,
    pub color_track: u8,
    pub pos_track: u8,
    pub scale_track: u8,
    pub rot_track: u8,
    pub unk_3a: u8,
    pub light_group: u8,
    pub tail: [u8; 8],
}

impl NsoSubObject {
    pub fn parse(bytes: &[u8], base: usize) -> Result<Self> {
        let slice = bytes
            .get(base..base + NSO_SUB_OBJECT_LEN)
            .ok_or_else(|| Error::new(base, "truncated 68-byte NSO sub-object"))?;
        Ok(Self {
            pos: [
                read_f32(bytes, base)?,
                read_f32(bytes, base + 4)?,
                read_f32(bytes, base + 8)?,
            ],
            scale: [
                read_f32(bytes, base + 12)?,
                read_f32(bytes, base + 16)?,
                read_f32(bytes, base + 20)?,
            ],
            rot_rad: [
                read_f32(bytes, base + 24)?,
                read_f32(bytes, base + 28)?,
                read_f32(bytes, base + 32)?,
            ],
            unk_24: [read_i16(bytes, base + 36)?, read_i16(bytes, base + 38)?],
            uv_period: [read_i16(bytes, base + 40)?, read_i16(bytes, base + 42)?],
            uv_seed: slice[44],
            bone: slice[45] as i8,
            rot_order: slice[46],
            unk_2f: slice[47],
            flags: read_u32(bytes, base + 48)?,
            mesh_index: slice[52],
            alpha_ref: slice[53],
            color_track: slice[54],
            pos_track: slice[55],
            scale_track: slice[56],
            rot_track: slice[57],
            unk_3a: slice[58],
            light_group: slice[59],
            tail: slice[60..68].try_into().unwrap(),
        })
    }

    /// Camera-facing billboard (`flags & 1` spherical, `flags & 2` cylindrical, `flags & 0x10000` lens flare).
    pub const fn is_billboard(&self) -> bool {
        (self.flags & 0x3) != 0 || (self.flags & 0x10000) != 0
    }

    /// Hidden proxy/helper sub-object (`flags & 0x40000`).
    pub const fn is_hidden(&self) -> bool {
        (self.flags & 0x40000) != 0
    }

    /// Sub-object animated along a dynamic spline/particle path around local origin (`flags & 0xc000`).
    pub const fn is_spline_animated(&self) -> bool {
        (self.flags & 0xc000) != 0
    }

    /// Lighting disabled (`sub_8100A2D8(108, 0)` when `flags & 4 != 0`).
    pub const fn is_unlit(&self) -> bool {
        (self.flags & 0x4) != 0
    }

    /// Additive blend override (`sub_8100AEF2(4)` when `flags & 0x8000_0000 != 0`).
    pub const fn is_additive_override(&self) -> bool {
        (self.flags & 0x8000_0000) != 0
    }

    /// Continuous U-axis UV scroll (`sub_81F58A54`: `(flags & 0x180) != 0`).
    pub const fn has_uv_scroll_u(&self) -> bool {
        (self.flags & 0x180) != 0
    }

    /// Continuous V-axis UV scroll (`sub_81F58A54`: `(flags & 0x280) != 0`).
    pub const fn has_uv_scroll_v(&self) -> bool {
        (self.flags & 0x280) != 0
    }

    /// Discrete UV flipbook atlas animation (`sub_81F58A54`: `(flags & 0x400) != 0`).
    pub const fn is_uv_flipbook(&self) -> bool {
        (self.flags & 0x400) != 0
    }

    /// Whether the sub-object references any `c1` transform track.
    pub const fn has_transform_track(&self) -> bool {
        self.pos_track != 0 || self.scale_track != 0 || self.rot_track != 0
    }
}

/// 24-byte transform keyframe in NSO `type 4` metadata (`c1`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NsoTransformKey {
    pub value: [f32; 3],
    pub time: i32,
    pub flags: u16,
    pub track_id: u8,
    pub unk_13: u8,
    pub tail: [u8; 4],
}

impl NsoTransformKey {
    pub fn parse(bytes: &[u8], base: usize) -> Result<Self> {
        let slice = bytes
            .get(base..base + NSO_TRANSFORM_KEY_LEN)
            .ok_or_else(|| Error::new(base, "truncated 24-byte NSO transform keyframe"))?;
        Ok(Self {
            value: [
                read_f32(bytes, base)?,
                read_f32(bytes, base + 4)?,
                read_f32(bytes, base + 8)?,
            ],
            time: read_i32(bytes, base + 12)?,
            flags: read_u16(bytes, base + 16)?,
            track_id: slice[18],
            unk_13: slice[19],
            tail: slice[20..24].try_into().unwrap(),
        })
    }
}

/// 16-byte color/alpha keyframe in NSO `type 4` metadata (`c2`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NsoColorKey {
    pub time: i32,
    pub flags: u16,
    pub track_id: u8,
    pub unk_7: u8,
    pub rgba: [u8; 4],
    pub tail: [u8; 4],
}

impl NsoColorKey {
    pub fn parse(bytes: &[u8], base: usize) -> Result<Self> {
        let slice = bytes
            .get(base..base + NSO_COLOR_KEY_LEN)
            .ok_or_else(|| Error::new(base, "truncated 16-byte NSO color keyframe"))?;
        Ok(Self {
            time: read_i32(bytes, base)?,
            flags: read_u16(bytes, base + 4)?,
            track_id: slice[6],
            unk_7: slice[7],
            rgba: [slice[8], slice[9], slice[10], slice[11]],
            tail: slice[12..16].try_into().unwrap(),
        })
    }
}

/// 16-byte sequenced event record in NSO `type 4` metadata (`c4`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NsoMetaEvent {
    pub mesh_index: u16,
    pub instance_ordinal: u16,
    pub event_id: u8,
    pub opcode: u8,
    pub arg0: u16,
    pub arg1: u16,
    pub tail: [u8; 6],
}

impl NsoMetaEvent {
    pub fn parse(bytes: &[u8], base: usize) -> Result<Self> {
        let slice = bytes
            .get(base..base + NSO_META_EVENT_LEN)
            .ok_or_else(|| Error::new(base, "truncated 16-byte NSO meta event"))?;
        Ok(Self {
            mesh_index: read_u16(bytes, base)?,
            instance_ordinal: read_u16(bytes, base + 2)?,
            event_id: slice[4],
            opcode: slice[5],
            arg0: read_u16(bytes, base + 6)?,
            arg1: read_u16(bytes, base + 8)?,
            tail: slice[10..16].try_into().unwrap(),
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct NsoMeta {
    pub version: u16,
    pub counts: [u16; 5],
    pub sub_objects: Vec<NsoSubObject>,
    pub transform_tracks: Vec<NsoTransformKey>,
    pub color_tracks: Vec<NsoColorKey>,
    pub events: Vec<NsoMetaEvent>,
}

impl NsoMeta {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        if bytes.len() < 16 {
            return Err(Error::new(0, "truncated NSO metadata header"));
        }
        let version = read_u16(bytes, 0)?;
        let c0 = read_u16(bytes, 2)?;
        let c1 = read_u16(bytes, 4)?;
        let c2 = read_u16(bytes, 6)?;
        let c3 = read_u16(bytes, 8)?;
        let c4 = read_u16(bytes, 10)?;
        let counts = [c0, c1, c2, c3, c4];

        let mut sub_objects = Vec::with_capacity(c0 as usize);
        for i in 0..c0 as usize {
            sub_objects.push(NsoSubObject::parse(bytes, 16 + i * NSO_SUB_OBJECT_LEN)?);
        }

        // `sub_81F5F16A` table layout (`version >= 8`):
        // c0 * 68B | c1 * 24B | c2 * 16B | c3 * 32B | c4 * 16B.
        let c1_off = 16usize + c0 as usize * NSO_SUB_OBJECT_LEN;
        let c2_off = c1_off + c1 as usize * NSO_TRANSFORM_KEY_LEN;
        let c3_off = c2_off + c2 as usize * NSO_COLOR_KEY_LEN;
        let c4_off = c3_off + c3 as usize * 32;
        let c4_end = c4_off + c4 as usize * NSO_META_EVENT_LEN;

        let mut transform_tracks = Vec::new();
        if c1 > 0 && c2_off <= bytes.len() {
            transform_tracks.reserve(c1 as usize);
            for i in 0..c1 as usize {
                transform_tracks.push(NsoTransformKey::parse(
                    bytes,
                    c1_off + i * NSO_TRANSFORM_KEY_LEN,
                )?);
            }
        }

        let mut color_tracks = Vec::new();
        if c2 > 0 && c3_off <= bytes.len() {
            color_tracks.reserve(c2 as usize);
            for i in 0..c2 as usize {
                color_tracks.push(NsoColorKey::parse(bytes, c2_off + i * NSO_COLOR_KEY_LEN)?);
            }
        }

        let mut events = Vec::new();
        if c4 > 0 && c4_end <= bytes.len() {
            events.reserve(c4 as usize);
            for i in 0..c4 as usize {
                events.push(NsoMetaEvent::parse(bytes, c4_off + i * NSO_META_EVENT_LEN)?);
            }
        }

        Ok(Self {
            version,
            counts,
            sub_objects,
            transform_tracks,
            color_tracks,
            events,
        })
    }

    /// Return all `c1` transform keyframes matching `track_id` (`0` = unbound).
    pub fn transform_track(&self, track_id: u8) -> impl Iterator<Item = &NsoTransformKey> {
        self.transform_tracks
            .iter()
            .filter(move |k| track_id != 0 && k.track_id == track_id)
    }

    /// Resolve the initial RGBA multiplier `[r, g, b, a]` for `sub_objects[sub_index]`
    /// under MHF-Z weather/time-of-day `weather_slot` (`1` = default daytime).
    pub fn color_for_sub_in_slot(&self, sub_index: usize, weather_slot: u8) -> [u8; 4] {
        let Some(sub) = self.sub_objects.get(sub_index) else {
            return [255; 4];
        };
        let ordinal = self.sub_objects[..sub_index]
            .iter()
            .filter(|prev| prev.mesh_index == sub.mesh_index)
            .count() as u16;
        let mesh_index = u16::from(sub.mesh_index);

        let mut color_track = sub.color_track;
        let mut alpha_track: Option<u8> = None;
        if let Some(start) = self.events.iter().position(|ev| {
            ev.event_id == weather_slot
                && ev.mesh_index == mesh_index
                && (ev.instance_ordinal == u16::MAX || ev.instance_ordinal == ordinal)
        }) {
            let mut seen_color = false;
            let mut seen_alpha = false;
            for ev in &self.events[start..] {
                if ev.opcode == 12 {
                    break;
                }
                if ev.opcode == 4 && !seen_color {
                    color_track = ev.arg0 as u8;
                    seen_color = true;
                } else if ev.opcode == 44 && !seen_alpha {
                    alpha_track = Some(ev.arg0 as u8);
                    seen_alpha = true;
                }
                if seen_color && seen_alpha {
                    break;
                }
            }
        }

        let mut first_color_key: Option<&NsoColorKey> = None;
        let mut split_alpha_channel = false;
        for key in &self.color_tracks {
            if key.track_id == color_track {
                if first_color_key.is_none() {
                    first_color_key = Some(key);
                }
                if (key.flags & 2) != 0 {
                    split_alpha_channel = true;
                }
            }
        }

        if split_alpha_channel {
            let rgb = first_color_key
                .map(|k| [k.rgba[0], k.rgba[1], k.rgba[2]])
                .unwrap_or([255; 3]);
            let alpha = alpha_track
                .filter(|&id| id != u8::MAX)
                .and_then(|id| self.color_tracks.iter().find(|k| k.track_id == id))
                .map(|k| k.rgba[3])
                .unwrap_or(255);
            [rgb[0], rgb[1], rgb[2], alpha]
        } else {
            first_color_key.map(|k| k.rgba).unwrap_or([255; 4])
        }
    }
}

/// Decoded NSO archive (`stage/nso*.pac` or embedded inside `st*.pac` `Entry[31]`).
#[derive(Clone, Debug)]
pub struct NsoArchive {
    pub header_id: u16,
    pub chunk_types: Vec<u8>,
    pub fmod_bytes: Option<Vec<u8>>,
    pub fskl_bytes: Option<Vec<u8>>,
    pub textures_pac: Option<Vec<u8>>,
    pub meta: Option<NsoMeta>,
}

fn is_nso_symlink(slice: &[u8]) -> Option<u32> {
    if slice.len() >= 20 && (0..16).all(|i| slice[i] == (0xff - i) as u8) {
        Some(u32::from_le_bytes(slice[16..20].try_into().unwrap()))
    } else {
        None
    }
}

fn map_err(offset: usize, e: impl std::fmt::Display) -> Error {
    Error::new(offset, e.to_string())
}

fn extract_nso_chunk(
    nbuf: &[u8],
    want_type: u8,
    siblings: Option<&BTreeMap<u32, &[u8]>>,
    depth: usize,
) -> Result<Option<Vec<u8>>> {
    if depth > 4 {
        return Err(Error::new(0, "cyclic NSO chunk symlink"));
    }
    let hdr = pac::member(nbuf, 0).map_err(|e| map_err(0, e))?;
    if hdr.len() < 4 {
        return Err(Error::new(0, "truncated NSO chunk type directory"));
    }
    let count = read_u16(&hdr, 2)? as usize;
    let types = hdr
        .get(4..4 + count)
        .ok_or_else(|| Error::new(4, "truncated NSO chunk type list"))?;
    let Some(pos) = types.iter().position(|&t| t == want_type) else {
        return Ok(None);
    };
    let entry_pos = 4 + (pos + 1) * 8;
    let off = read_u32(nbuf, entry_pos)? as usize;
    let sz = read_u32(nbuf, entry_pos + 4)? as usize;
    let slice = nbuf
        .get(off..off + sz)
        .ok_or_else(|| Error::new(off, "NSO chunk out of bounds"))?;
    if let Some(target_id) = is_nso_symlink(slice) {
        let sibs = siblings.ok_or_else(|| {
            Error::new(off, format!("NSO symlink to {target_id:#x} without bundle"))
        })?;
        let target_buf = sibs
            .get(&target_id)
            .copied()
            .ok_or_else(|| Error::new(off, format!("missing symlink target NSO {target_id:#x}")))?;
        return extract_nso_chunk(target_buf, want_type, siblings, depth + 1);
    }
    let unpacked = pac::decode(slice.to_vec()).map_err(|e| map_err(off, e))?;
    Ok(Some(unpacked))
}

impl NsoArchive {
    pub fn parse_standalone(raw: Vec<u8>) -> Result<Self> {
        let dec = pac::decode(raw).map_err(|e| map_err(0, e))?;
        Self::parse_slice(&dec, None)
    }

    pub fn parse_slice(nbuf: &[u8], siblings: Option<&BTreeMap<u32, &[u8]>>) -> Result<Self> {
        let hdr = pac::member(nbuf, 0).map_err(|e| map_err(0, e))?;
        if hdr.len() < 4 {
            return Err(Error::new(0, "truncated NSO header"));
        }
        let header_id = read_u16(&hdr, 0)?;
        let count = read_u16(&hdr, 2)? as usize;
        let chunk_types = hdr
            .get(4..4 + count)
            .ok_or_else(|| Error::new(4, "truncated NSO chunk type list"))?
            .to_vec();
        let fmod_bytes = extract_nso_chunk(nbuf, 1, siblings, 0)?;
        let fskl_bytes = extract_nso_chunk(nbuf, 2, siblings, 0)?;
        let textures_pac = extract_nso_chunk(nbuf, 3, siblings, 0)?;
        let meta = match extract_nso_chunk(nbuf, 4, siblings, 0)? {
            Some(m) => Some(NsoMeta::parse(&m)?),
            None => None,
        };
        Ok(Self {
            header_id,
            chunk_types,
            fmod_bytes,
            fskl_bytes,
            textures_pac,
            meta,
        })
    }

    pub fn has_chunk_type(&self, chunk_type: u8) -> bool {
        self.chunk_types.contains(&chunk_type)
    }

    pub fn texture_count(&self) -> Result<usize> {
        let Some(tpac) = &self.textures_pac else {
            return Ok(0);
        };
        if tpac.len() < 4 {
            return Ok(0);
        }
        Ok(read_u32(tpac, 0)? as usize)
    }

    pub fn texture_png(&self, index: usize) -> Result<Vec<u8>> {
        let tpac = self
            .textures_pac
            .as_deref()
            .ok_or_else(|| Error::new(0, "NSO archive has no texture PAC"))?;
        pac::member(tpac, index).map_err(|e| map_err(0, e))
    }
}

#[derive(Clone, Debug)]
pub struct NsoBundle {
    pub stage_slot: i32,
    pub placements: Vec<NsoPlacement>,
    pub environment: Vec<u8>,
    pub nsos: BTreeMap<u32, NsoArchive>,
}

impl NsoBundle {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        if bytes.len() < 28 {
            return Err(Error::new(0, "truncated Entry[31] NSO bundle header"));
        }
        let ta_off = read_u32(bytes, 0)? as usize;
        let ta_sz = read_u32(bytes, 4)? as usize;
        let env_off = read_u32(bytes, 16)? as usize;
        let env_sz = read_u32(bytes, 20)? as usize;
        let nso_cnt = read_u32(bytes, 24)? as usize;

        let mut raw_slices: BTreeMap<u32, &[u8]> = BTreeMap::new();
        for i in 0..nso_cnt {
            let base = 28 + i * 12;
            let nso_id = read_u32(bytes, base)?;
            let off = read_u32(bytes, base + 4)? as usize;
            let sz = read_u32(bytes, base + 8)? as usize;
            let slice = bytes
                .get(off..off + sz)
                .ok_or_else(|| Error::new(off, "embedded NSO slice out of bounds"))?;
            raw_slices.insert(nso_id, slice);
        }

        let mut placements = Vec::new();
        let mut stage_slot = 0;
        if ta_sz >= 16 {
            let ta = bytes
                .get(ta_off..ta_off + ta_sz)
                .ok_or_else(|| Error::new(ta_off, "NSO bundle table_a out of bounds"))?;
            let inst_cnt = read_u32(ta, 4)? as usize;
            stage_slot = read_u32(ta, 12)? as i32;
            for i in 0..inst_cnt {
                placements.push(NsoPlacement::parse(ta, 16 + i * NSO_PLACEMENT_LEN)?);
            }
        }

        let environment = if env_sz > 0 {
            bytes
                .get(env_off..env_off + env_sz)
                .ok_or_else(|| Error::new(env_off, "NSO bundle environment out of bounds"))?
                .to_vec()
        } else {
            Vec::new()
        };

        let mut nsos = BTreeMap::new();
        for (&nso_id, &slice) in &raw_slices {
            nsos.insert(nso_id, NsoArchive::parse_slice(slice, Some(&raw_slices))?);
        }

        Ok(Self {
            stage_slot,
            placements,
            environment,
            nsos,
        })
    }

    pub fn placement_for(&self, nso_id: u32) -> Option<&NsoPlacement> {
        self.placements
            .iter()
            .find(|p| u32::from(p.nso_id) == nso_id)
    }
}

#[derive(Clone, Debug)]
pub struct StageEntry0 {
    pub fmod_bytes: Vec<u8>,
    pub fskl_bytes: Vec<u8>,
    pub env_bytes: Vec<u8>,
}

/// Structured MHF-Z stage container (`stage/st*.pac`).
#[derive(Clone, Debug)]
pub struct StagePac {
    pub entry0: Option<StageEntry0>,
    pub wall_hits: Hits,
    pub ground_hits: Hits,
    pub nso_bundle: Option<NsoBundle>,
}

impl StagePac {
    pub fn parse(raw: Vec<u8>) -> Result<Self> {
        let dec = pac::decode(raw).map_err(|e| map_err(0, e))?;
        let top_cnt = read_u32(&dec, 0)? as usize;
        if top_cnt < 3 || dec.len() < 4 + top_cnt * 8 {
            return Err(Error::new(0, "expected >=3 entries in stage PAC directory"));
        }
        let slice_of = |idx: usize| -> Result<Option<&[u8]>> {
            if idx >= top_cnt {
                return Ok(None);
            }
            let off = read_u32(&dec, 4 + idx * 8)? as usize;
            let sz = read_u32(&dec, 8 + idx * 8)? as usize;
            if sz == 0 {
                return Ok(None);
            }
            dec.get(off..off + sz)
                .map(Some)
                .ok_or_else(|| Error::new(off, "stage PAC entry out of bounds"))
        };

        let entry0 = if let Some(e0) = slice_of(0)? {
            let cnt = read_u32(e0, 0)? as usize;
            if cnt >= 3 {
                Some(StageEntry0 {
                    fmod_bytes: pac::member(e0, 0).map_err(|e| map_err(0, e))?,
                    fskl_bytes: pac::member(e0, 1).map_err(|e| map_err(0, e))?,
                    env_bytes: pac::member(e0, 2).map_err(|e| map_err(0, e))?,
                })
            } else {
                None
            }
        } else {
            None
        };

        let e2 = slice_of(2)?
            .ok_or_else(|| Error::new(20, "stage PAC missing Entry[2] HITS container"))?;
        let wall_raw = pac::member(e2, 0).map_err(|e| map_err(20, e))?;
        let ground_raw = pac::member(e2, 1).map_err(|e| map_err(20, e))?;
        let wall_hits = Hits::parse(&wall_raw)?;
        let ground_hits = Hits::parse(&ground_raw)?;

        let nso_bundle = match slice_of(31)? {
            Some(e31) => Some(NsoBundle::parse(e31)?),
            None => None,
        };

        Ok(Self {
            entry0,
            wall_hits,
            ground_hits,
            nso_bundle,
        })
    }
}

/// Extract the PNG texture at `index` from Frontier `dat/map.txb` (a PAC bundle of stage minimaps).
pub fn read_map_txb_png(map_txb_bytes: &[u8], index: usize) -> Result<Vec<u8>> {
    let dec = pac::decode(map_txb_bytes.to_vec()).map_err(|e| map_err(0, e))?;
    let png = pac::member(&dec, index).map_err(|e| map_err(0, e))?;
    if !png.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err(Error::new(
            0,
            format!("map.txb member {index} is not a PNG image"),
        ));
    }
    Ok(png)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_stage_table_entry_and_nso_sub_object() {
        let mut rec = [0u8; 40];
        rec[0..4].copy_from_slice(&7980.0f32.to_le_bytes());
        rec[4..8].copy_from_slice(&0.0f32.to_le_bytes());
        rec[8..12].copy_from_slice(&10525.0f32.to_le_bytes());
        rec[12..14].copy_from_slice(&0x4000u16.to_le_bytes());
        rec[14] = 59;
        rec[15] = 12;
        rec[16..18].copy_from_slice(&2u16.to_le_bytes());
        rec[18..20].copy_from_slice(&0xffffu16.to_le_bytes());
        let parsed = StageTableEntry::parse(&rec).unwrap();
        assert_eq!(parsed.spawn_pos, [7980.0, 0.0, 10525.0]);
        assert_eq!(parsed.spawn_yaw, 0x4000);
        assert_eq!(parsed.area_map_id, 59);
        assert_eq!(parsed.stage_kind, 2);

        let mut obj = [0u8; 68];
        obj[0..4].copy_from_slice(&9000.0f32.to_le_bytes());
        obj[12..16].copy_from_slice(&1.0f32.to_le_bytes());
        obj[16..20].copy_from_slice(&1.0f32.to_le_bytes());
        obj[20..24].copy_from_slice(&1.0f32.to_le_bytes());
        obj[36..38].copy_from_slice(&111i16.to_le_bytes());
        obj[38..40].copy_from_slice(&16816i16.to_le_bytes());
        obj[40..42].copy_from_slice(&(-2000i16).to_le_bytes());
        obj[42..44].copy_from_slice(&5000i16.to_le_bytes());
        obj[44] = 6;
        obj[48..52].copy_from_slice(&0x0000_0284u32.to_le_bytes());
        obj[52] = 59;
        obj[53] = 128;
        obj[57] = 1;
        let sub = NsoSubObject::parse(&obj, 0).unwrap();
        assert_eq!(sub.pos[0], 9000.0);
        assert_eq!(sub.scale, [1.0, 1.0, 1.0]);
        assert_eq!(sub.unk_24, [111, 16816]);
        assert_eq!(sub.uv_period, [-2000, 5000]);
        assert_eq!(sub.uv_seed, 6);
        assert!(sub.is_unlit());
        assert!(sub.has_uv_scroll_u());
        assert!(sub.has_uv_scroll_v());
        assert!(!sub.is_uv_flipbook());
        assert!(sub.has_transform_track());
        assert!(!sub.is_billboard());
        assert!(!sub.is_hidden());
        assert_eq!(sub.mesh_index, 59);
        assert_eq!(sub.alpha_ref, 128);
    }

    #[test]
    fn parses_nso_meta_transform_tracks_c1() {
        let mut buf = Vec::new();
        buf.extend_from_slice(&8u16.to_le_bytes()); // version
        buf.extend_from_slice(&1u16.to_le_bytes()); // c0
        buf.extend_from_slice(&3u16.to_le_bytes()); // c1
        buf.extend_from_slice(&0u16.to_le_bytes()); // c2
        buf.extend_from_slice(&0u16.to_le_bytes()); // c3
        buf.extend_from_slice(&0u16.to_le_bytes()); // c4
        buf.extend_from_slice(&0u32.to_le_bytes());

        let mut s0 = [0u8; 68];
        s0[57] = 2; // rot_track = 2
        buf.extend_from_slice(&s0);

        let tf = |val: [f32; 3], time: i32, flags: u16, track_id: u8| {
            let mut k = [0u8; 24];
            k[0..4].copy_from_slice(&val[0].to_le_bytes());
            k[4..8].copy_from_slice(&val[1].to_le_bytes());
            k[8..12].copy_from_slice(&val[2].to_le_bytes());
            k[12..16].copy_from_slice(&time.to_le_bytes());
            k[16..18].copy_from_slice(&flags.to_le_bytes());
            k[18] = track_id;
            k
        };
        buf.extend_from_slice(&tf([0.0, 0.0, 0.0], 0, 1, 2));
        buf.extend_from_slice(&tf([1.0, 2.0, 3.0], 500, 1, 5));
        buf.extend_from_slice(&tf([0.0, 360.0, 0.0], 85000, 1, 2));

        let meta = NsoMeta::parse(&buf).unwrap();
        assert_eq!(meta.transform_tracks.len(), 3);
        assert_eq!(meta.transform_track(0).count(), 0);
        let t2: Vec<_> = meta.transform_track(2).collect();
        assert_eq!(t2.len(), 2);
        assert_eq!(t2[0].time, 0);
        assert_eq!(t2[1].time, 85000);
        assert!((t2[1].value[1] - 360.0).abs() < 1e-4);
    }

    #[test]
    fn recognizes_nso_chunk_symlink() {
        let mut sym = [0u8; 20];
        for (i, byte) in sym[..16].iter_mut().enumerate() {
            *byte = (0xff - i) as u8;
        }
        sym[16..20].copy_from_slice(&0x0663u32.to_le_bytes());
        assert_eq!(is_nso_symlink(&sym), Some(0x0663));
    }

    #[test]
    fn parses_nso_meta_color_tracks_and_resolves_weather_slot() {
        let mut buf = Vec::new();
        buf.extend_from_slice(&8u16.to_le_bytes()); // version
        buf.extend_from_slice(&3u16.to_le_bytes()); // c0
        buf.extend_from_slice(&0u16.to_le_bytes()); // c1
        buf.extend_from_slice(&4u16.to_le_bytes()); // c2
        buf.extend_from_slice(&0u16.to_le_bytes()); // c3
        buf.extend_from_slice(&4u16.to_le_bytes()); // c4
        buf.extend_from_slice(&0u32.to_le_bytes());

        // sub 0: mesh 7, ordinal 0, default color_track 1 (hidden)
        let mut s0 = [0u8; 68];
        s0[52] = 7;
        s0[54] = 1;
        buf.extend_from_slice(&s0);
        // sub 1: mesh 7, ordinal 1, default color_track 1 (stays hidden for ordinal 1)
        buf.extend_from_slice(&s0);
        // sub 2: mesh 9, split RGB track 3 with alpha track 4 in slot 1
        let mut s2 = [0u8; 68];
        s2[52] = 9;
        s2[54] = 3;
        buf.extend_from_slice(&s2);

        let key = |time: i32, flags: u16, track_id: u8, rgba: [u8; 4]| {
            let mut k = [0u8; 16];
            k[0..4].copy_from_slice(&time.to_le_bytes());
            k[4..6].copy_from_slice(&flags.to_le_bytes());
            k[6] = track_id;
            k[8..12].copy_from_slice(&rgba);
            k
        };
        buf.extend_from_slice(&key(0, 0, 1, [255, 255, 255, 0]));
        buf.extend_from_slice(&key(0, 0, 2, [200, 210, 255, 255]));
        buf.extend_from_slice(&key(0, 2, 3, [120, 160, 240, 0]));
        buf.extend_from_slice(&key(0, 0, 4, [255, 255, 255, 180]));

        let ev = |mesh: u16, ord: u16, eid: u8, op: u8, arg0: u16| {
            let mut e = [0u8; 16];
            e[0..2].copy_from_slice(&mesh.to_le_bytes());
            e[2..4].copy_from_slice(&ord.to_le_bytes());
            e[4] = eid;
            e[5] = op;
            e[6..8].copy_from_slice(&arg0.to_le_bytes());
            e
        };
        buf.extend_from_slice(&ev(7, 0, 1, 4, 2));
        buf.extend_from_slice(&ev(0, 0, 0, 12, 0));
        buf.extend_from_slice(&ev(9, 0xffff, 1, 44, 4));
        buf.extend_from_slice(&ev(0, 0, 0, 12, 0));

        let meta = NsoMeta::parse(&buf).unwrap();
        assert_eq!(meta.color_for_sub_in_slot(0, 1), [200, 210, 255, 255]);
        assert_eq!(meta.color_for_sub_in_slot(1, 1), [255, 255, 255, 0]);
        assert_eq!(meta.color_for_sub_in_slot(0, 2), [255, 255, 255, 0]);
        assert_eq!(meta.color_for_sub_in_slot(2, 1), [120, 160, 240, 180]);
    }

    #[test]
    fn reads_png_member_from_map_txb_pac() {
        let mut png0 = b"\x89PNG\r\n\x1a\n".to_vec();
        png0.extend_from_slice(b"dummy0");
        let bad = b"NOTPNG".to_vec();
        let off0 = (4 + 2 * 8) as u32;
        let off1 = off0 + png0.len() as u32;
        let mut pac_buf = Vec::new();
        pac_buf.extend_from_slice(&2u32.to_le_bytes());
        pac_buf.extend_from_slice(&off0.to_le_bytes());
        pac_buf.extend_from_slice(&(png0.len() as u32).to_le_bytes());
        pac_buf.extend_from_slice(&off1.to_le_bytes());
        pac_buf.extend_from_slice(&(bad.len() as u32).to_le_bytes());
        pac_buf.extend_from_slice(&png0);
        pac_buf.extend_from_slice(&bad);

        assert_eq!(read_map_txb_png(&pac_buf, 0).unwrap(), png0);
        assert!(read_map_txb_png(&pac_buf, 1).is_err());
        assert!(read_map_txb_png(&pac_buf, 2).is_err());
    }
}
