use super::{Attribute, FaceSet, Flver, FlverError, Mesh, Result};
use crate::layout::{slice, table};
use glam::{Vec2, Vec3, Vec4};

/// Primary geometry. Additional motion-blur positions and tangent frames remain
/// available through the buffer layouts and original byte ranges.
#[derive(Debug, Clone, Default)]
pub struct Vertex {
    pub position: Vec3,
    pub normal: Vec3,
    pub normal_w: i16,
    pub tangent: Vec4,
    pub bitangent: Vec4,
    pub uv: [Vec2; 4],
    pub colors: [[u8; 4]; 2],
    pub indices: [u16; 4],
    pub weights: [f32; 4],
}

impl FaceSet {
    pub fn is_primary(&self) -> bool {
        self.flags & 0x8700_0000 == 0
    }
}

impl Flver<'_> {
    pub fn triangles(&self, face: &FaceSet, vertices: usize) -> Result<Vec<[u32; 3]>> {
        let bits = if face.index_bits == 0 {
            self.header.index_bits.into()
        } else {
            face.index_bits
        };
        let start = face.index_offset.into();
        let indices: Vec<u32> = match bits {
            16 => table::<u16>(self.data, start, face.index_count, 2)?
                .into_iter()
                .map(u32::from)
                .collect(),
            32 => table(self.data, start, face.index_count, 4)?,
            _ => return Err(FlverError::Invalid("face index width")),
        };
        let mut result = Vec::with_capacity(indices.len() / 3);
        if face.triangle_strip == 0 {
            let (triangles, tail) = indices.as_chunks::<3>();
            if !tail.is_empty() {
                return Err(FlverError::Invalid("triangle list"));
            }
            result.extend_from_slice(triangles);
        } else {
            for strip in indices.split(|&i| i == u32::MAX || i == 65535 && vertices <= 65535) {
                for (i, w) in strip.windows(3).enumerate() {
                    let [a, b, c] = [w[0], w[1], w[2]];
                    if a != b && b != c && a != c {
                        result.push(if i % 2 == 0 { [a, b, c] } else { [b, a, c] });
                    }
                }
            }
        }
        if let Some(&i) = result
            .as_flattened()
            .iter()
            .find(|&&i| i as usize >= vertices)
        {
            return Err(FlverError::Index("vertex", i));
        }
        Ok(result)
    }

    pub fn attributes(&self, layout: u32) -> Result<Vec<Attribute>> {
        let l = self
            .layouts
            .get(layout as usize)
            .ok_or(FlverError::Index("layout", layout))?;
        Ok(table(self.bytes, l.attributes_offset.into(), l.count, 20)?)
    }

    pub fn vertices(&self, mesh: &Mesh) -> Result<Vec<Vertex>> {
        let streams = table::<u32>(self.bytes, mesh.buffers_offset.into(), mesh.buffer_count, 4)?;
        let mut vertices = Vec::new();
        let mut positions = false;
        let mut uv = 0;
        for stream in streams {
            let b = self
                .buffers
                .get(stream as usize)
                .ok_or(FlverError::Index("stream", stream))?;
            let data = slice(
                self.data,
                b.offset.into(),
                u64::from(b.stride) * u64::from(b.count),
            )?;
            if b.stride == 0 || b.count == 0 {
                return Err(FlverError::Invalid("empty vertex buffer"));
            }
            if vertices.is_empty() {
                vertices.resize(b.count as usize, Vertex::default())
            }
            if vertices.len() != b.count as usize {
                return Err(FlverError::Invalid("stream length"));
            }
            for attr in self.attributes(b.layout)? {
                // Separate streams may repeat position/normal/tangent for motion blur.
                if matches!(attr.semantic, 0 | 3 | 6) && attr.index != 0 {
                    continue;
                }
                let n = attr.width()?;
                let off = attr.offset as usize;
                if off + n > b.stride as usize {
                    return Err(FlverError::Invalid("vertex stride"));
                }
                for (v, row) in vertices
                    .iter_mut()
                    .zip(data.chunks_exact(b.stride as usize))
                {
                    attr.apply(v, &row[off..off + n], uv)?;
                }
                if attr.semantic == 0 {
                    positions = true
                }
                if attr.semantic == 5 {
                    uv += if matches!(attr.format, 3 | 19 | 22 | 46) {
                        2
                    } else {
                        1
                    }
                }
            }
        }
        if !positions {
            return Err(FlverError::Invalid("missing positions"));
        }
        Ok(vertices)
    }
}

