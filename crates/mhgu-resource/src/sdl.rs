//! GU SDL v22. Node parents are indices for properties, layer IDs for objects.
//! Keep the whole key time word, including the interpolation bits.
use crate::binary::Fields;
use anyhow::{Result, bail, ensure};
use std::collections::BTreeMap;

#[derive(Clone, Debug)]
pub enum Values {
    Bytes(Vec<u8>),
    /// Resource keys include their four-byte class prefix before the path.
    Strings(Vec<Vec<u8>>),
}

#[derive(Clone, Debug)]
pub struct Node {
    pub name: String,
    pub kind: u8,
    pub ty: u8,
    pub parent: u32,
    pub class: u32,
    pub times: Vec<u32>,
    pub values: Values,
}

/// Storage size of one GU key. Strings and typed resources store table offsets.
pub fn key_stride(kind: u8) -> Result<usize> {
    Ok(match kind {
        1..=5 => 0,
        6 | 9 | 12..=15 => 4,
        8 => 16,
        11 => 1,
        16 => 64,
        _ => bail!("unsupported SDL v22 node {kind}"),
    })
}

impl Node {
    fn check_keys(&self) -> Result<()> {
        let stride = key_stride(self.kind)?;
        let count = self.times.len();
        ensure!(!self.name.contains('\0'), "invalid SDL name");
        let valid = match &self.values {
            Values::Bytes(b) if count == 0 => b.is_empty(),
            Values::Bytes(b) => {
                stride != 0 && !matches!(self.kind, 13 | 14) && b.len() == stride * count
            }
            Values::Strings(keys) => {
                let prefix = if self.kind == 13 { 4 } else { 0 };
                matches!(self.kind, 13 | 14)
                    && keys.len() == count
                    && keys.iter().all(|k| {
                        (self.kind == 13 && k.is_empty())
                            || k.get(prefix..).is_some_and(|s| !s.contains(&0))
                    })
            }
        };
        ensure!(valid, "invalid SDL keys for {}", self.name);
        Ok(())
    }
}

pub struct Scene {
    pub hash: u32,
    pub duration: u32,
    pub flags: u32,
    pub nodes: Vec<Node>,
}

#[derive(Clone, Copy, Debug)]
pub enum Value {
    Bool(bool),
    Uint(u32),
    Int(i32),
    Byte(u8),
    Enum(u32),
    Float(f32),
    Vector([f32; 4]),
    Object(u32),
}

impl Scene {
    pub fn push(&mut self, node: Node) -> u32 {
        let index = self.nodes.len() as u32;
        self.nodes.push(node);
        index
    }

    pub fn object(&mut self, name: &str, layer: u32, class: u32) -> u32 {
        self.push(Node {
            name: name.into(),
            kind: 2,
            ty: 0,
            parent: layer,
            class,
            times: vec![],
            values: Values::Bytes(vec![]),
        })
    }

    pub fn set(&mut self, parent: u32, name: &str, value: Value) {
        use Value::*;
        let (kind, ty, bytes) = match value {
            Bool(v) => (11, 3, vec![v as u8]),
            Uint(v) => (6, 6, v.to_le_bytes().to_vec()),
            Int(v) => (6, 5, v.to_le_bytes().to_vec()),
            Byte(v) => (6, 4, u32::from(v).to_le_bytes().to_vec()),
            Enum(v) => (6, 10, v.to_le_bytes().to_vec()),
            Float(v) => (9, 12, v.to_le_bytes().to_vec()),
            Vector(v) => (8, 20, v.into_iter().flat_map(f32::to_le_bytes).collect()),
            Object(v) => (12, 2, v.to_le_bytes().to_vec()),
        };
        self.push(Node {
            name: name.into(),
            kind,
            ty,
            parent,
            class: 0,
            times: vec![if matches!(value, Float(_) | Vector(_)) {
                0x0300_0000
            } else {
                0
            }],
            values: Values::Bytes(bytes),
        });
    }

    pub fn encode(&self) -> Result<Vec<u8>> {
        let mut out = b"SDL\0".to_vec();
        out.u16(22);
        out.u16(self.nodes.len().try_into()?);
        out.u32(self.hash);
        out.u32(self.duration);
        out.u32(self.flags);
        out.u32(0);
        out.resize(24 + self.nodes.len() * 32, 0);

        let mut strings = vec![];
        let mut offsets = BTreeMap::<&[u8], u32>::new();
        let mut intern = |bytes| {
            *offsets.entry(bytes).or_insert_with(|| {
                let offset = strings.len() as u32;
                strings.extend_from_slice(bytes);
                strings.push(0);
                offset
            })
        };
        for (i, node) in self.nodes.iter().enumerate() {
            let row = 24 + i * 32;
            node.check_keys()?;
            if node.kind >= 5 {
                ensure!(
                    (node.parent as usize) < i,
                    "invalid SDL parent for {}",
                    node.name
                );
            }
            let count = u16::try_from(node.times.len())?;
            out.patch(
                row,
                u32::from(node.kind) | (u32::from(node.ty) << 8) | (u32::from(count) << 16),
            );
            out.patch(row + 4, node.parent);
            out.patch(row + 8, intern(node.name.as_bytes()));
            out.patch(row + 12, node.class);
            if count == 0 {
                continue;
            }
            out.align(4);
            out.patch(row + 24, out.len().try_into()?);
            for &time in &node.times {
                out.u32(time);
            }
            out.align(16);
            out.patch(row + 28, out.len().try_into()?);
            match &node.values {
                Values::Bytes(bytes) => out.extend_from_slice(bytes),
                Values::Strings(keys) => {
                    for bytes in keys {
                        out.u32(if node.kind == 13 && bytes.is_empty() {
                            0
                        } else {
                            intern(bytes)
                        });
                    }
                }
            }
        }
        out.align(4);
        out.patch(20, out.len().try_into()?);
        out.extend(strings);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_key_widths_and_preserves_typed_string_prefixes() -> Result<()> {
        let mut scene = Scene {
            hash: 0,
            duration: 10,
            flags: 0,
            nodes: vec![],
        };
        let id = scene.object("owner", 16, 42);
        scene.set(id, "x", Value::Float(1.));
        scene.nodes[1].times.push(10);
        assert!(scene.encode().is_err());
        let node = &mut scene.nodes[1];
        node.kind = 13;
        node.ty = 128;
        node.values = Values::Strings(vec![b"\x00\x01\x00\x02path".to_vec(); 2]);
        let data = scene.encode()?;
        assert!(data.ends_with(b"\x00\x01\x00\x02path\0"));
        scene.nodes[1].values = Values::Strings(vec![b"bad".to_vec(); 2]);
        assert!(scene.encode().is_err());
        scene.nodes[1].values = Values::Strings(vec![b"typeab\0cd".to_vec(); 2]);
        assert!(scene.encode().is_err());
        Ok(())
    }
}
