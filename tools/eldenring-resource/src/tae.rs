//! 64-bit TimeAct (0x1000d). Offsets are absolute within the TAE, including group references.
pub mod params;
use crate::{
    Raw,
    layout::{Image, Layout, utf16},
};
use binrw::{BinRead, BinWrite};
use thiserror::Error;

type Result<T> = std::result::Result<T, TaeError>;

#[derive(Debug, Error)]
pub enum TaeError {
    #[error(transparent)]
    Layout(#[from] crate::LayoutError),
    #[error(
        "unsupported TAE version {version:#x}, endian flag {big_endian}, offset flag {wide_offsets:#x}"
    )]
    UnsupportedLayout {
        version: u32,
        big_endian: u8,
        wide_offsets: u8,
    },
    #[error("unsupported TAE header offsets")]
    HeaderOffsets,
    #[error("TAE file size {actual} differs from declared size {expected}")]
    FileSize { expected: u32, actual: usize },
    #[error("invalid TAE animation range at record {record}")]
    Range { record: usize },
    #[error("TAE record {record} does not match range ID {id}")]
    RangeId { record: usize, id: i32 },
    #[error("TAE range table covers {covered} of {total} animation records")]
    RangeCount { covered: usize, total: usize },
    #[error("TAE animation {id}")]
    Animation {
        id: i64,
        #[source]
        source: Box<TaeError>,
    },
    #[error("invalid TAE {kind} extent {start:#x}..{end:#x}")]
    Extent {
        kind: &'static str,
        start: u64,
        end: u64,
    },
    #[error("invalid TAE file details at {offset:#x}")]
    FileDetails {
        offset: u64,
        #[source]
        source: binrw::Error,
    },
    #[error(
        "bad TAE reference {offset:#x} into table at {base:#x} ({count} records of {stride} bytes)"
    )]
    Reference {
        offset: u64,
        base: u64,
        stride: u64,
        count: usize,
    },
    #[error("unexpected event parameter pointer {actual:#x}, expected {expected:#x} or zero")]
    ParameterPointer { expected: u64, actual: u64 },
    #[error("cannot read TAE event {event_type} in bank {bank} at {offset:#x}")]
    Parameters {
        bank: u64,
        event_type: i32,
        offset: u64,
        #[source]
        source: binrw::Error,
    },
}

impl TaeError {
    fn in_animation(self, id: i64) -> Self {
        Self::Animation {
            id,
            source: Box::new(self),
        }
    }
}

#[derive(Debug, Clone, BinRead, BinWrite)]
#[brw(little, magic = b"TAE ")]
pub struct Header {
    pub big_endian: u8,
    pub unknown_05: [u8; 2],
    pub wide_offsets: u8,
    pub version: u32,
    pub file_size: u32,
    pub flags_offset: u64,
    pub unknown_18: u64,
    pub directory_offset: u64,
    pub unknown_28: u64,
    pub event_bank: u64,
    pub unknown_38: u64,
    pub flags: [u8; 8],
    pub unknown_48: u8,
    pub unknown_49: u8,
    pub unknown_4a: [u8; 6],
    pub id: i32,
    pub animation_count: u32,
    pub animations_offset: u64,
    pub ranges_offset: u64,
    pub unknown_68: u64,
    pub animation_count_2: u64,
    pub first_body_offset: u64,
    pub unknown_80: u64,
    pub unknown_88: u64,
    pub id_2: i32,
    pub id_3: i32,
    pub unknown_98: u64,
    pub unknown_a0: u64,
    pub names_offset: u64,
    pub skeleton_name_offset: u64,
    pub sib_name_offset: u64,
    pub unknown_c0: u64,
    pub unknown_c8: u64,
}

#[derive(Debug, Clone, BinRead, BinWrite)]
#[brw(little)]
pub struct RangeTable {
    pub count: u64,
    pub offset: u64,
}

#[derive(Debug, Clone, BinRead, BinWrite)]
#[brw(little)]
pub struct AnimationRange {
    pub first_id: i32,
    pub last_id: i32,
    pub first_record_offset: u64,
}

