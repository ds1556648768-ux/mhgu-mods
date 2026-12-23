//! Material definitions referenced by FLVER material paths.
use crate::layout::{LayoutError, read, slice, table, wide};
use binrw::{BinRead, BinWrite};
use std::collections::BTreeSet;

type Result<T> = std::result::Result<T, LayoutError>;

#[derive(Debug, BinRead, BinWrite)]
#[brw(little, magic = b"MAB\0")]
pub struct Header {
    #[br(assert(version==2))]
    pub version: u32,
    pub shader_offset: u64,
    pub source_offset: u64,
    pub key: u32,
    pub param_count: u32,
    pub sampler_count: u32,
    pub unknown_24: [u32; 5],
}

#[derive(Debug, BinRead, BinWrite)]
#[brw(little)]
pub struct ParamRecord {
    pub name_offset: u64,
    pub value_offset: u64,
    pub key: u32,
    pub kind: u32,
    pub unknown_18: [u32; 4],
}

#[derive(Debug, BinRead, BinWrite)]
#[brw(little)]
pub struct SamplerRecord {
    pub type_offset: u64,
    pub path_offset: u64,
    pub key: u32,
    pub unknown_14: [f32; 2],
    pub unknown_1c: [u32; 5],
}

#[derive(Debug)]
pub enum Value {
    Bool(u8),
    Int(i32),
    Int2([i32; 2]),
    Float(Vec<f32>),
    Unknown,
}

#[derive(Debug)]
pub struct Parameter<'a> {
    pub record: ParamRecord,
    pub name: String,
    pub value: Value,
    /// Includes any unclassified words after the typed value, e.g. float3 storage.
    pub raw: &'a [u8],
}

#[derive(Debug)]
pub struct Sampler {
    pub record: SamplerRecord,
    pub name: String,
    pub path: String,
}

#[derive(Debug)]
pub struct Matbin<'a> {
    pub bytes: &'a [u8],
    pub header: Header,
    pub shader: String,
    pub source: String,
    pub params: Vec<Parameter<'a>>,
    pub samplers: Vec<Sampler>,
}

impl<'a> Matbin<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self> {
        let header: Header = read(slice(bytes, 0, 56)?)?;
        let records: Vec<ParamRecord> = table(bytes, 56, header.param_count, 40)?;
        let refs: Vec<SamplerRecord> = table(
            bytes,
            56 + 40 * u64::from(header.param_count),
            header.sampler_count,
            48,
        )?;
        let shader = wide(bytes, header.shader_offset)?;
        let source = wide(bytes, header.source_offset)?;
        let mut starts = BTreeSet::from([
            header.shader_offset,
            header.source_offset,
            bytes.len() as u64,
        ]);
        for r in &records {
            starts.extend([r.name_offset, r.value_offset])
        }
        let mut samplers = Vec::with_capacity(refs.len());
        for record in refs {
            starts.extend([record.type_offset, record.path_offset]);
            samplers.push(Sampler {
                name: wide(bytes, record.type_offset)?,
                path: wide(bytes, record.path_offset)?,
                record,
            });
        }
        let mut params = Vec::with_capacity(records.len());
        for record in records {
            let name = wide(bytes, record.name_offset)?;
            let start = record.value_offset;
            let end = starts
                .range((std::ops::Bound::Excluded(start), std::ops::Bound::Unbounded))
                .next()
                .copied()
                .unwrap_or(start);
            let raw = slice(bytes, start, end - start)?;
            let value = match record.kind {
                0 => Value::Bool(read(slice(raw, 0, 1)?)?),
                4 => Value::Int(read(slice(raw, 0, 4)?)?),
                5 => Value::Int2(read(slice(raw, 0, 8)?)?),
                k @ 8..=12 => Value::Float(table(raw, 0, k - 7, 4)?),
                _ => Value::Unknown,
            };
            params.push(Parameter {
                record,
                name,
                value,
                raw,
            });
        }
        Ok(Self {
            bytes,
            header,
            shader,
            source,
            params,
            samplers,
        })
    }
}
