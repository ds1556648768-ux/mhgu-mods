//! Switch MHGU stage metadata codecs (`SIS\0`, `rAreaInfo`, `rSetItemData`,
//! `RPP\0`, `WAY\0`, `IPS\0`, `IPL\0`, and `.gui`/`.sdl` path retargeting).
//!
//! All binary layouts are verified byte-for-byte against retail MHGU 1.4 stage
//! archives (`loc/arc/stage/map_com/m16.arc`) and `research/mhgu/out/decompiled.c`
//! (`sub_4F9040`, `sub_50049C`, `sub_5007FC..sub_5008F4`).
use crate::binary::Fields;
use anyhow::{Context, Result, ensure};

pub const STAGE_INFO_SET: u32 = 0x0653_75d5;
pub const AREA_INFO: u32 = 0x6ff7_8212;
pub const SET_ITEM_DATA: u32 = 0x0c6d_4399;
pub const POINT_POS: u32 = 0x450a_16e3;
pub const WAY_POINT: u32 = 0x5f36_b659;
pub const ITEM_POP_LIST: u32 = 0x25fd_693f;
pub const ITEM_POP_SET: u32 = 0x5277_6ab1;
pub const SCENE_DRAW_LIST: u32 = 0x4c0d_b839;
pub const GUI_RESOURCE: u32 = 0x2294_8394;

fn u16_at(b: &[u8], o: usize) -> Result<u16> {
    Ok(u16::from_le_bytes(b.get(o..o + 2).context("truncated u16")?.try_into()?))
}
fn i16_at(b: &[u8], o: usize) -> Result<i16> {
    Ok(u16_at(b, o)? as i16)
}
fn u32_at(b: &[u8], o: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(b.get(o..o + 4).context("truncated u32")?.try_into()?))
}
fn i32_at(b: &[u8], o: usize) -> Result<i32> {
    Ok(u32_at(b, o)? as i32)
}
fn f32_at(b: &[u8], o: usize) -> Result<f32> {
    Ok(f32::from_bits(u32_at(b, o)?))
}

/// Interactive camp cylinder kind in `SIS\0` (`acts` array).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u16)]
pub enum ActKind {
    Bed = 0,
    SupplyBox = 1,
    DeliveryBox = 2,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SiSpawn {
    pub pos: [f32; 3],
    pub pad: u16,
    pub angle: u16,
}

/// 28-byte interactive cylinder in `SIS\0` (`acts`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SiActCylinder {
    pub header: u32,
    pub pos: [f32; 3],
    pub id: u16,
    pub angle: u16,
    pub radius: f32,
    pub height: f32,
}

impl SiActCylinder {
    pub const fn new(kind: ActKind, pos: [f32; 3], angle: u16, radius: f32, height: f32) -> Self {
        Self {
            header: 0,
            pos,
            id: kind as u16,
            angle,
            radius,
            height,
        }
    }
}

/// 28-byte area-transition trigger cylinder in `SIS\0` (`area_moves`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SiAreaMove {
    pub header: u32,
    pub pos: [f32; 3],
    pub link_flag: u8,
    pub to_area: u8,
    pub angle: u16,
    pub radius: f32,
    pub height: f32,
}

impl SiAreaMove {
    pub const fn new(to_area: u8, pos: [f32; 3], radius: f32, height: f32) -> Self {
        Self {
            header: 0,
            pos,
            link_flag: 0,
            to_area,
            angle: 0,
            radius,
            height,
        }
    }
}

/// 20-byte area-arrival / Farcaster point in `SIS\0` (`area_appears`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SiAreaAppear {
    pub header: u32,
    pub pos: [f32; 3],
    pub link_flag: u8,
    /// `0xff` for camp Farcaster/cart arrival, or `0..12` for arriving from `from_area`.
    pub from_area: u8,
    pub angle: u16,
}

impl SiAreaAppear {
    pub const fn new(from_area: u8, pos: [f32; 3], angle: u16) -> Self {
        Self {
            header: 0,
            pos,
            link_flag: 0,
            from_area,
            angle,
        }
    }
}

/// 24-byte shade/environment sphere in `SIS\0` (`sun_shades`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SiSphere {
    pub header: u32,
    pub pos: [f32; 3],
    pub attr: u32,
    pub radius: f32,
}