#[derive(Debug, Clone, BinRead, BinWrite)]
#[brw(little)]
pub struct AnimationRecord {
    pub id: i64,
    pub body_offset: u64,
}

#[derive(Debug, Clone, BinRead, BinWrite)]
#[brw(little)]
pub struct Body {
    pub events_offset: u64,
    pub groups_offset: u64,
    pub times_offset: u64,
    pub file_offset: u64,
    pub event_count: u32,
    pub group_count: u32,
    pub time_count: u32,
    pub unknown_2c: u32,
}

#[derive(Debug, Clone, BinRead, BinWrite)]
#[brw(little)]
pub struct FileHeader {
    pub kind: u32,
    pub unknown_04: u32,
    pub details_offset: u64,
}

#[derive(Debug, Clone, BinRead, BinWrite)]
#[brw(little)]
#[br(import(kind: u32))]
pub enum Source {
    #[br(pre_assert(kind == 0))]
    Standard {
        loop_by_default: u8,
        imports_hkx: u8,
        allow_delay_load: u8,
        unknown_03: u8,
        source_animation_id: i32,
    },
    #[br(pre_assert(kind == 1))]
    Import {
        animation_id: i32,
        unknown_04: i32,
    },
    Unknown([u8; 8]),
}

#[derive(Debug, Clone, BinRead, BinWrite)]
#[brw(little)]
#[br(import(kind: u32))]
pub struct FileDetails {
    pub name_offset: u64,
    #[br(args(kind))]
    pub source: Source,
    pub unknown_10: u64,
    pub unknown_18: u64,
}

#[derive(Debug, Clone, BinRead, BinWrite)]
#[brw(little)]
pub struct EventRecord {
    pub start_offset: u64,
    pub end_offset: u64,
    pub data_offset: u64,
}

#[derive(Debug, Clone, BinRead, BinWrite)]
#[brw(little)]
pub struct EventData {
    pub event_type: i32,
    pub unknown_04: i32,
    pub parameters_offset: u64,
}

#[derive(Debug, Clone, BinRead, BinWrite)]
#[brw(little)]
pub struct GroupRecord {
    pub count: u64,
    pub entries_offset: u64,
    pub type_offset: u64,
    pub unknown_18: u64,
}

#[derive(Debug, Clone, BinRead, BinWrite)]
#[brw(little)]
pub struct GroupType {
    pub group_type: i32,
    pub unknown_04: u32,
    pub unknown_08: u64,
}

#[derive(Debug)]
pub struct Event<'a> {
    pub record: EventRecord,
    pub data: EventData,
    /// Includes any final alignment bytes. Event-specific schemas depend on the bank.
    pub parameters: Raw<'a>,
    pub start_seconds: f32,
    pub end_seconds: f32,
}

#[derive(Debug)]
pub struct Group {
    pub record: GroupRecord,
    pub kind: GroupType,
    pub event_offsets: Vec<u32>,
    pub event_indices: Vec<usize>,
}

#[derive(Debug)]
pub struct Animation<'a> {
    pub record: AnimationRecord,
    pub body: Body,
    pub file: FileHeader,
    pub details: Option<FileDetails>,
    pub name_utf16le: Option<&'a [u8]>,
    pub times: Vec<f32>,
    pub events: Vec<Event<'a>>,
    pub groups: Vec<Group>,
}

#[derive(Debug)]
pub struct Tae<'a> {
    pub header: Header,
    pub skeleton_utf16le: Option<&'a [u8]>,
    pub sib_utf16le: Option<&'a [u8]>,
    pub range_table: RangeTable,
    pub ranges: Vec<AnimationRange>,
    pub animations: Vec<Animation<'a>>,
    pub gaps: Vec<Raw<'a>>,
    size: usize,
}

fn index(offset: u64, base: u64, stride: u64, count: usize) -> Result<usize> {
    offset
        .checked_sub(base)
        .filter(|delta| delta % stride == 0)
        .and_then(|delta| usize::try_from(delta / stride).ok())
        .filter(|&i| i < count)
        .ok_or(TaeError::Reference {
            offset,
            base,
            stride,
            count,
        })
}

