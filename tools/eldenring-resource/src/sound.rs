//! PC Wwise banks, embedded media and standalone WEM streams.
use crate::layout::{LayoutError, read, records, slice, table};
use binrw::{BinRead, BinWrite};
use std::io::Cursor;
use ww2ogg::{CodebookLibrary, WwiseRiffVorbis};

#[derive(Debug, thiserror::Error)]
pub enum SoundError {
    #[error(transparent)]
    Layout(#[from] LayoutError),
    #[error("missing sound chunk {0:?}")]
    Missing([u8; 4]),
    #[error("Wwise media {0} not embedded in this bank")]
    MissingMedia(u32),
    #[error("unsupported WEM format {0:#06x}, {1} bits")]
    Codec(u16, u16),
    #[error("invalid audio: {0}")]
    Invalid(&'static str),
    #[error("WEM packet conversion failed")]
    Packets(#[from] ww2ogg::WemError),
    #[error("Vorbis decode failed")]
    Vorbis(#[from] lewton::VorbisError),
}
type Result<T> = std::result::Result<T, SoundError>;

/// Base Wwise event name before category-dependent ID substitutions.
/// The event-name table (140DC37A0) and decimal formatter (140DBC9F0)
/// take a type and a nine-digit ID. Media and AEI IDs are separate.
pub fn play_event_name(sound_type: i32, id: i32) -> Option<String> {
    let category = char::from(*b"acfopsmvxbiyzegdw".get(sound_type as usize)?);
    (0..1_000_000_000)
        .contains(&id)
        .then(|| format!("Play_{category}{id:09}"))
}

#[derive(Debug, BinRead, BinWrite)]
#[brw(little, magic = b"AEI\0")]
pub struct EventHeader {
    #[br(assert(version==0x10000))]
    pub version: u32,
    pub count: u32,
    pub unknown_0c: u32,
}

#[derive(Debug, BinRead, BinWrite)]
#[brw(little)]
pub struct EventRecord {
    pub id: u32,
    pub unknown_04: f32,
    pub settings_offset: u64,
    pub setting_count: u32,
    pub unknown_14: f32,
}

#[derive(Debug, BinRead, BinWrite)]
#[brw(little)]
pub struct SettingRecord {
    pub name_offset: u64,
    pub value_offset: u64,
}

#[derive(Debug)]
pub struct Setting<'a> {
    pub record: SettingRecord,
    pub name: &'a str,
    pub value: &'a str,
}

#[derive(Debug)]
pub struct Event<'a> {
    pub record: EventRecord,
    pub settings: Vec<Setting<'a>>,
}

/// Event settings (.moaei). These IDs are independent of the bank's media IDs.
#[derive(Debug)]
pub struct EventInfo<'a> {
    pub header: EventHeader,
    pub events: Vec<Event<'a>>,
    pub bytes: &'a [u8],
}

impl<'a> EventInfo<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self> {
        let header: EventHeader = read(slice(bytes, 0, 16)?)?;
        let records: Vec<EventRecord> = table(bytes, 16, header.count, 24)?;
        let text = |offset: u64| {
            bytes
                .get(offset as usize..)
                .and_then(|data| std::ffi::CStr::from_bytes_until_nul(data).ok())
                .and_then(|s| s.to_str().ok())
                .ok_or(SoundError::Invalid("AEI string"))
        };
        let mut events = Vec::with_capacity(records.len());
        for record in records {
            let pairs: Vec<SettingRecord> =
                table(bytes, record.settings_offset, record.setting_count, 16)?;
            let mut settings = Vec::with_capacity(pairs.len());
            for pair in pairs {
                settings.push(Setting {
                    name: text(pair.name_offset)?,
                    value: text(pair.value_offset)?,
                    record: pair,
                });
            }
            events.push(Event { record, settings })
        }
        Ok(Self {
            header,
            events,
            bytes,
        })
    }
}