/// `rStageInfoSet` (`SIS\0`, version `6`).
#[derive(Clone, Debug, PartialEq)]
pub struct StageInfoSet {
    pub default_spawn: SiSpawn,
    pub acts: Vec<SiActCylinder>,
    pub area_moves: Vec<SiAreaMove>,
    pub area_appears: Vec<SiAreaAppear>,
    pub sun_shades: Vec<SiSphere>,
}

impl StageInfoSet {
    pub fn from_bytes(b: &[u8]) -> Result<Self> {
        ensure!(b.len() >= 0x28 && &b[..4] == b"SIS\0", "expected SIS\\0 magic");
        let ver = u32_at(b, 4)?;
        ensure!(ver == 6, "unexpected SIS version {ver}");
        let default_spawn = SiSpawn {
            pos: [f32_at(b, 0x08)?, f32_at(b, 0x0c)?, f32_at(b, 0x10)?],
            pad: u16_at(b, 0x14)?,
            angle: u16_at(b, 0x16)?,
        };
        let mut cur = 0x18;

        let act_cnt = u32_at(b, cur)? as usize;
        cur += 4;
        let mut acts = Vec::with_capacity(act_cnt);
        for _ in 0..act_cnt {
            acts.push(SiActCylinder {
                header: u32_at(b, cur)?,
                pos: [f32_at(b, cur + 4)?, f32_at(b, cur + 8)?, f32_at(b, cur + 12)?],
                id: u16_at(b, cur + 16)?,
                angle: u16_at(b, cur + 18)?,
                radius: f32_at(b, cur + 20)?,
                height: f32_at(b, cur + 24)?,
            });
            cur += 28;
        }

        let move_cnt = u32_at(b, cur)? as usize;
        cur += 4;
        let mut area_moves = Vec::with_capacity(move_cnt);
        for _ in 0..move_cnt {
            ensure!(cur + 28 <= b.len(), "truncated SIS area_moves");
            area_moves.push(SiAreaMove {
                header: u32_at(b, cur)?,
                pos: [f32_at(b, cur + 4)?, f32_at(b, cur + 8)?, f32_at(b, cur + 12)?],
                link_flag: b[cur + 16],
                to_area: b[cur + 17],
                angle: u16_at(b, cur + 18)?,
                radius: f32_at(b, cur + 20)?,
                height: f32_at(b, cur + 24)?,
            });
            cur += 28;
        }

        let appear_cnt = u32_at(b, cur)? as usize;
        cur += 4;
        let mut area_appears = Vec::with_capacity(appear_cnt);
        for _ in 0..appear_cnt {
            ensure!(cur + 20 <= b.len(), "truncated SIS area_appears");
            area_appears.push(SiAreaAppear {
                header: u32_at(b, cur)?,
                pos: [f32_at(b, cur + 4)?, f32_at(b, cur + 8)?, f32_at(b, cur + 12)?],
                link_flag: b[cur + 16],
                from_area: b[cur + 17],
                angle: u16_at(b, cur + 18)?,
            });
            cur += 20;
        }

        let shade_cnt = u32_at(b, cur)? as usize;
        cur += 4;
        let mut sun_shades = Vec::with_capacity(shade_cnt);
        for _ in 0..shade_cnt {
            ensure!(cur + 24 <= b.len(), "truncated SIS sun_shades");
            sun_shades.push(SiSphere {
                header: u32_at(b, cur)?,
                pos: [f32_at(b, cur + 4)?, f32_at(b, cur + 8)?, f32_at(b, cur + 12)?],
                attr: u32_at(b, cur + 16)?,
                radius: f32_at(b, cur + 20)?,
            });
            cur += 24;
        }
        ensure!(cur == b.len(), "trailing bytes in SIS ({cur} != {})", b.len());

        Ok(Self {
            default_spawn,
            acts,
            area_moves,
            area_appears,
            sun_shades,
        })
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(
            0x28 + self.acts.len() * 28
                + self.area_moves.len() * 28
                + self.area_appears.len() * 20
                + self.sun_shades.len() * 24,
        );
        out.extend_from_slice(b"SIS\0");
        out.u32(6);
        out.floats(self.default_spawn.pos);
        out.u16(self.default_spawn.pad);
        out.u16(self.default_spawn.angle);

        out.u32(self.acts.len() as u32);
        for a in &self.acts {
            out.u32(a.header);
            out.floats(a.pos);
            out.u16(a.id);
            out.u16(a.angle);
            out.floats([a.radius, a.height]);
        }

        out.u32(self.area_moves.len() as u32);
        for m in &self.area_moves {
            out.u32(m.header);
            out.floats(m.pos);
            out.push(m.link_flag);
            out.push(m.to_area);
            out.u16(m.angle);
            out.floats([m.radius, m.height]);
        }

        out.u32(self.area_appears.len() as u32);
        for ap in &self.area_appears {
            out.u32(ap.header);
            out.floats(ap.pos);
            out.push(ap.link_flag);
            out.push(ap.from_area);
            out.u16(ap.angle);
        }

        out.u32(self.sun_shades.len() as u32);
        for s in &self.sun_shades {
            out.u32(s.header);
            out.floats(s.pos);
            out.u32(s.attr);
            out.floats([s.radius]);
        }
        out
    }
}

