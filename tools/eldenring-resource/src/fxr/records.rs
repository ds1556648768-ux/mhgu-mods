//! FXR v5 sections. All object addresses are file-relative, including fields.
use binrw::{BinRead, BinWrite};

#[derive(Debug, Clone, Copy, BinRead, BinWrite)]
#[brw(little)]
pub struct Section {
    pub offset: u32,
    pub count: u32,
}

#[derive(Debug, BinRead, BinWrite)]
#[brw(little, magic = b"FXR\0")]
pub struct Header {
    pub minor: u16,
    #[br(assert(version==5))]
    pub version: u16,
    pub unknown_08: u32,
    pub id: u32,
    pub machines: Section,
    pub states: Section,
    pub transitions: Section,
    pub nodes: Section,
    pub configs: Section,
    pub actions: Section,
    pub properties: Section,
    pub modifiers: Section,
    pub conditional_properties: Section,
    pub field_lists: Section,
    pub fields: Section,
    pub unknown_68: [u32; 2],
    pub references: Section,
    pub external_values: Section,
    pub blood_enablers: Section,
    pub unknown_88: Section,
}

#[derive(Debug, BinRead, BinWrite)]
#[brw(little)]
pub struct List {
    pub unknown_00: u32,
    pub count: u32,
    pub offset: u64,
}

#[derive(Debug, BinRead, BinWrite)]
#[brw(little)]
pub struct Operand {
    pub source: i16,
    pub flags: u16,
    pub unknown_04: u32,
    pub count: u32,
    pub unknown_0c: u32,
    pub offset: u64,
    pub unknown_18: [u32; 4],
}

#[derive(Debug, BinRead, BinWrite)]
#[brw(little)]
pub struct Transition {
    pub operation: i16,
    pub flags: u16,
    pub unknown_04: u32,
    pub target_state: i32,
    pub unknown_0c: u32,
    pub operands: [Operand; 2],
}

#[derive(Debug, BinRead, BinWrite)]
#[brw(little)]
pub struct Node {
    pub kind: i16,
    pub flags: u16,
    pub unknown_04: u32,
    pub config_count: u32,
    pub action_count: u32,
    pub child_count: u32,
    pub unknown_14: u32,
    pub configs: u64,
    pub actions: u64,
    pub children: u64,
}

#[derive(Debug, BinRead, BinWrite)]
#[brw(little)]
pub struct Config {
    pub kind: i16,
    pub flags: u16,
    pub unknown_04: [u32; 2],
    pub action_count: u32,
    pub unknown_10: [u32; 2],
    pub actions: u64,
}

#[derive(Debug, BinRead, BinWrite)]
#[brw(little)]
pub struct Action {
    pub kind: i16,
    pub unknown_02: [u8; 2],
    pub unknown_04: u32,
    pub field_count: u32,
    pub field_list_count: u32,
    pub property_count: u32,
    pub secondary_field_count: u32,
    pub unknown_18: u32,
    pub secondary_property_count: u32,
    pub fields: u64,
    pub field_lists: u64,
    pub properties: u64,
    pub unknown_38: u64,
}

#[derive(Debug, BinRead, BinWrite)]
#[brw(little)]
pub struct Value {
    pub flags: u16,
    pub unknown_02: u16,
    pub type_b: u32,
    pub count: u32,
    pub unknown_0c: u32,
    pub offset: u64,
}

#[derive(Debug, BinRead, BinWrite)]
#[brw(little)]
pub struct Property {
    pub value: Value,
    pub modifiers: u64,
    pub modifier_count: u32,
    pub unknown_24: u32,
}

#[derive(Debug, BinRead, BinWrite)]
#[brw(little)]
pub struct Modifier {
    pub kind: u16,
    pub flags: u16,
    pub type_b: u32,
    pub field_count: u32,
    pub property_count: u32,
    pub fields: u64,
    pub properties: u64,
}

#[derive(Debug, BinRead, BinWrite)]
#[brw(little)]
pub struct FieldList {
    pub offset: u64,
    pub count: u32,
    pub unknown_0c: u32,
}
