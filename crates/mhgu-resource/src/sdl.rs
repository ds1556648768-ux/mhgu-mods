//! Single-key SDL v22 stage schedules. Scene animations use their own time tracks.
use crate::binary::Fields;
use anyhow::{Result, ensure};

#[derive(Clone, Copy, Debug)]
pub enum Value {
    Bool(bool),
    Uint(u32),
    Int(i32),
    Enum(u32),
    Float(f32),
    Vector([f32; 4]),
    Color([f32; 4]),
    Object(u32),
}

pub struct StaticScene {
    rows: Vec<u8>,
    payload: Vec<u8>,
    strings: Vec<u8>,
}

impl Default for StaticScene {
    fn default() -> Self {
        let mut s = StaticScene {
            rows: vec![],
            payload: vec![],
            strings: vec![],
        };
        s.node("Root", 1, 0, 0, 0, 0);
        s
    }
}

impl StaticScene {
    fn node(&mut self, name: &str, kind: u8, ty: u8, parent: u32, class: u32, keys: u16) -> u32 {
        let index = (self.rows.len() / 32) as u32;
        self.rows.extend([kind, ty]);
        self.rows.u16(keys);
        self.rows.u32(parent);
        self.rows.u32(self.strings.len() as u32);
        self.rows.u32(class);
        self.rows.extend([0; 16]);
        self.strings.extend(name.bytes());
        self.strings.push(0);
        index
    }

    pub fn new() -> Self {
        Self::default()
    }

    pub fn object(&mut self, name: &str, layer: u32, class: u32) -> u32 {
        self.node(name, 2, 0, layer, class, 0)
    }

    pub fn element(&mut self, parent: u32, name: &str, index: u32) -> u32 {
        self.node(name, 5, 1, parent, index, 0)
    }

    pub fn set(&mut self, parent: u32, name: &str, value: Value) {
        use Value::*;
        let (kind, ty) = match value {
            Bool(_) => (11, 3),
            Uint(_) => (6, 6),
            Int(_) => (6, 5),
            Enum(_) => (6, 4),
            Float(_) => (9, 12),
            Vector(_) => (8, 20),
            Color(_) => (8, 15),
            Object(_) => (12, 2),
        };
        let row = self.node(name, kind, ty, parent, 0, 1) as usize * 32;
        // Header (24) + rows (32 each) puts payload byte zero at 8 mod 16.
        self.payload.align(4);
        self.rows.patch(row + 24, self.payload.len() as u32);
        let continuous = matches!(value, Float(_) | Vector(_) | Color(_));
        self.payload.u32(if continuous { 0x0300_0000 } else { 0 });
        self.payload
            .resize((self.payload.len() + 8).next_multiple_of(16) - 8, 0);
        self.rows.patch(row + 28, self.payload.len() as u32);
        match value {
            Bool(v) => self.payload.push(v as u8),
            Int(v) => self.payload.u32(v as u32),
            Uint(v) | Enum(v) | Object(v) => self.payload.u32(v),
            Float(v) => self.payload.floats([v]),
            Vector(v) | Color(v) => self.payload.floats(v),
        }
    }

    pub fn encode(mut self) -> Result<Vec<u8>> {
        let count = self.rows.len() / 32;
        let base = 24 + self.rows.len();
        self.payload.align(4);
        let mut out = b"SDL\0".to_vec();
        out.u16(22);
        out.u16(count.try_into()?);
        out.u32(0xe231_6427);
        out.u32(1);
        out.u32(0);
        out.u32((base + self.payload.len()).try_into()?);
        for (i, row) in self.rows.chunks_exact_mut(32).enumerate() {
            if row[0] >= 5 {
                let parent = u32::from_le_bytes(row[4..8].try_into()?) as usize;
                ensure!(parent < i, "invalid SDL property parent");
            }
            if row[2] != 0 {
                for p in [24, 28] {
                    let at = u32::from_le_bytes(row[p..p + 4].try_into()?);
                    row[p..p + 4].copy_from_slice(&(at + base as u32).to_le_bytes());
                }
            }
            out.extend_from_slice(row);
        }
        out.extend(self.payload);
        out.extend(self.strings);
        Ok(out)
    }
}
