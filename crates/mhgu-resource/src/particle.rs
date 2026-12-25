//! PEL v15 and EFL 0x20120306 single-generator model particles.
use crate::binary::Fields;
use binrw::{BinRead, BinWrite};
use glam::Vec3;
use std::io::Cursor;

pub const EFL: u32 = 0x6d5ae854;
pub const PEL: u32 = 0x5a525c16;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Read(#[from] binrw::Error),
    #[error("invalid GU particle {0}")]
    Invalid(&'static str),
}
type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, BinRead, BinWrite)]
#[brw(little, magic = b"EFL\0\x06\x03\x12\x20")]
pub struct Header {
    pub payload_size: u32,
    pub fps: f32,
    pub generators: u16,
    pub joints: u16,
    pub flags: u32,
    pub unknown_18: [u32; 6],
}

#[derive(Debug, BinRead, BinWrite)]
#[brw(little)]
pub struct Entry {
    pub name_size: u8,
    #[br(count=name_size)]
    pub name: Vec<u8>,
    pub script_size: u8,
    #[br(count=script_size)]
    pub script: Vec<u8>,
    pub body: [u8; 160],
}

#[derive(Debug, Clone, Copy)]
pub struct Key {
    pub frame: u32,
    pub position: [f32; 3],
    pub rotation: [f32; 3],
    pub scale: [f32; 3],
    pub color: [u8; 4],
    pub uv: [f32; 2],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Blend {
    Add = 0,
    Alpha = 1,
    ReverseSubtract = 6,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Orientation {
    #[default]
    Camera,
    World,
}

pub struct Template {
    proof: [u8; 160],
    common: [u8; 192],
    flags: u32,
    joint: [u8; 112],
}

fn at<const N: usize>(b: &[u8], i: usize) -> Result<[u8; N]> {
    b.get(i..i + N)
        .and_then(|s| s.try_into().ok())
        .ok_or(Error::Invalid("block offset"))
}
fn word(b: &[u8], i: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(at(b, i)?))
}
fn put(b: &mut [u8], i: usize, v: u32) {
    b[i..i + 4].copy_from_slice(&v.to_le_bytes())
}
fn short(b: &mut [u8], i: usize, v: u16) {
    b[i..i + 2].copy_from_slice(&v.to_le_bytes())
}

fn block(payload: &mut Vec<u8>, slot: usize, kind: u8, bytes: &[u8]) {
    payload.align(16);
    payload.patch(slot, ((payload.len() as u32) << 8) | u32::from(kind));
    payload.extend(bytes);
}

fn vector(data: &mut Vec<u8>, slot: usize, keys: &[Key], mut get: impl FnMut(&Key) -> [f32; 3]) {
    let offset = data.len() as u16;
    short(data, slot, offset);
    data.u32(keys.len() as u32);
    for k in keys {
        data.u32(k.frame);
        for v in get(k) {
            data.floats([v, 0.])
        }
    }
}

fn proof(pel: &[u8], name: &str, mask: u32) -> Result<[u8; 160]> {
    if !pel.starts_with(b"PEL\0\x0f\0\0\0") {
        return Err(Error::Invalid("list version"));
    }
    let mut r = Cursor::new(&pel[8..]);
    for _ in 0..3 {
        for _ in 0..u32::read_le(&mut r)? {
            let e = Entry::read(&mut r)?;
            if e.name == name.as_bytes() && e.body[61] == 0 && word(&e.body, 72)? == mask {
                return Ok(e.body);
            }
        }
    }
    Err(Error::Invalid("PEL generator mask"))
}

impl Template {
    /// Retain the native emitter and joint defaults, including all unknown flags.
    pub fn read(pel: &[u8], name: &str, efl: &[u8]) -> Result<Self> {
        let h = Header::read(&mut Cursor::new(efl))?;
        let b = &efl[48..];
        let def = word(b, 4)?;
        if def & 255 != 5 || h.generators == 0 {
            return Err(Error::Invalid("model emitter"));
        }
        let common: [u8; 192] = at(b, (word(b, 0)? >> 8) as usize)?;
        let joint = at(b, word(b, usize::from(h.generators) * 16)? as usize)?;
        let flags = word(b, (def >> 8) as usize)? & 0xffffff;
        let mut proof = proof(pel, name, word(&common, 0)?)?;
        proof[..32].fill(0);
        for i in 0..3 {
            put(&mut proof, 32 + i * 4, 1f32.to_bits())
        }
        proof[54] = 0;
        proof[56] = 2;
        proof[58] = 0;
        Ok(Self {
            proof,
            common,
            flags,
            joint,
        })
    }