impl<'a> Tae<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self> {
        let mut layout = Layout::new(bytes);
        let h: Header = layout.one(0, 0xd0)?;
        if (h.big_endian, h.wide_offsets, h.version) != (0, 0xff, 0x1000d) {
            return Err(TaeError::UnsupportedLayout {
                version: h.version,
                big_endian: h.big_endian,
                wide_offsets: h.wide_offsets,
            });
        }
        if (h.flags_offset, h.directory_offset, h.names_offset) != (0x40, 0x50, 0xb0) {
            return Err(TaeError::HeaderOffsets);
        }
        if h.file_size as usize != bytes.len() {
            return Err(TaeError::FileSize {
                expected: h.file_size,
                actual: bytes.len(),
            });
        }
        let size = u64::from(h.file_size);
        let mut name = |offset| (offset != 0).then(|| layout.name(offset, size)).transpose();
        let skeleton_utf16le = name(h.skeleton_name_offset)?;
        let sib_utf16le = name(h.sib_name_offset)?;
        let records: Vec<AnimationRecord> =
            layout.table(h.animations_offset, h.animation_count.into(), 16)?;
        let range_table: RangeTable = layout.one(h.ranges_offset, 16)?;
        let ranges: Vec<AnimationRange> =
            layout.table(range_table.offset, range_table.count, 16)?;
        let mut covered = 0;
        for range in &ranges {
            if range.first_id > range.last_id
                || range.first_record_offset != h.animations_offset + 16 * covered as u64
            {
                return Err(TaeError::Range { record: covered });
            }
            for id in range.first_id..=range.last_id {
                if records.get(covered).map(|r| r.id) != Some(i64::from(id)) {
                    return Err(TaeError::RangeId {
                        record: covered,
                        id,
                    });
                }
                covered += 1;
            }
        }
        if covered != records.len() {
            return Err(TaeError::RangeCount {
                covered,
                total: records.len(),
            });
        }
        let bodies = records
            .iter()
            .map(|r| {
                layout
                    .one::<Body>(r.body_offset, 48)
                    .map_err(|e| TaeError::from(e).in_animation(r.id))
            })
            .collect::<Result<Vec<_>>>()?;
        let mut animations = Vec::new();
        let mut entries = records.into_iter().zip(bodies).peekable();
        while let Some((record, body)) = entries.next() {
            let end = entries.peek().map_or(size, |(_, b)| b.file_offset);
            let id = record.id;
            animations.push(
                Animation::parse(&mut layout, record, body, end).map_err(|e| e.in_animation(id))?,
            );
        }
        Ok(Self {
            header: h,
            skeleton_utf16le,
            sib_utf16le,
            range_table,
            ranges,
            animations,
            gaps: layout.gaps(),
            size: bytes.len(),
        })
    }

    /// Reconstruct the original layout, without relocating tables or regenerating references.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut out = Image::new(self.size, &self.gaps)?;
        let h = &self.header;
        out.put(0, h)?;
        if let Some(s) = self.skeleton_utf16le {
            out.put(h.skeleton_name_offset, s)?;
        }
        if let Some(s) = self.sib_utf16le {
            out.put(h.sib_name_offset, s)?;
        }
        out.put(h.ranges_offset, &self.range_table)?;
        out.put(self.range_table.offset, &self.ranges)?;
        for (i, anim) in self.animations.iter().enumerate() {
            out.put(h.animations_offset + 16 * i as u64, &anim.record)?;
            anim.write(&mut out)?;
        }
        Ok(out.finish())
    }
}

impl<'a> Animation<'a> {
    pub fn name(&self) -> Option<String> {
        self.name_utf16le.map(utf16)
    }