/// 20-byte per-area record in `rAreaInfo` (`0x6ff78212`, version `1.1`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AreaRecord {
    pub map_offset_x: i32,
    pub map_offset_z: i32,
    pub map_scale: i16,
    pub extra_0a: u8,
    pub temp_flag: u8,
    pub cart_pos: [i16; 3],
    pub cart_flags: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AreaInfo {
    pub areas: Vec<AreaRecord>,
}

impl AreaInfo {
    pub const VERSION_BITS: u32 = 0x3f8c_cccd; // 1.1f32

    pub fn from_bytes(b: &[u8]) -> Result<Self> {
        ensure!(b.len() >= 8, "truncated rAreaInfo header");
        let ver = u32_at(b, 0)?;
        ensure!(ver == Self::VERSION_BITS, "unexpected rAreaInfo version {ver:#010x}");
        let count = u32_at(b, 4)? as usize;
        ensure!(b.len() == 8 + count * 20, "invalid rAreaInfo byte length {}", b.len());
        let mut areas = Vec::with_capacity(count);
        for i in 0..count {
            let r = 8 + i * 20;
            areas.push(AreaRecord {
                map_offset_x: i32_at(b, r)?,
                map_offset_z: i32_at(b, r + 4)?,
                map_scale: i16_at(b, r + 8)?,
                extra_0a: b[r + 10],
                temp_flag: b[r + 11],
                cart_pos: [i16_at(b, r + 12)?, i16_at(b, r + 14)?, i16_at(b, r + 16)?],
                cart_flags: u16_at(b, r + 18)?,
            });
        }
        Ok(Self { areas })
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(8 + self.areas.len() * 20);
        out.u32(Self::VERSION_BITS);
        out.u32(self.areas.len() as u32);
        for a in &self.areas {
            out.u32(a.map_offset_x as u32);
            out.u32(a.map_offset_z as u32);
            out.u16(a.map_scale as u16);
            out.push(a.extra_0a);
            out.push(a.temp_flag);
            for c in a.cart_pos {
                out.u16(c as u16);
            }
            out.u16(a.cart_flags);
        }
        out
    }
}

/// `rSetItemData` (`0x0c6d4399`, version `1.0`): per-area deployable item rules
/// GU 502090 checks byte 0 for traps and 502378 checks byte 2 for barrel
/// bombs. 0 allows placement, 1 blocks it, 2 compares byte 3 with the
/// placement query's byte 5.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetItemData {
    pub area_flags: Vec<[u8; 4]>,
}

impl SetItemData {
    pub const VERSION_BITS: u32 = 0x3f80_0000; // 1.0f32

    /// Camp blocks both traps and barrel bombs. Combat areas allow barrel
    /// bombs and optionally traps, preserving the other retail arena flags.
    pub fn camp_and_arenas(area_count: usize, allow_traps_in_arena: bool) -> Self {
        let mut area_flags = Vec::with_capacity(area_count);
        for i in 0..area_count {
            if i == 0 {
                area_flags.push([1, 1, 1, 0xff]);
            } else {
                area_flags.push([u8::from(!allow_traps_in_arena), 1, 0, 0xff]);
            }
        }
        Self { area_flags }
    }

    pub fn from_bytes(b: &[u8]) -> Result<Self> {
        ensure!(b.len() >= 8, "truncated rSetItemData header");
        ensure!(u32_at(b, 0)? == Self::VERSION_BITS, "unexpected rSetItemData version");
        let count = u32_at(b, 4)? as usize;
        ensure!(b.len() == 8 + count * 4, "invalid rSetItemData length");
        let mut area_flags = Vec::with_capacity(count);
        for i in 0..count {
            let r = 8 + i * 4;
            area_flags.push(b[r..r + 4].try_into().unwrap());
        }
        Ok(Self { area_flags })
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(8 + self.area_flags.len() * 4);
        out.u32(Self::VERSION_BITS);
        out.u32(self.area_flags.len() as u32);
        for row in &self.area_flags {
            out.extend_from_slice(row);
        }
        out
    }
}

