//! Reflection metadata. Retain encoded widths, high bits of member counts and section tails.
use super::{HkxError, Result, Section};
use crate::layout::records;
use binrw::{BinRead, BinWrite};
use std::io::Cursor;

/// The 7-, 14- and 21-bit forms seen in PC animation type tables.
#[derive(Clone, Debug, BinRead, BinWrite)]
pub struct Packed {
    #[br(assert(first < 0xe0, "unsupported packed integer width"))]
    pub first: u8,
    #[br(count=first.leading_ones())]
    pub following: Vec<u8>,
}

impl Packed {
    pub fn value(&self) -> u32 {
        let high = self.first & (0x7f >> self.following.len());
        self.following
            .iter()
            .fold(u32::from(high), |v, &b| (v << 8) | u32::from(b))
    }
}

#[derive(Clone, Debug, BinRead, BinWrite)]
pub struct Template {
    pub name_index: Packed,
    pub value: Packed,
}

#[derive(Clone, Debug, BinRead, BinWrite)]
pub struct TypeName {
    pub name_index: Packed,
    pub template_count: Packed,
    #[br(count=template_count.value())]
    pub templates: Vec<Template>,
}

#[derive(Clone, Debug, BinRead, BinWrite)]
pub struct Field {
    pub name_index: Packed,
    pub flags: Packed,
    pub offset: Packed,
    pub type_index: Packed,
}

#[derive(Clone, Debug, BinRead, BinWrite)]
pub struct Interface {
    pub type_index: Packed,
    pub flags: Packed,
}

#[derive(Clone, Debug, BinRead, BinWrite)]
pub struct TypeBody {
    pub index: Packed,
    pub parent: Packed,
    #[br(assert(flags.value() < 0x80, "unsupported TBDY flags"))]
    pub flags: Packed,
    #[br(if(flags.value() & 1 != 0))]
    pub format: Option<Packed>,
    #[br(if(flags.value() & 2 != 0))]
    pub pointer_type: Option<Packed>,
    #[br(if(flags.value() & 4 != 0))]
    pub version: Option<Packed>,
    #[br(if(flags.value() & 8 != 0))]
    pub size: Option<Packed>,
    #[br(if(flags.value() & 8 != 0))]
    pub alignment: Option<Packed>,
    #[br(if(flags.value() & 16 != 0))]
    pub abstract_value: Option<Packed>,
    #[br(if(flags.value() & 32 != 0))]
    pub member_count_and_flags: Option<Packed>,
    #[br(count=member_count_and_flags.as_ref().map_or(0,|v|v.value()&0xffff))]
    pub fields: Vec<Field>,
    #[br(if(flags.value() & 64 != 0))]
    pub interface_count: Option<Packed>,
    #[br(count=interface_count.as_ref().map_or(0,Packed::value))]
    pub interfaces: Vec<Interface>,
}

#[derive(Clone, Debug, BinRead, BinWrite)]
#[brw(little)]
pub struct TypeHash {
    pub index: Packed,
    pub hash: u32,
}

#[derive(Debug)]
pub struct Types<'a> {
    pub pointers: Vec<u64>,
    pub type_strings: Vec<&'a [u8]>,
    pub field_strings: Vec<&'a [u8]>,
    /// Includes the implicit null type. Serialized names begin with index 1.
    pub type_count: Packed,
    pub names: Vec<TypeName>,
    pub names_tail: &'a [u8],
    pub bodies: Vec<TypeBody>,
    pub bodies_tail: &'a [u8],
    pub hash_count: Packed,
    pub hashes: Vec<TypeHash>,
    pub hashes_tail: &'a [u8],
    pub padding: &'a [u8],
    by_index: Vec<Option<usize>>,
}

fn tail<'a>(cursor: &Cursor<&'a [u8]>) -> &'a [u8] {
    &cursor.get_ref()[cursor.position() as usize..]
}

