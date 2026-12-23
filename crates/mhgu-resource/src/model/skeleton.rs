//! Switch MOD 0xd4 skeleton tables. Matrix columns are stored consecutively.
use binrw::{BinRead, BinResult, BinWrite};
use std::io::Cursor;

#[derive(Debug, BinRead, BinWrite)]
#[brw(little, magic = b"MOD\0")]
pub struct Header {
    #[br(assert(version == 0xd4))]
    pub version: u16,
    pub bone_count: u16,
    pub mesh_count: u16,
    pub material_count: u16,
    pub vertex_count: u32,
    pub index_count: u32,
    pub unknown_14: u32,
    pub vertex_bytes: u32,
    pub unknown_1c: u32,
    pub group_count: u32,
    #[br(assert(bones_offset >= 0x84))]
    pub bones_offset: u32,
    pub groups_offset: u32,
    pub materials_offset: u32,
    pub meshes_offset: u32,
    pub vertices_offset: u32,
    pub indices_offset: u32,
    pub end_offset: u32,
    pub sphere: [f32; 4],
    pub bounds_min: [f32; 4],
    pub bounds_max: [f32; 4],
    pub unknown_70: [u32; 4],
    pub envelope_count: u32,
}

#[derive(Debug, BinRead, BinWrite)]
#[brw(little)]
pub struct Joint {
    pub logical_id: u8,
    /// Physical index in the same table, or 255 at a root.
    pub parent: u8,
    pub mirror: u8,
    pub unknown_03: u8,
    pub radius: f32,
    pub length: f32,
    pub translation: [f32; 3],
}

/// Only the header and the skeleton block are read. The inverse bind matrices
/// include the mesh dequantization transform. Use `local` to pose the skeleton.
#[derive(Debug, BinRead, BinWrite)]
#[brw(little)]
#[br(import(size: usize))]
pub struct Skeleton {
    #[br(assert(header.groups_offset as usize <= size))]
    #[br(assert(u64::from(header.bones_offset) + u64::from(header.bone_count) * 152 + 256
        <= u64::from(header.groups_offset)))]
    pub header: Header,
    #[br(count = header.bones_offset - 0x84)]
    pub before_joints: Vec<u8>,
    #[br(count = header.bone_count)]
    pub joints: Vec<Joint>,
    #[br(count = header.bone_count)]
    pub local: Vec<[f32; 16]>,
    #[br(count = header.bone_count)]
    pub inverse_bind: Vec<[f32; 16]>,
    /// Logical to physical bone index, with 255 for absent bones.
    pub remap: [u8; 256],
    #[br(count = header.groups_offset - header.bones_offset - u32::from(header.bone_count) * 152 - 256)]
    pub after_remap: Vec<u8>,
}

impl Skeleton {
    pub fn parse(bytes: &[u8]) -> BinResult<Self> {
        Self::read_le_args(&mut Cursor::new(bytes), (bytes.len(),))
    }
}