/// Encode an empty 12-byte `RPP\0` (`stage\_point_pos`) resource matching retail `m16a00` / `m16a01`.
pub fn empty_point_pos() -> Vec<u8> {
    let mut out = Vec::with_capacity(12);
    out.extend_from_slice(b"RPP\0");
    out.u32(0x0133_776f);
    out.u32(0);
    out
}

/// Encode an empty 153-byte `WAY\0` (`stage\_way_point`) resource matching retail `m16a00` / `m16a01`.
pub fn empty_way_point() -> Vec<u8> {
    let mut out = vec![0u8; 153];
    out[0..4].copy_from_slice(b"WAY\0");
    out[4..8].copy_from_slice(&0x26u32.to_le_bytes());
    out[40..44].copy_from_slice(&3u32.to_le_bytes());
    out
}

/// Encode an empty `IPS\0` (`rItemPopSet`, version `0x2003`) matching GU `sub_319900`'s 52-byte header and 3-section layout.
pub fn empty_item_pop_set(area_count: usize) -> Vec<u8> {
    let area_bytes = (area_count as u32) * 8;
    let total_payload = 3 * area_bytes;
    let alloc_size = total_payload.max(16);
    let mut out = Vec::with_capacity(52 + total_payload as usize);
    out.extend_from_slice(b"IPS\0");
    out.u32(0x2003);
    out.u32(area_count as u32);
    out.u32(alloc_size);
    for section in 0..3u32 {
        out.u32(section * area_bytes); // section offset in heap payload
        out.u32(0);
        out.u32(area_bytes); // section byte length in file and heap
    }
    debug_assert_eq!(out.len(), 52);
    for _ in 0..3 * area_count {
        out.u32(area_bytes); // per-area entry offset past table
        out.u32(0); // pop count = 0
    }
    out
}

/// Encode an empty `IPL\0` (`rItemPopList`, version `0x2003`) matching GU `sub_319D74`'s 36-byte header.
pub fn empty_item_pop_list() -> Vec<u8> {
    let mut out = Vec::with_capacity(36);
    out.extend_from_slice(b"IPL\0");
    out.u32(0x2003);
    out.u32(16); // non-zero heap allocation so sub_319D74 succeeds
    for _ in 0..6 {
        out.u32(0); // sec0/sec1 offset, count, and byte length all 0
    }
    debug_assert_eq!(out.len(), 36);
    out
}