    fn parse(
        layout: &mut Layout<'a>,
        record: AnimationRecord,
        body: Body,
        end: u64,
    ) -> Result<Self> {
        let b = &body;
        if b.file_offset >= end {
            return Err(TaeError::Extent {
                kind: "animation",
                start: b.file_offset,
                end,
            });
        }
        let file: FileHeader = layout.one(b.file_offset, 16)?;
        let mut name_utf16le = None;
        let details = if file.details_offset == 0 {
            None
        } else {
            let mut cursor = std::io::Cursor::new(layout.take(file.details_offset, 32)?);
            let d = FileDetails::read_le_args(&mut cursor, (file.kind,)).map_err(|source| {
                TaeError::FileDetails {
                    offset: file.details_offset,
                    source,
                }
            })?;
            // With no name, this pointer may equal the next table, next file or EOF.
            let limit = [b.times_offset, b.events_offset, b.groups_offset, end]
                .into_iter()
                .filter(|&p| p != 0)
                .min()
                .unwrap_or(end);
            if d.name_offset > limit {
                return Err(TaeError::Extent {
                    kind: "name",
                    start: d.name_offset,
                    end: limit,
                });
            }
            if d.name_offset != 0 && d.name_offset < limit {
                name_utf16le = Some(layout.name(d.name_offset, limit)?);
            }
            Some(d)
        };
        let times: Vec<f32> = layout.table(b.times_offset, b.time_count.into(), 4)?;
        let time = |offset| index(offset, b.times_offset, 4, times.len()).map(|i| times[i]);
        let records: Vec<EventRecord> = layout.table(b.events_offset, b.event_count.into(), 24)?;
        let mut events = Vec::new();
        let data_end = if b.groups_offset != 0 {
            b.groups_offset
        } else {
            end
        };
        let mut records = records.into_iter().peekable();
        while let Some(record) = records.next() {
            let start_seconds = time(record.start_offset)?;
            let end_seconds = time(record.end_offset)?;
            let data: EventData = layout.one(record.data_offset, 16)?;
            let offset = record.data_offset + 16;
            if data.parameters_offset != offset && data.parameters_offset != 0 {
                return Err(TaeError::ParameterPointer {
                    expected: offset,
                    actual: data.parameters_offset,
                });
            }
            let next = records.peek().map_or(data_end, |r| r.data_offset);
            if next > end || next < offset {
                return Err(TaeError::Extent {
                    kind: "event",
                    start: offset,
                    end: next,
                });
            }
            let parameters = Raw {
                offset,
                bytes: layout.take(offset, next - offset)?,
            };
            events.push(Event {
                record,
                data,
                parameters,
                start_seconds,
                end_seconds,
            });
        }
        let mut groups = Vec::new();
        for record in layout.table::<GroupRecord>(b.groups_offset, b.group_count.into(), 32)? {
            let kind = layout.one(record.type_offset, 16)?;
            let event_offsets: Vec<u32> = layout.table(record.entries_offset, record.count, 4)?;
            let event_indices = event_offsets
                .iter()
                .map(|&o| index(o.into(), b.events_offset, 24, events.len()))
                .collect::<Result<Vec<_>>>()?;
            groups.push(Group {
                record,
                kind,
                event_offsets,
                event_indices,
            });
        }
        Ok(Self {
            record,
            body,
            file,
            details,
            name_utf16le,
            times,
            events,
            groups,
        })
    }

    fn write(&self, out: &mut Image) -> Result<()> {
        let b = &self.body;
        out.put(self.record.body_offset, b)?;
        out.put(b.file_offset, &self.file)?;
        if let Some(d) = &self.details {
            out.put(self.file.details_offset, d)?;
            if let Some(name) = self.name_utf16le {
                out.put(d.name_offset, name)?;
            }
        }
        out.put(b.times_offset, &self.times)?;
        for (i, e) in self.events.iter().enumerate() {
            out.put(b.events_offset + 24 * i as u64, &e.record)?;
            out.put(e.record.data_offset, &e.data)?;
            out.put(e.parameters.offset, e.parameters.bytes)?;
        }
        for (i, g) in self.groups.iter().enumerate() {
            out.put(b.groups_offset + 32 * i as u64, &g.record)?;
            out.put(g.record.type_offset, &g.kind)?;
            out.put(g.record.entries_offset, &g.event_offsets)?;
        }
        Ok(())
    }
}
