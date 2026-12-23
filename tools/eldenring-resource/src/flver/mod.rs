//! PC FLVER2 meshes, attachment points and material references.
mod records;
mod vertex;

use crate::layout::{LayoutError, read, slice, table, wide};
use glam::{Mat4, Quat, Vec3};
pub use records::*;
pub use vertex::Vertex;

#[derive(Debug, thiserror::Error)]
pub enum FlverError {
    #[error(transparent)]
    Layout(#[from] LayoutError),
    #[error("invalid FLVER {0} index {1}")]
    Index(&'static str, u32),
    #[error("invalid FLVER node hierarchy at {0}")]
    Parent(usize),
    #[error("invalid FLVER {0}")]
    Invalid(&'static str),
    #[error("unsupported FLVER semantic {semantic} format {format}")]
    Attribute { semantic: u32, format: u32 },
}
pub type Result<T> = std::result::Result<T, FlverError>;

#[derive(Debug)]
pub struct Gx<'a> {
    pub header: GxHeader,
    pub data: &'a [u8],
}

#[derive(Debug)]
pub struct Flver<'a> {
    /// Original bytes include shared strings, padding and unused vertex channels.
    pub bytes: &'a [u8],
    pub header: Header,
    pub dummies: Vec<Dummy>,
    pub materials: Vec<Material>,
    pub nodes: Vec<Node>,
    pub meshes: Vec<Mesh>,
    pub faces: Vec<FaceSet>,
    pub buffers: Vec<VertexBuffer>,
    pub layouts: Vec<Layout>,
    pub textures: Vec<Texture>,
    pub skeletons: SkeletonSet,
    pub base_bones: Vec<Bone>,
    pub all_bones: Vec<Bone>,
    data: &'a [u8],
}

impl Node {
    pub fn local(&self) -> Mat4 {
        let [x, y, z] = self.rotation;
        Mat4::from_scale_rotation_translation(
            Vec3::from_array(self.scale),
            Quat::from_rotation_y(y) * Quat::from_rotation_z(z) * Quat::from_rotation_x(x),
            Vec3::from_array(self.translation),
        )
    }
}

impl<'a> Flver<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self> {
        let header: Header = read(slice(bytes, 0, 128)?)?;
        let data = slice(bytes, header.data_offset.into(), header.data_size.into())?;
        let mut offset = 128u64;
        macro_rules! next {
            ($field:ident, $size:literal) => {{
                let rows = table(bytes, offset, header.$field, $size)?;
                offset += u64::from(header.$field) * $size;
                rows
            }};
        }
        let dummies = next!(dummy_count, 64);
        let materials = next!(material_count, 32);
        let nodes = next!(node_count, 128);
        let meshes = next!(mesh_count, 48);
        let faces = next!(face_set_count, 32);
        let buffers = next!(buffer_count, 32);
        let layouts = next!(layout_count, 16);
        let textures = next!(texture_count, 32);
        let skeletons: SkeletonSet = read(slice(bytes, offset, 32)?)?;
        let base_bones = table(
            bytes,
            skeletons.base_offset.into(),
            skeletons.base_count.into(),
            16,
        )?;
        let all_bones = table(
            bytes,
            skeletons.all_offset.into(),
            skeletons.all_count.into(),
            16,
        )?;
        Ok(Self {
            bytes,
            header,
            dummies,
            materials,
            nodes,
            meshes,
            faces,
            buffers,
            layouts,
            textures,
            skeletons,
            base_bones,
            all_bones,
            data,
        })
    }

    pub fn name(&self, offset: u32) -> Result<String> {
        Ok(wide(self.bytes, offset.into())?)
    }

    pub fn material_textures(&self, material: &Material) -> Result<&[Texture]> {
        let start = material.first_texture as usize;
        self.textures
            .get(start..start + material.texture_count as usize)
            .ok_or(FlverError::Index("texture", material.first_texture))
    }

    pub fn gx(&self, material: &Material) -> Result<Vec<Gx<'a>>> {
        let mut offset = u64::from(material.gx_offset);
        let mut items = vec![];
        while offset != 0 {
            let header: GxHeader = read(slice(self.bytes, offset, 12)?)?;
            let terminal = matches!(i32::from_le_bytes(header.id), -1 | i32::MAX);
            let length = if terminal && self.header.unknown_68 == 5 {
                header.size
            } else {
                header
                    .size
                    .checked_sub(12)
                    .ok_or(FlverError::Invalid("GX size"))?
            };
            let data = slice(self.bytes, offset + 12, length.into())?;
            items.push(Gx { header, data });
            if terminal {
                break;
            }
            offset += 12 + u64::from(length);
        }
        Ok(items)
    }

    pub fn bounds(&self, mesh: &Mesh) -> Result<Option<Bounds>> {
        if mesh.bounds_offset == 0 {
            return Ok(None);
        }
        Ok(Some(read(slice(
            self.bytes,
            mesh.bounds_offset.into(),
            36,
        )?)?))
    }

    pub fn bone_indices(&self, mesh: &Mesh) -> Result<Vec<u32>> {
        Ok(table(
            self.bytes,
            mesh.bones_offset.into(),
            mesh.bone_count,
            4,
        )?)
    }

    pub fn face_sets(&self, mesh: &Mesh) -> Result<Vec<&FaceSet>> {
        table::<u32>(self.bytes, mesh.faces_offset.into(), mesh.face_count, 4)?
            .into_iter()
            .map(|i| {
                self.faces
                    .get(i as usize)
                    .ok_or(FlverError::Index("face set", i))
            })
            .collect()
    }

    /// Node table order is not guaranteed to be parent-first.
    pub fn world_matrices(&self) -> Result<Vec<Mat4>> {
        let mut world = vec![Mat4::IDENTITY; self.nodes.len()];
        let mut built = vec![false; self.nodes.len()];
        let mut chain = vec![];
        for start in 0..self.nodes.len() {
            let mut current = start;
            while !built[current] {
                if chain.len() == self.nodes.len() {
                    return Err(FlverError::Parent(start));
                }
                chain.push(current);
                let parent = self.nodes[current].parent;
                if parent == -1 {
                    break;
                }
                if parent as usize >= self.nodes.len() {
                    return Err(FlverError::Parent(current));
                }
                current = parent as usize;
            }
            for i in chain.drain(..).rev() {
                let node = &self.nodes[i];
                let parent = if node.parent < 0 {
                    Mat4::IDENTITY
                } else {
                    world[node.parent as usize]
                };
                world[i] = parent * node.local();
                built[i] = true;
            }
        }
        Ok(world)
    }
}
