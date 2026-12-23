//! Fixed records of the little-endian FLVER 0x2001a tables.
use binrw::{BinRead, BinWrite};

#[derive(Debug, BinRead, BinWrite)]
#[brw(little, magic = b"FLVER\0L\0")]
pub struct Header {
    #[br(assert(version == 0x2001a))]
    pub version: u32,
    pub data_offset: u32,
    pub data_size: u32,
    pub dummy_count: u32,
    pub material_count: u32,
    pub node_count: u32,
    pub mesh_count: u32,
    pub buffer_count: u32,
    pub bounds_min: [f32; 3],
    pub bounds_max: [f32; 3],
    pub face_count: u32,
    pub total_face_count: u32,
    pub index_bits: u8,
    #[br(assert(unicode == 1))]
    pub unicode: u8,
    pub unknown_4a: [u8; 2],
    pub unknown_4c: u32,
    pub face_set_count: u32,
    pub layout_count: u32,
    pub texture_count: u32,
    pub unknown_5c: [u8; 4],
    pub unknown_60: [u32; 2],
    pub unknown_68: i16,
    pub modifier: i16,
    pub unknown_6c: [u32; 5],
}

#[derive(Debug, BinRead, BinWrite)]
#[brw(little)]
pub struct Dummy {
    pub position: [f32; 3],
    pub color: [u8; 4],
    pub forward: [f32; 3],
    pub id: i16,
    pub parent: i16,
    pub up: [f32; 3],
    pub attach: i16,
    pub use_attach: u8,
    pub use_up: u8,
    pub unknown_30: i32,
    pub name_hash: u32,
    pub unknown_38: [u32; 2],
}

#[derive(Debug, BinRead, BinWrite)]
#[brw(little)]
pub struct Material {
    pub name_offset: u32,
    pub definition_offset: u32,
    pub texture_count: u32,
    pub first_texture: u32,
    pub unknown_10: u32,
    pub gx_offset: u32,
    pub index: i32,
    pub unknown_1c: u32,
}

#[derive(Debug, BinRead, BinWrite)]
#[brw(little)]
pub struct GxHeader {
    pub id: [u8; 4],
    pub unknown_04: u32,
    pub size: u32,
}

#[derive(Debug, BinRead, BinWrite)]
#[brw(little)]
pub struct Node {
    pub translation: [f32; 3],
    pub name_offset: u32,
    pub rotation: [f32; 3],
    pub parent: i16,
    pub first_child: i16,
    pub scale: [f32; 3],
    pub next_sibling: i16,
    pub previous_sibling: i16,
    pub bounds_min: [f32; 3],
    pub flags: u32,
    pub bounds_max: [f32; 3],
    pub unknown_4c: [u32; 13],
}

#[derive(Debug, BinRead, BinWrite)]
#[brw(little)]
pub struct Mesh {
    pub weighted: u8,
    pub unknown_01: [u8; 3],
    pub material: u32,
    pub unknown_08: [u32; 2],
    pub node: i32,
    pub bone_count: u32,
    pub bounds_offset: u32,
    pub bones_offset: u32,
    pub face_count: u32,
    pub faces_offset: u32,
    pub buffer_count: u32,
    pub buffers_offset: u32,
}

#[derive(Debug, BinRead, BinWrite)]
#[brw(little)]
pub struct Bounds {
    pub half_extents: [f32; 3],
    pub orientation: [f32; 3],
    pub center: [f32; 3],
}

#[derive(Debug, BinRead, BinWrite)]
#[brw(little)]
pub struct FaceSet {
    pub flags: u32,
    pub triangle_strip: u8,
    pub cull_backfaces: u8,
    pub unknown_06: i16,
    pub index_count: u32,
    pub index_offset: u32,
    pub index_bytes: u32,
    pub unknown_14: u32,
    pub index_bits: u32,
    pub unknown_1c: u32,
}

#[derive(Debug, BinRead, BinWrite)]
#[brw(little)]
pub struct VertexBuffer {
    pub stream: u32,
    pub layout: u32,
    pub stride: u32,
    pub count: u32,
    pub unknown_10: [u32; 2],
    pub size: u32,
    pub offset: u32,
}

#[derive(Debug, BinRead, BinWrite)]
#[brw(little)]
pub struct Layout {
    pub count: u32,
    pub unknown_04: [u32; 2],
    pub attributes_offset: u32,
}

#[derive(Debug, BinRead, BinWrite)]
#[brw(little)]
pub struct Attribute {
    pub stream: i16,
    pub modifier: i16,
    pub offset: u32,
    pub format: u32,
    pub semantic: u32,
    pub index: u32,
}

#[derive(Debug, BinRead, BinWrite)]
#[brw(little)]
pub struct Texture {
    pub path_offset: u32,
    pub sampler_offset: u32,
    pub scale: [f32; 2],
    pub address_mode: [u8; 2],
    pub unknown_12: u16,
    pub unknown_14: [f32; 3],
}

#[derive(Debug, BinRead, BinWrite)]
#[brw(little)]
pub struct SkeletonSet {
    pub base_count: u16,
    pub all_count: u16,
    pub base_offset: u32,
    pub all_offset: u32,
    pub unknown_0c: [u32; 5],
}

#[derive(Debug, BinRead, BinWrite)]
#[brw(little)]
pub struct Bone {
    pub parent: i16,
    pub first_child: i16,
    pub next_sibling: i16,
    pub previous_sibling: i16,
    pub node: i32,
    pub unknown_0c: u32,
}