/// Replace all exact-length ASCII occurrences of `from` with `to` inside binary resource data
/// (used for `.gui` / `.sdl` / `.stq` internal path retargeting where string lengths are invariant).
pub fn retarget_fixed_ascii(mut data: Vec<u8>, replacements: &[(&str, &str)]) -> Result<Vec<u8>> {
    for &(from, to) in replacements {
        ensure!(
            from.len() == to.len() && from.is_ascii() && to.is_ascii(),
            "fixed ASCII replacement must preserve byte length ({from:?} -> {to:?})"
        );
        let fb = from.as_bytes();
        let tb = to.as_bytes();
        let mut i = 0;
        while i + fb.len() <= data.len() {
            if &data[i..i + fb.len()] == fb {
                data[i..i + fb.len()].copy_from_slice(tb);
                i += fb.len();
            } else {
                i += 1;
            }
        }
    }
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sis_roundtrips_retail_m16a00_and_m16a01_exact_bytes() {
        let retail_a00 = hex_decode(
            "53495300060000000000e1c3000034c3000048430000739c0300000000000000\
             cdb90dc4eee719c3500d16440000e5d800000243000096430000000000007ac3\
             000048c30000b9c30100000000002f43000096430000000000007ac4000016c3\
             000096420200000000002f430000964301000000000000400000fac400000080\
             00401cc50001000000007a4400007a440100000000000000452b4e4200007ac3\
             229e764200ffacaa0100000000000000000096c40000c842000061440000000000004844",
        );
        let parsed_a00 = StageInfoSet::from_bytes(&retail_a00).unwrap();
        assert_eq!(parsed_a00.acts.len(), 3);
        assert_eq!(parsed_a00.acts[0].id, 0);
        assert_eq!(parsed_a00.acts[1].id, 1);
        assert_eq!(parsed_a00.acts[2].id, 2);
        assert_eq!(parsed_a00.area_moves.len(), 1);
        assert_eq!(parsed_a00.area_moves[0].to_area, 1);
        assert_eq!(parsed_a00.area_appears.len(), 1);
        assert_eq!(parsed_a00.area_appears[0].from_area, 0xff);
        assert_eq!(parsed_a00.sun_shades.len(), 1);
        assert_eq!(parsed_a00.to_bytes(), retail_a00);

        let retail_a01 = hex_decode(
            "53495300060000000000c8c300000000000096440000725c0000000001000000\
             00000000a01562c300000000e7566d450000000000007a4400007a4401000000\
             000000000000fa43000020c10000c8430000e47800000000",
        );
        let parsed_a01 = StageInfoSet::from_bytes(&retail_a01).unwrap();
        assert_eq!(parsed_a01.acts.len(), 0);
        assert_eq!(parsed_a01.area_moves[0].to_area, 0);
        assert_eq!(parsed_a01.area_appears[0].from_area, 0);
        assert_eq!(parsed_a01.to_bytes(), retail_a01);
    }

    #[test]
    fn area_info_and_set_item_data_roundtrip_retail_m16_exact_bytes() {
        let retail_area = hex_decode(
            "cdcc8c3f02000000982100006022000010270000fffc6eff05fefa00\
             54f2ffff4ef3ffff10270000d3050d0055fe4001",
        );
        let info = AreaInfo::from_bytes(&retail_area).unwrap();
        assert_eq!(info.areas.len(), 2);
        assert_eq!(info.areas[0].map_offset_x, 8600);
        assert_eq!(info.areas[0].map_offset_z, 8800);
        assert_eq!(info.areas[0].map_scale, 10000);
        assert_eq!(info.areas[1].map_offset_x, -3500);
        assert_eq!(info.areas[1].map_offset_z, -3250);
        assert_eq!(info.to_bytes(), retail_area);

        let retail_set_item = hex_decode("0000803f02000000010101ff010100ff");
        let sid = SetItemData::from_bytes(&retail_set_item).unwrap();
        assert_eq!(sid, SetItemData::camp_and_arenas(2, false));
        assert_eq!(sid.to_bytes(), retail_set_item);
    }

    #[test]
    fn arena_traps_only_change_the_trap_restriction() {
        for (allow, flag) in [(false, 1), (true, 0)] {
            let sid = SetItemData::camp_and_arenas(3, allow);
            assert_eq!(
                sid.area_flags,
                [[1, 1, 1, 0xff], [flag, 1, 0, 0xff], [flag, 1, 0, 0xff]]
            );
            assert_eq!(SetItemData::from_bytes(&sid.to_bytes()).unwrap(), sid);
        }
    }

    #[test]
    fn empty_ips_and_ipl_match_gu_loader_bounds() {
        let ips = empty_item_pop_set(2);
        assert_eq!(ips.len(), 100);
        assert_eq!(&ips[0..4], b"IPS\0");
        assert_eq!(u32_at(&ips, 4).unwrap(), 0x2003);
        let areas = u32_at(&ips, 8).unwrap();
        let alloc = u32_at(&ips, 12).unwrap();
        assert_eq!((areas, alloc), (2, 48));
        let mut cursor = 52u32;
        for s in 0..3 {
            let base = 16 + s * 12;
            let off = u32_at(&ips, base).unwrap();
            let size = u32_at(&ips, base + 8).unwrap();
            assert_eq!((off, size), ((s as u32) * 16, 16));
            assert!(off + size <= alloc);
            cursor += size;
            for a in 0..areas {
                let count = u32_at(&ips, 52 + (off + a * 8 + 4) as usize).unwrap();
                assert_eq!(count, 0);
            }
        }
        assert_eq!(cursor as usize, ips.len());

        let ipl = empty_item_pop_list();
        assert_eq!(ipl.len(), 36);
        assert_eq!(&ipl[0..4], b"IPL\0");
        assert_eq!(u32_at(&ipl, 4).unwrap(), 0x2003);
        let ipl_alloc = u32_at(&ipl, 8).unwrap();
        assert_eq!(ipl_alloc, 16);
        assert_eq!(u32_at(&ipl, 16).unwrap(), 0); // a1[28] entry count
        assert_eq!(u32_at(&ipl, 20).unwrap(), 0); // sec0 read size
        assert_eq!(u32_at(&ipl, 32).unwrap(), 0); // sec1 read size
    }

    fn hex_decode(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }
}