    pub fn list(&self, paths: &[String]) -> Result<Vec<u8>> {
        let mut out = b"PEL\0".to_vec();
        out.u32(15);
        out.u32(0);
        out.u32(paths.len() as u32);
        for (i, path) in paths.iter().enumerate() {
            if path.len() >= 64 || i > u16::MAX as usize {
                return Err(Error::Invalid("selector"));
            }
            out.push(path.len() as u8);
            out.extend(path.bytes());
            out.push(0);
            let mut proof = self.proof;
            short(&mut proof, 48, i as u16);
            out.extend(proof);
        }
        out.u32(0);
        Ok(out)
    }

    /// Camera-facing mesh with particle-local curves. Frames are 60 Hz ticks.
    pub fn emit(
        &self,
        mesh: &str,
        blend: Blend,
        count: u16,
        delay: u32,
        keys: &[Key],
    ) -> Result<Vec<u8>> {
        self.emit_oriented(mesh, blend, Orientation::Camera, count, delay, keys)
    }

    /// Model particle with explicit camera-facing or world-oriented basis.
    /// Frames are 60 Hz ticks.
    pub fn emit_oriented(
        &self,
        mesh: &str,
        blend: Blend,
        orientation: Orientation,
        count: u16,
        delay: u32,
        keys: &[Key],
    ) -> Result<Vec<u8>> {
        if mesh.len() >= 64
            || count == 0
            || !(2..=255).contains(&keys.len())
            || keys[0].frame != 0
            || keys.windows(2).any(|k| k[1].frame <= k[0].frame)
        {
            return Err(Error::Invalid("mesh, count or key range"));
        }
        let mut data = vec![0; 20];
        let mut common = self.common;
        put(&mut common, 8, word(&self.common, 8)? | 4);
        short(&mut common, 12, count);
        for (i, value) in [u32::from(count), 1, 1, 0].into_iter().enumerate() {
            put(&mut common, 72 + i * 4, value)
        }
        common[96..121].fill(0);
        block(&mut data, 0, 0, &common);

        let mut model = vec![0; 320];
        model.patch(0, self.flags | ((blend as u32) << 24));
        for i in [28, 32, 40] {
            model.patch(i, 1f32.to_bits())
        }
        model[80..80 + mesh.len()].copy_from_slice(mesh.as_bytes());
        model.patch(
            256,
            match orientation {
                Orientation::Camera => 0x160,
                Orientation::World => 0x060,
            },
        );
        vector(&mut model, 304, keys, |k| k.rotation);
        vector(&mut model, 306, keys, |k| k.scale);
        let color = model.len() as u16;
        short(&mut model, 66, color);
        model.u32(keys.len() as u32 | 0x200);
        for k in keys {
            model.u32(k.frame);
            model.extend(k.color);
            model.extend(k.color);
        }
        if keys.iter().any(|k| k.uv != [0.; 2]) {
            let mut uv = [0; 64];
            put(&mut uv, 32, 1f32.to_bits());
            for axis in 0..2 {
                put(&mut uv, 48 + axis * 4, model.len() as u32);
                model.u32(0x18000000 | keys.len() as u32);
                for k in keys {
                    model.u32(k.frame);
                    model.floats([k.uv[axis], 0.]);
                }
            }
            model.align(16);
            let base = model.len() as u16;
            short(&mut model, 308, base);
            model.extend(uv);
        }
        block(&mut data, 4, 5, &model);
        let mut life = [0; 16];
        put(&mut life, 4, keys.last().unwrap().frame);
        block(&mut data, 8, 0x12, &life);

        let mut movement = vec![0; 128];
        movement.patch(0, 4);
        let moving = keys.iter().any(|k| k.position != keys[0].position);
        if moving {
            // The native travel block advances along a rotated X axis.
            let mut speeds = Vec::with_capacity(keys.len());
            let mut direction = [0.; 3];
            vector(&mut movement, 56, keys, |k| {
                let i = speeds.len();
                let delta = keys.get(i + 1).map_or(Vec3::ZERO, |n| {
                    (Vec3::from(n.position) - Vec3::from(k.position)) / (n.frame - k.frame) as f32
                });
                let speed = delta.length();
                speeds.push(speed);
                if speed > 0. {
                    direction = [
                        0.,
                        (-delta.z / speed).clamp(-1., 1.).asin(),
                        delta.y.atan2(delta.x),
                    ];
                }
                direction
            });
            let offset = movement.len() as u16;
            short(&mut movement, 58, offset);
            movement.u32(keys.len() as u32);
            for (k, speed) in keys.iter().zip(speeds) {
                movement.u32(k.frame);
                movement.floats([speed, 0.]);
            }
        }
        block(&mut data, 12, u8::from(moving), &movement);
        let mut joint = self.joint;
        let mode = match orientation {
            Orientation::Camera => 0x2000,
            Orientation::World => 0x0000,
        };
        put(&mut joint, 0, (word(&self.joint, 0)? & !0xf000) | mode);
        for (i, x) in keys[0].position.into_iter().enumerate() {
            put(&mut joint, 32 + 4 * i, x.to_bits())
        }
        put(&mut joint, 100, delay);
        data.align(16);
        data.patch(16, data.len() as u32);
        data.extend(joint);

        let mut out = Cursor::new(Vec::new());
        Header {
            payload_size: data.len() as u32,
            fps: 60.,
            generators: 1,
            joints: 1,
            flags: 0x100,
            unknown_18: [0; 6],
        }
        .write(&mut out)?;
        let mut out = out.into_inner();
        out.extend(data);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn camera_particle_keeps_template_flags_and_bakes_velocity_and_uv_steps() -> Result<()> {
        let mut template = Template {
            proof: [0; 160],
            common: [0; 192],
            flags: 0xabcd,
            joint: [0; 112],
        };
        put(&mut template.joint, 0, 0x005c_3123);
        put(&mut template.common, 0, 0x0000_0004);
        put(&mut template.proof, 72, 4);
        let first = Key {
            frame: 0,
            position: [1., 2., 3.],
            rotation: [0.; 3],
            scale: [2.; 3],
            color: [255; 4],
            uv: [0.; 2],
        };
        let last = Key {
            frame: 2,
            position: [7., 10., 3.],
            color: [192, 64, 128, 0],
            uv: [0.5, 0.],
            ..first
        };
        let bytes = template.emit("mesh", Blend::Alpha, 3, 9, &[first, last])?;
        let list = template.list(&["layer".to_owned()])?;
        let restored = Template::read(&list, "layer", &bytes)?;
        assert_eq!(restored.flags, 0xabcd);
        assert_eq!(word(&restored.joint, 0)?, 0x005c_2123);
        assert_eq!(word(&restored.joint, 100)?, 9);
        assert_eq!(word(&restored.common, 72)?, 3);
        let data = &bytes[48..];
        let model = &data[(word(data, 4)? >> 8) as usize..];
        assert_eq!(word(model, 0)?, 0x0100_abcd);
        let uv = u16::from_le_bytes(at(model, 308)?) as usize;
        let curve = word(model, uv + 48)? as usize;
        assert_eq!(word(model, curve)?, 0x1800_0002);
        assert_eq!(word(model, curve + 20)?, 0.5f32.to_bits());
        let travel = word(data, 12)?;
        assert_eq!(travel & 255, 1);
        let travel = &data[(travel >> 8) as usize..];
        let speed = u16::from_le_bytes(at(travel, 58)?) as usize;
        assert_eq!(f32::from_bits(word(travel, speed + 8)?), 5.);
        assert_eq!(word(travel, speed + 20)?, 0);

        let world = template.emit_oriented("mesh", Blend::Add, Orientation::World, 1, 0, &[first, last])?;
        let wdata = &world[48..];
        let wmodel = &wdata[(word(wdata, 4)? >> 8) as usize..];
        let wjoint = &wdata[word(wdata, 16)? as usize..];
        assert_eq!(word(wmodel, 256)?, 0x060);
        assert_eq!(word(wjoint, 0)? & 0xf000, 0);
        Ok(())
    }
}