#[derive(Debug, BinRead, BinWrite)]
#[brw(little)]
pub struct ChunkHeader {
    pub id: [u8; 4],
    pub size: u32,
}

#[derive(Debug)]
pub struct Chunk<'a> {
    pub header: ChunkHeader,
    pub bytes: &'a [u8],
    pub padding: &'a [u8],
}

fn chunks(mut bytes: &[u8], riff: bool) -> Result<Vec<Chunk<'_>>> {
    let mut out = vec![];
    while !bytes.is_empty() {
        let header: ChunkHeader = read(slice(bytes, 0, 8)?)?;
        let data = slice(bytes, 8, header.size.into())?;
        bytes = &bytes[8 + data.len()..];
        let pad = usize::from(riff && header.size % 2 == 1 && bytes.first() == Some(&0));
        let (padding, rest) = bytes.split_at(pad);
        out.push(Chunk {
            header,
            bytes: data,
            padding,
        });
        bytes = rest;
    }
    Ok(out)
}

fn find<'a>(chunks: &[Chunk<'a>], id: [u8; 4]) -> Result<&'a [u8]> {
    chunks
        .iter()
        .find(|c| c.header.id == id)
        .map(|c| c.bytes)
        .ok_or(SoundError::Missing(id))
}

#[derive(Debug, BinRead, BinWrite)]
#[brw(little)]
pub struct BankHeader {
    pub version: u32,
    pub id: u32,
    pub language: u32,
    pub flags: u32,
}

#[derive(Debug, BinRead, BinWrite)]
#[brw(little)]
pub struct Media {
    pub id: u32,
    pub offset: u32,
    pub size: u32,
}

#[derive(Debug, BinRead, BinWrite)]
#[brw(little)]
pub struct ObjectHeader {
    pub kind: u8,
    pub size: u32,
    pub id: u32,
}

#[derive(Debug)]
pub struct Object<'a> {
    pub header: ObjectHeader,
    pub payload: &'a [u8],
}

#[derive(Debug)]
pub struct Bank<'a> {
    pub chunks: Vec<Chunk<'a>>,
    pub header: BankHeader,
    pub media: Vec<Media>,
    pub objects: Vec<Object<'a>>,
}

impl<'a> Bank<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self> {
        let chunks = chunks(bytes, false)?;
        let header = read(slice(find(&chunks, *b"BKHD")?, 0, 16)?)?;
        let media = records(find(&chunks, *b"DIDX").unwrap_or_default(), 12)?;
        let mut objects = vec![];
        if let Ok(hirc) = find(&chunks, *b"HIRC") {
            let count: u32 = read(slice(hirc, 0, 4)?)?;
            let mut at = 4;
            for _ in 0..count {
                let header: ObjectHeader = read(slice(hirc, at, 9)?)?;
                let size = header
                    .size
                    .checked_sub(4)
                    .ok_or(SoundError::Invalid("HIRC size"))?;
                let payload = slice(hirc, at + 9, size.into())?;
                at += 5 + u64::from(header.size);
                objects.push(Object { header, payload });
            }
        }
        Ok(Self {
            chunks,
            header,
            media,
            objects,
        })
    }

    pub fn wem(&self, id: u32) -> Result<Wem<'a>> {
        let entry = self
            .media
            .iter()
            .find(|m| m.id == id)
            .ok_or(SoundError::MissingMedia(id))?;
        Wem::parse(slice(
            find(&self.chunks, *b"DATA")?,
            entry.offset.into(),
            entry.size.into(),
        )?)
    }
}

#[derive(Debug, BinRead, BinWrite)]
#[brw(little, magic = b"RIFF")]
pub struct Riff {
    pub size: u32,
    #[br(assert(form == *b"WAVE"))]
    pub form: [u8; 4],
}

#[derive(Debug, BinRead, BinWrite)]
#[brw(little)]
pub struct Format {
    pub codec: u16,
    pub channels: u16,
    pub rate: u32,
    pub bytes_per_second: u32,
    pub block_size: u16,
    pub bits: u16,
}