impl<'a> Types<'a> {
    pub(super) fn parse(section: &Section<'a>) -> Result<Self> {
        let bytes = |tag| section.require(tag)?.bytes();
        let pointers = records(bytes(b"TPTR")?, 8)?;
        let type_strings: Vec<_> = bytes(b"TSTR")?.split(|&b| b == 0).collect();
        let field_strings: Vec<_> = bytes(b"FSTR")?.split(|&b| b == 0).collect();
        let mut c = Cursor::new(bytes(b"TNA1")?);
        let type_count = Packed::read_le(&mut c)?;
        let count = type_count.value() as usize;
        if count == 0 || count - 1 > tail(&c).len() / 2 {
            return Err(HkxError::TypeCount(count));
        }
        let mut names = Vec::new();
        for _ in 1..count {
            let name = TypeName::read_le(&mut c)?;
            let index = name.name_index.value() as usize;
            if index >= type_strings.len() {
                return Err(HkxError::TypeIndex {
                    table: "TSTR",
                    index,
                });
            }
            names.push(name);
        }
        let names_tail = tail(&c);
        let mut c = Cursor::new(bytes(b"TBDY")?);
        let mut bodies = Vec::new();
        let mut by_index = vec![None; count];
        while tail(&c).first().is_some_and(|&b| b != 0) {
            let body = TypeBody::read_le(&mut c)?;
            let index = body.index.value() as usize;
            if index == 0 || index >= count || by_index[index].is_some() {
                return Err(HkxError::TypeIndex {
                    table: "TBDY",
                    index,
                });
            }
            let parent = body.parent.value() as usize;
            if parent >= count {
                return Err(HkxError::TypeIndex {
                    table: "TBDY parent",
                    index: parent,
                });
            }
            for field in &body.fields {
                let name = field.name_index.value();
                let field_type = field.type_index.value();
                if name as usize >= field_strings.len() || field_type as usize >= count {
                    return Err(HkxError::Field {
                        owner: index,
                        name,
                        field_type,
                    });
                }
            }
            by_index[index] = Some(bodies.len());
            bodies.push(body);
        }
        let bodies_tail = tail(&c);
        let mut c = Cursor::new(bytes(b"THSH")?);
        let hash_count = Packed::read_le(&mut c)?;
        let mut hashes = Vec::new();
        for _ in 0..hash_count.value() {
            let hash = TypeHash::read_le(&mut c)?;
            let index = hash.index.value() as usize;
            if index >= count {
                return Err(HkxError::TypeIndex {
                    table: "THSH",
                    index,
                });
            }
            hashes.push(hash);
        }
        let hashes_tail = tail(&c);
        let padding = bytes(b"TPAD")?;
        Ok(Self {
            pointers,
            type_strings,
            field_strings,
            type_count,
            names,
            names_tail,
            bodies,
            bodies_tail,
            hash_count,
            hashes,
            hashes_tail,
            padding,
            by_index,
        })
    }

    pub fn name(&self, index: usize) -> Result<&'a str> {
        let name =
            index
                .checked_sub(1)
                .and_then(|i| self.names.get(i))
                .ok_or(HkxError::TypeIndex {
                    table: "TNA1",
                    index,
                })?;
        let index = name.name_index.value() as usize;
        let bytes = self.type_strings.get(index).ok_or(HkxError::TypeIndex {
            table: "TSTR",
            index,
        })?;
        Ok(std::str::from_utf8(bytes)?)
    }

    pub fn body(&self, index: usize) -> Option<&TypeBody> {
        self.bodies.get((*self.by_index.get(index)?)?)
    }

    pub fn stride(&self, mut index: usize) -> Result<u32> {
        for _ in 0..self.bodies.len() {
            let body = self.body(index).ok_or(HkxError::Stride { index })?;
            if let Some(size) = &body.size {
                if size.value() == 0 {
                    return Err(HkxError::Stride { index });
                }
                return Ok(size.value());
            }
            index = body.parent.value() as usize;
        }
        Err(HkxError::InheritanceCycle { index })
    }
}
