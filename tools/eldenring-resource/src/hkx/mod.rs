//! Havok 2018 tagfiles. Section sizes are big-endian, object records are little-endian.
pub mod animation;
pub mod spline;
pub mod types;

use crate::{
    Raw,
    layout::{Layout, read, records, slice},
};
use anyhow::{Context, Result, ensure};
use binrw::{BinRead, BinWrite};
use std::io::Cursor;
use types::Types;

#[derive(Debug, Clone, BinRead, BinWrite)]
#[brw(big)]
pub struct SectionHeader {
    pub size_and_flags: u32,
    pub tag: [u8; 4],
}

#[derive(Debug)]
pub struct Section<'a> {
    pub offset: u64,
    pub header: SectionHeader,
    pub content: Content<'a>,
}

#[derive(Debug)]
pub enum Content<'a> {
    Children(Vec<Section<'a>>),
    Bytes(&'a [u8]),
}

impl<'a> Section<'a> {
    fn parse(data: &'a [u8], offset: u64, depth: u8) -> Result<Self> {
        ensure!(depth <= 16, "excessive HKX nesting");
        let header: SectionHeader = read(slice(data, 0, 8)?)?;
        let size = header.size_and_flags & 0x3fff_ffff;
        ensure!(size >= 8, "invalid HKX section length at {offset:#x}");
        let bytes = slice(data, 8, (size - 8).into())?;
        let content = if header.size_and_flags >> 30 == 0
            && matches!(&header.tag, b"TAG0" | b"TCM0" | b"INDX" | b"TYPE")
        {
            let mut children = Vec::new();
            let mut pos = 0;
            while pos < bytes.len() {
                let child = Self::parse(&bytes[pos..], offset + 8 + pos as u64, depth + 1)?;
                pos += child.size();
                children.push(child);
            }
            Content::Children(children)
        } else {
            Content::Bytes(bytes)
        };
        Ok(Self {
            offset,
            header,
            content,
        })
    }

    fn size(&self) -> usize {
        (self.header.size_and_flags & 0x3fff_ffff) as usize
    }

    pub fn child(&self, tag: &[u8; 4]) -> Option<&Self> {
        match &self.content {
            Content::Children(children) => children.iter().find(|c| &c.header.tag == tag),
            Content::Bytes(_) => None,
        }
    }

    pub fn require(&self, tag: &[u8; 4]) -> Result<&Self> {
        self.child(tag)
            .with_context(|| format!("missing HKX section {}", String::from_utf8_lossy(tag)))
    }

    pub fn bytes(&self) -> Result<&'a [u8]> {
        match self.content {
            Content::Children(_) => anyhow::bail!("expected HKX leaf"),
            Content::Bytes(bytes) => Ok(bytes),
        }
    }

    fn write(&self, out: &mut Cursor<Vec<u8>>) -> Result<()> {
        let start = out.position();
        self.header.write_be(out)?;
        match &self.content {
            Content::Children(children) => {
                for child in children {
                    child.write(out)?;
                }
            }
            Content::Bytes(bytes) => bytes.write_le(out)?,
        }
        ensure!(
            out.position() - start == self.size() as u64,
            "HKX section size changed"
        );
        Ok(())
    }
}

#[derive(Debug)]
pub struct TagFile<'a> {
    pub root: Section<'a>,
    pub trailing: &'a [u8],
}

impl<'a> TagFile<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self> {
        let root = Section::parse(bytes, 0, 0)?;
        ensure!(
            matches!(&root.header.tag, b"TAG0" | b"TCM0"),
            "not a Havok tagfile"
        );
        Ok(Self {
            trailing: &bytes[root.size()..],
            root,
        })
    }

    /// Rebuild from the section tree. Typed DATA and TYPE views are read-only projections.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut out = Cursor::new(Vec::new());
        self.root.write(&mut out)?;
        self.trailing.write_le(&mut out)?;
        Ok(out.into_inner())
    }
}

#[derive(Debug)]
pub struct Compendium<'a> {
    pub file: TagFile<'a>,
    pub ids: Vec<u64>,
    pub types: Types<'a>,
}

impl<'a> Compendium<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self> {
        let file = TagFile::parse(bytes)?;
        ensure!(file.root.header.tag == *b"TCM0", "expected TCM0");
        let ids = records(file.root.require(b"TCID")?.bytes()?, 8)?;
        let types = Types::parse(file.root.require(b"TYPE")?)?;
        Ok(Self { file, ids, types })
    }
}

#[derive(Debug, Clone, BinRead, BinWrite)]
#[brw(little)]
pub struct TypeReference {
    pub id: u64,
    pub unknown_08: u64,
    pub unknown_10: u64,
}