#[derive(Debug, BinRead, BinWrite)]
#[brw(little)]
pub struct Vorbis {
    pub extra_size: u16,
    pub unknown_12: u16,
    pub channel_layout: u32,
    pub frames: u32,
    pub loop_start_packet: u32,
    pub loop_end_packet: u32,
    pub loop_begin_extra: u16,
    pub loop_end_extra: u16,
    pub seek_bytes: u32,
    pub audio_offset: u32,
    pub max_packet: u16,
    pub last_granule_extra: u16,
    pub decode_size: u32,
    pub decode_size_64: u32,
    pub uid: u32,
    pub small_block_log: u8,
    pub large_block_log: u8,
}

#[derive(Debug)]
pub struct Wem<'a> {
    pub bytes: &'a [u8],
    pub trailing: &'a [u8],
    pub riff: Riff,
    pub chunks: Vec<Chunk<'a>>,
    pub format: Format,
    pub vorbis: Option<Vorbis>,
    pub data: &'a [u8],
}

impl<'a> Wem<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self> {
        let riff: Riff = read(slice(bytes, 0, 12)?)?;
        let record = slice(bytes, 0, 8 + u64::from(riff.size))?;
        let (bytes, trailing) = bytes.split_at(record.len());
        let chunks = chunks(
            bytes.get(12..).ok_or(SoundError::Invalid("RIFF size"))?,
            true,
        )?;
        let fmt = find(&chunks, *b"fmt ")?;
        let format: Format = read(slice(fmt, 0, 16)?)?;
        let data = find(&chunks, *b"data")?;
        let vorbis = if format.codec == 0xffff && fmt.len() == 66 {
            Some(read(&fmt[16..])?)
        } else {
            None
        };
        Ok(Self {
            bytes,
            trailing,
            riff,
            chunks,
            format,
            vorbis,
            data,
        })
    }

    /// Mix channels at equal gain. Keep Vorbis peaks in floating point until
    /// the whole recording can be scaled to i16 without clipping transients.
    pub fn mono(&self) -> Result<Vec<i16>> {
        let f = &self.format;
        let channels = usize::from(f.channels);
        if channels == 0 || f.rate == 0 {
            return Err(SoundError::Invalid("channel count or sample rate"));
        }
        let out: Vec<i16> = if let Some(info) = &self.vorbis {
            let mut packets =
                WwiseRiffVorbis::new(Cursor::new(self.bytes), CodebookLibrary::aotuv_codebooks()?)?;
            let mut ogg = vec![];
            packets.generate_ogg(&mut ogg)?;
            let mut reader = lewton::inside_ogg::OggStreamReader::new(Cursor::new(ogg))?;
            let mut samples = Vec::new();
            while let Some(pcm) = reader.read_dec_packet_generic::<Vec<Vec<f32>>>()? {
                samples.extend(
                    (0..pcm[0].len()).map(|i| {
                        pcm.iter().map(|channel| channel[i]).sum::<f32>() / channels as f32
                    }),
                );
            }
            samples.truncate(info.frames as usize);
            let peak = samples.iter().fold(1f32, |x, y| x.max(y.abs()));
            let gain = f32::from(i16::MAX) / peak;
            samples
                .into_iter()
                .map(|v| (v * gain).round() as i16)
                .collect()
        } else if f.codec == 1 && f.bits == 16 {
            if !self.data.len().is_multiple_of(channels * 2) {
                return Err(SoundError::Invalid("partial PCM frame"));
            }
            self.data
                .chunks_exact(channels * 2)
                .map(|frame| {
                    let sum = frame
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .map(|&v| i32::from(i16::from_le_bytes(v)))
                        .sum::<i32>();
                    (sum / i32::from(f.channels)) as i16
                })
                .collect()
        } else {
            return Err(SoundError::Codec(f.codec, f.bits));
        };
        if out.is_empty() {
            return Err(SoundError::Invalid("empty stream"));
        }
        Ok(out)
    }
}
