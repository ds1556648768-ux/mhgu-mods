//! PC texture packages and the first 2D surface of a DDS.
use crate::layout::{LayoutError, read, slice, wide};
use binrw::{BinRead, BinWrite};
use texture2ddecoder as bc;

#[derive(Debug, thiserror::Error)]
pub enum TpfError {
    #[error(transparent)]
    Layout(#[from] LayoutError),
    #[error("unsupported DDS surface, FourCC {fourcc:?}, DXGI {dxgi:?}")]
    Surface { fourcc: [u8; 4], dxgi: Option<u32> },
    #[error("invalid texture: {0}")]
    Texture(&'static str),
}
type Result<T> = std::result::Result<T, TpfError>;

#[derive(Debug, BinRead, BinWrite)]
#[brw(little, magic = b"TPF\0")]
pub struct Header {
    pub data_size: u32,
    pub count: u32,
    #[br(assert(platform==0))]
    pub platform: u8,
    pub flags: u8,
    #[br(assert(encoding==1))]
    pub encoding: u8,
    pub unknown_0f: u8,
}

#[derive(Debug, BinRead, BinWrite)]
#[brw(little)]
pub struct Entry {
    pub offset: u32,
    pub size: u32,
    pub format: u8,
    pub kind: u8,
    pub mip_count: u8,
    pub flags: u8,
    pub name_offset: u32,
    pub has_floats: u32,
}

#[derive(Debug, BinRead, BinWrite)]
#[brw(little)]
pub struct Extra {
    pub unknown_00: u32,
    pub byte_count: u32,
}

#[derive(Debug)]
pub struct Texture<'a> {
    pub entry: Entry,
    pub name: String,
    pub extra: Option<(Extra, Vec<f32>)>,
    pub data: &'a [u8],
}

#[derive(Debug)]
pub struct Tpf<'a> {
    pub header: Header,
    pub textures: Vec<Texture<'a>>,
    pub bytes: &'a [u8],
}

impl<'a> Tpf<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self> {
        let header: Header = read(slice(bytes, 0, 16)?)?;
        let mut offset = 16;
        let mut textures = vec![];
        for _ in 0..header.count {
            let entry: Entry = read(slice(bytes, offset, 20)?)?;
            offset += 20;
            let extra = if entry.has_floats != 0 {
                let info: Extra = read(slice(bytes, offset, 8)?)?;
                let payload = slice(bytes, offset + 8, info.byte_count.into())?;
                offset += 8 + u64::from(info.byte_count);
                Some((info, crate::layout::records(payload, 4)?))
            } else {
                None
            };
            let name = wide(bytes, entry.name_offset.into())?;
            let data = slice(bytes, entry.offset.into(), entry.size.into())?;
            textures.push(Texture {
                entry,
                name,
                extra,
                data,
            });
        }
        Ok(Self {
            header,
            textures,
            bytes,
        })
    }
}

#[derive(Debug, BinRead, BinWrite)]
#[brw(little, magic = b"DDS ")]
pub struct DdsHeader {
    #[br(assert(size==124))]
    pub size: u32,
    pub flags: u32,
    pub height: u32,
    pub width: u32,
    pub pitch_or_size: u32,
    pub depth: u32,
    pub mip_count: u32,
    pub reserved_20: [u32; 11],
    pub pixel_format_size: u32,
    pub pixel_flags: u32,
    pub fourcc: [u8; 4],
    pub bits: u32,
    pub masks: [u32; 4],
    pub caps: [u32; 4],
    pub reserved_7c: u32,
}

#[derive(Debug, BinRead, BinWrite)]
#[brw(little)]
pub struct Dx10 {
    pub format: u32,
    pub dimension: u32,
    pub flags: u32,
    pub array_size: u32,
    pub flags2: u32,
}

#[derive(Debug)]
pub struct Dds<'a> {
    pub header: DdsHeader,
    pub dx10: Option<Dx10>,
    pub data: &'a [u8],
}

impl<'a> Dds<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self> {
        let header: DdsHeader = read(slice(bytes, 0, 128)?)?;
        let (dx10, data) = if &header.fourcc == b"DX10" {
            (Some(read(slice(bytes, 128, 20)?)?), &bytes[148..])
        } else {
            (None, &bytes[128..])
        };
        Ok(Self { header, dx10, data })
    }

    /// RGBA8, retaining the source transfer function. Mips and array slices
    /// stay available in data. The target texture writer builds its own mips.
    pub fn rgba8(&self) -> Result<Vec<u8>> {
        let h = &self.header;
        let (w, y) = (h.width as usize, h.height as usize);
        if w == 0 || y == 0 || w > 16384 || y > 16384 {
            return Err(TpfError::Texture("DDS dimensions"));
        }
        let dxgi = self.dx10.as_ref().map(|d| d.format);
        let unsupported = || TpfError::Surface {
            fourcc: h.fourcc,
            dxgi,
        };
        let format = match &h.fourcc {
            b"DXT1" => 71,
            b"DXT3" => 74,
            b"DXT5" => 77,
            b"ATI1" | b"BC4U" => 80,
            b"ATI2" | b"BC5U" => 83,
            b"DX10" => dxgi.ok_or_else(unsupported)?,
            _ if h.bits == 32 && h.pixel_flags & 0x40 != 0 => match h.masks[..3] {
                [255, 65280, 16711680] => 28,
                [16711680, 65280, 255] => 87,
                _ => return Err(unsupported()),
            },
            _ => return Err(unsupported()),
        };
        if matches!(format, 28 | 29 | 87 | 91) {
            let mut out = slice(self.data, 0, (w * y * 4) as u64)?.to_vec();
            for pixel in out.as_chunks_mut::<4>().0 {
                if format >= 87 {
                    pixel.swap(0, 2)
                }
                if dxgi.is_none() && h.masks[3] == 0 {
                    pixel[3] = 255
                }
            }
            return Ok(out);
        }
        type Decoder = fn(&[u8], usize, usize, &mut [u32]) -> std::result::Result<(), &'static str>;
        let (size, decode): (usize, Decoder) = match format {
            70..=72 => (8, bc::decode_bc1a),
            73..=75 => (16, bc::decode_bc2),
            76..=78 => (16, bc::decode_bc3),
            79 | 80 => (8, bc::decode_bc4),
            82 | 83 => (16, bc::decode_bc5),
            97..=99 => (16, bc::decode_bc7),
            _ => return Err(unsupported()),
        };
        let data = slice(self.data, 0, (w.div_ceil(4) * y.div_ceil(4) * size) as u64)?;
        let mut pixels = vec![0; w * y];
        decode(data, w, y, &mut pixels).map_err(TpfError::Texture)?;
        Ok(pixels
            .into_iter()
            .flat_map(|p| {
                let [b, g, r, a] = p.to_le_bytes();
                [r, g, b, a]
            })
            .collect())
    }
}