#[derive(Debug, Clone, BinRead, BinWrite)]
#[brw(little)]
pub struct Item {
    pub type_and_flags: u32,
    pub offset: u32,
    pub count: u32,
}

impl Item {
    pub fn type_index(&self) -> usize {
        (self.type_and_flags & 0x00ff_ffff) as usize
    }
    pub fn flags(&self) -> u8 {
        (self.type_and_flags >> 24) as u8
    }
}

#[derive(Debug, Clone, BinRead, BinWrite)]
#[brw(little)]
pub struct PatchHeader {
    pub type_index: u32,
    pub count: u32,
}

#[derive(Debug)]
pub struct Patch {
    pub header: PatchHeader,
    pub offsets: Vec<u32>,
}

#[derive(Debug)]
pub struct Object<'a> {
    pub item: Item,
    pub class: String,
    pub bytes: &'a [u8],
}

/// ITEM indices refer to this vector directly. Slot zero is the serialized null reference.
#[derive(Debug)]
pub struct Hkx<'a> {
    pub file: TagFile<'a>,
    pub sdk_version: [u8; 8],
    pub reference: Option<TypeReference>,
    pub inline_types: Option<Types<'a>>,
    pub objects: Vec<Object<'a>>,
    pub patches: Vec<Patch>,
    /// Offsets here are relative to DATA, not the start of the tagfile.
    pub data_gaps: Vec<Raw<'a>>,
}

impl<'a> Hkx<'a> {
    /// Resolves TCRF against the supplied set. Inline TYPE files can be read with an empty array.
    pub fn parse<'c>(
        bytes: &'a [u8],
        compendia: impl IntoIterator<Item = &'c Compendium<'c>>,
    ) -> Result<Self> {
        let file = TagFile::parse(bytes)?;
        let root = &file.root;
        ensure!(root.header.tag == *b"TAG0", "expected TAG0");
        let sdk_version = read(root.require(b"SDKV")?.bytes()?)?;
        ensure!(sdk_version == *b"20180100", "unsupported Havok SDK version");
        let reference = root
            .child(b"TCRF")
            .map(|c| read::<TypeReference>(c.bytes()?))
            .transpose()?;
        let inline_types = root.child(b"TYPE").map(Types::parse).transpose()?;
        let types = match (&reference, &inline_types) {
            (Some(r), None) => {
                let c = compendia
                    .into_iter()
                    .find(|c| c.ids.contains(&r.id))
                    .with_context(|| format!("unmatched HKX compendium id {:#x}", r.id))?;
                &c.types
            }
            (None, Some(types)) => types,
            _ => anyhow::bail!("expected one TYPE or TCRF section"),
        };
        let index = root.require(b"INDX")?;
        let data = root.require(b"DATA")?.bytes()?;
        let mut layout = Layout::new(data);
        let mut objects = Vec::new();
        for item in records::<Item>(index.require(b"ITEM")?.bytes()?, 12)? {
            let (class, bytes) = if objects.is_empty() {
                ensure!(
                    item.type_and_flags == 0 && item.count == 0,
                    "missing ITEM null slot"
                );
                (String::new(), layout.take(item.offset.into(), 0)?)
            } else {
                let id = item.type_index();
                let class = types.name(id)?.to_owned();
                let len = u64::from(types.stride(id)?) * u64::from(item.count);
                let bytes = layout
                    .take(item.offset.into(), len)
                    .with_context(|| format!("ITEM {} {class}", objects.len()))?;
                (class, bytes)
            };
            objects.push(Object { item, class, bytes });
        }
        ensure!(!objects.is_empty(), "empty HKX index");
        let mut remaining = index.require(b"PTCH")?.bytes()?;
        let mut patches = Vec::new();
        while !remaining.is_empty() {
            let header: PatchHeader = read(slice(remaining, 0, 8)?)?;
            types.name(header.type_index as usize)?;
            let values = slice(remaining, 8, u64::from(header.count) * 4)?;
            let offsets = records::<u32>(values, 4)?;
            for &offset in &offsets {
                let target: u64 = read(slice(data, offset.into(), 8)?)?;
                ensure!(
                    target < objects.len() as u64,
                    "bad PTCH reference {target} at {offset:#x}"
                );
            }
            remaining = &remaining[8 + values.len()..];
            patches.push(Patch { header, offsets });
        }
        Ok(Self {
            file,
            sdk_version,
            reference,
            inline_types,
            objects,
            patches,
            data_gaps: layout.gaps(),
        })
    }
}