impl Attribute {
    fn unsupported(&self) -> FlverError {
        FlverError::Attribute {
            semantic: self.semantic,
            format: self.format,
        }
    }

    fn width(&self) -> Result<usize> {
        match self.format {
            16..=21 | 23 | 45 | 47 => Ok(4),
            1 | 22 | 24 | 26 | 46 => Ok(8),
            2 => Ok(12),
            3 => Ok(16),
            _ => Err(self.unsupported()),
        }
    }

    fn apply(&self, v: &mut Vertex, bytes: &[u8], uv: usize) -> Result<()> {
        // Width checked once per attribute against the stream stride.
        let word = |i: usize| u16::from_le_bytes(bytes.as_chunks::<2>().0[i]);
        let float = |i: usize| f32::from_le_bytes(bytes.as_chunks::<4>().0[i]);
        let xyz = || Vec3::new(float(0), float(1), float(2));
        let unorm = || Vec4::from_array(std::array::from_fn(|i| (bytes[i] as f32 - 127.) / 127.));
        let snorm = || Vec4::from_array(std::array::from_fn(|i| word(i) as i16 as f32 / 32767.));
        let packed_uv = |i| Vec2::new(word(i) as i16 as f32, word(i + 1) as i16 as f32) / 2048.;
        match (self.semantic, self.format) {
            (0, 2 | 3) => v.position = xyz(),
            (1, 16) => v.weights = std::array::from_fn(|i| bytes[i] as i8 as f32 / 127.),
            (1, 19) => v.weights = std::array::from_fn(|i| bytes[i] as f32 / 255.),
            (1, 22) => v.weights = std::array::from_fn(|i| (word(i) ^ 0x8000) as f32 / 65535.),
            (1, 26) => v.weights = snorm().to_array(),
            (2, 17 | 18 | 47) => v.indices = std::array::from_fn(|i| u16::from(bytes[i])),
            (2, 23) => v.indices = [word(0), word(1), 0, 0],
            (2, 24) => v.indices = std::array::from_fn(word),
            (3, 2 | 3) => {
                v.normal = xyz();
                if self.format == 3 {
                    v.normal_w = float(3) as i16
                }
            }
            (3, 16 | 17 | 19 | 47) => {
                v.normal = unorm().truncate();
                v.normal_w = bytes[3].into();
            }
            (3, 26) => {
                v.normal = snorm().truncate();
                v.normal_w = word(3) as i16
            }
            (5, _) => {
                let (first, second) = match self.format {
                    1 | 2 => (Vec2::new(float(0), float(1)), None),
                    3 => (
                        Vec2::new(float(0), float(1)),
                        Some(Vec2::new(float(2), float(3))),
                    ),
                    16 | 17 | 18 | 21 | 45 => (packed_uv(0), None),
                    22 | 46 => (packed_uv(0), Some(packed_uv(2))),
                    19 => (
                        Vec2::new(bytes[0] as f32, bytes[1] as f32) / 255.,
                        Some(Vec2::new(bytes[2] as f32, bytes[3] as f32) / 255.),
                    ),
                    _ => return Err(self.unsupported()),
                };
                if let Some(out) = v.uv.get_mut(uv) {
                    *out = first
                }
                if let (Some(out), Some(second)) = (v.uv.get_mut(uv + 1), second) {
                    *out = second
                }
            }
            (6 | 7, _) => {
                let dir = match self.format {
                    16 | 17 | 19 | 47 => unorm(),
                    3 => xyz().extend(float(3)),
                    26 => snorm(),
                    _ => return Err(self.unsupported()),
                };
                if self.semantic == 6 {
                    v.tangent = dir
                } else {
                    v.bitangent = dir
                }
            }
            (10, 16 | 19) if self.index < 2 => v.colors[self.index as usize].copy_from_slice(bytes),
            _ => return Err(self.unsupported()),
        }
        Ok(())
    }
}
