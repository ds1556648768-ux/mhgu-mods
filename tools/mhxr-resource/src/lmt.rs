//! MHXR LMT v67 tracks with 64-bit offsets.
//! Author / Credit: knivesphere (Bilibili / B站ID: knivesphere)
use crate::read::{f32_le, u64_le};
use anyhow::{Context, Result, ensure};

#[derive(Clone, Copy)]
pub struct Quat(pub [f32; 4]);

impl Quat {
    pub const IDENTITY: Self = Self([0.0, 0.0, 0.0, 1.0]);

    pub fn norm(self) -> Self {
        let [x, y, z, w] = self.0;
        let len = (x * x + y * y + z * z + w * w).sqrt();
        if len > 1e-8 {
            Self([x / len, y / len, z / len, w / len])
        } else {
            Self::IDENTITY
        }
    }

    pub fn conj(self) -> Self {
        let [x, y, z, w] = self.0;
        Self([-x, -y, -z, w])
    }

    pub fn dot(self, o: Self) -> f32 {
        self.0[0] * o.0[0] + self.0[1] * o.0[1] + self.0[2] * o.0[2] + self.0[3] * o.0[3]
    }

    pub fn slerp(self, mut b: Self, t: f32) -> Self {
        let mut d = self.dot(b);
        if d < 0.0 {
            b = -b;
            d = -d;
        }
        if d > 0.9995 {
            return Self([
                self.0[0] + t * (b.0[0] - self.0[0]),
                self.0[1] + t * (b.0[1] - self.0[1]),
                self.0[2] + t * (b.0[2] - self.0[2]),
                self.0[3] + t * (b.0[3] - self.0[3]),
            ])
            .norm();
        }
        let theta = d.clamp(-1.0, 1.0).acos();
        let s = theta.sin();
        let w0 = ((1.0 - t) * theta).sin() / s;
        let w1 = (t * theta).sin() / s;
        Self([
            w0 * self.0[0] + w1 * b.0[0],
            w0 * self.0[1] + w1 * b.0[1],
            w0 * self.0[2] + w1 * b.0[2],
            w0 * self.0[3] + w1 * b.0[3],
        ])
        .norm()
    }
}

impl std::ops::Neg for Quat {
    type Output = Self;

    fn neg(self) -> Self {
        Self([-self.0[0], -self.0[1], -self.0[2], -self.0[3]])
    }
}

impl std::ops::Mul for Quat {
    type Output = Self;

    fn mul(self, b: Self) -> Self {
        let [ax, ay, az, aw] = self.0;
        let [bx, by, bz, bw] = b.0;
        Self([
            aw * bx + ax * bw + ay * bz - az * by,
            aw * by - ax * bz + ay * bw + az * bx,
            aw * bz + ax * by - ay * bx + az * bw,
            aw * bw - ax * bx - ay * by - az * bz,
        ])
    }
}

fn extremes(src: &[u8], offset: usize) -> Result<[f32; 8]> {
    let data = src.get(offset..).context("short LMT extremes")?;
    let mut values = [0.0; 8];
    for (i, value) in values.iter_mut().enumerate() {
        *value = f32_le(data, i * 4)?;
    }
    Ok(values)
}

/// Decode a 64-bit MHXR quaternion track (`bt = 2, 6, 7, 11, 12`) to per-frame samples `0..nf`
/// using the exact formulas verified against `libMHS.so` (`nMotion::calcMotionKeyForward`).
pub fn decode_quat_track_64(src: &[u8], st: usize, nf: usize) -> Result<Vec<Quat>> {
    let bt = *src.get(st).context("missing LMT track")?;
    let buf_sz = u64_le(src, st + 8)?;
    let buf_off = u64_le(src, st + 16)?;
    let ref_q = Quat([
        f32_le(src, st + 24)?,
        f32_le(src, st + 28)?,
        f32_le(src, st + 32)?,
        f32_le(src, st + 36)?,
    ])
    .norm();
    let ext_off = u64_le(src, st + 40)?;

    let count = nf.max(1);
    if buf_sz == 0 || buf_off == 0 || bt == 1 || bt == 2 {
        return Ok(vec![ref_q; count]);
    }

    let raw = src
        .get(buf_off..)
        .and_then(|data| data.get(..buf_sz))
        .context("short LMT keyframe buffer in decode")?;

    let mut keys: Vec<(u32, Quat)> = Vec::new();
    let mut t: u32 = 0;

    match bt {
        6 => {
            // 8B/key: (delta<<56) | (x<<42) | (y<<28) | (z<<14) | w (14-bit signed / 4095.75)
            let s14 = |v: u64| -> f32 {
                let u = (v & 0x3fff) as i32;
                let s = if (u & 0x2000) != 0 { u - 0x4000 } else { u };
                (s as f32) / 4095.75
            };
            for chunk in raw.as_chunks::<8>().0 {
                let w = u64::from_le_bytes(*chunk);
                let q = Quat([s14(w >> 42), s14(w >> 28), s14(w >> 14), s14(w)]).norm();
                keys.push((t, q));
                t += ((w >> 56) & 0xff) as u32;
            }
        }
        7 => {
            // MPARAM_POLAR3KEY_32: 4B/key, (raw7 - 8) / 112.0 * ext_scale + ext_off, normalized.
            // Shifts verified from libMHS.so 0x024c7ae0: x=21, y=14, z=7, w=0, delta=28.
            ensure!(ext_off != 0, "bt=7 missing extremes");
            let ext = extremes(src, ext_off)?;
            for chunk in raw.as_chunks::<4>().0 {
                let w = u32::from_le_bytes(*chunk);
                let fx = (((w >> 21) & 0x7f) as i32 - 8) as f32 / 112.0;
                let fy = (((w >> 14) & 0x7f) as i32 - 8) as f32 / 112.0;
                let fz = (((w >> 7) & 0x7f) as i32 - 8) as f32 / 112.0;
                let fw = ((w & 0x7f) as i32 - 8) as f32 / 112.0;
                let q = Quat([
                    ext[4] + ext[0] * fx,
                    ext[5] + ext[1] * fy,
                    ext[6] + ext[2] * fz,
                    ext[7] + ext[3] * fw,
                ])
                .norm();
                keys.push((t, q));
                t += (w >> 28) & 0xf;
            }
        }
        11..=13 => {
            // MPARAM_QUNIAXIAL_32 (libMHS.so 0x024c6fe4):
            // Preserves the two non-animated axes from ext[4..7], scales axis + w via (raw14 - 8) / 16368.0.
            ensure!(ext_off != 0, "bt={bt} missing extremes");
            let axis = usize::from(bt - 11);
            let ext = extremes(src, ext_off)?;
            for chunk in raw.as_chunks::<4>().0 {
                let w = u32::from_le_bytes(*chunk);
                let c0 = ((w & 0x3fff) as i32 - 8) as f32 / 16368.0;
                let cw = (((w >> 14) & 0x3fff) as i32 - 8) as f32 / 16368.0;
                let mut q = [ext[4], ext[5], ext[6], ext[7]];
                q[axis] = ext[4 + axis] + ext[axis] * c0;
                q[3] = ext[7] + ext[3] * cw;
                keys.push((t, Quat(q).norm()));
                t += (w >> 28) & 0xf;
            }
        }
        other => anyhow::bail!("unsupported quaternion bufType {other} during LMT conversion"),
    }

    if keys.is_empty() {
        return Ok(vec![ref_q; count]);
    }

    // Sample at every integer frame 0..count via SLERP
    let mut out = Vec::with_capacity(count);
    let mut ki = 0usize;
    for f in 0..count as u32 {
        while ki + 1 < keys.len() && keys[ki + 1].0 <= f {
            ki += 1;
        }
        let (t0, q0) = keys[ki];
        if ki + 1 >= keys.len() || f <= t0 {
            out.push(q0);
        } else {
            let (t1, q1) = keys[ki + 1];
            let alpha = if t1 > t0 {
                (f - t0) as f32 / (t1 - t0) as f32
            } else {
                0.0
            };
            out.push(q0.slerp(q1, alpha));
        }
    }
    Ok(out)
}

/// Decode a 64-bit MHXR position/root track (`bt = 1, 4, 5`) to per-frame samples `0..nf`
/// using the exact `-8` margin formulas verified from `libMHS.so` (`MPARAM_LINEARKEY_16` / `_8`).
pub fn decode_vec3_track_64(src: &[u8], st: usize, nf: usize) -> Result<Vec<[f32; 3]>> {
    let bt = *src.get(st).context("missing LMT track")?;
    let buf_sz = u64_le(src, st + 8)?;
    let buf_off = u64_le(src, st + 16)?;
    let ref_v = [
        f32_le(src, st + 24)?,
        f32_le(src, st + 28)?,
        f32_le(src, st + 32)?,
    ];
    let ext_off = u64_le(src, st + 40)?;

    let count = nf.max(1);
    if buf_sz == 0 || buf_off == 0 || bt == 1 {
        return Ok(vec![ref_v; count]);
    }
    ensure!(ext_off != 0, "bt={bt} vec3 track missing extremes");
    let ext = extremes(src, ext_off)?;

    let raw = src
        .get(buf_off..)
        .and_then(|data| data.get(..buf_sz))
        .context("short LMT vec3 keyframe buffer")?;
    let mut keys: Vec<(u32, [f32; 3])> = Vec::new();
    let mut t: u32 = 0;

    match bt {
        4 => {
            // MPARAM_LINEARKEY_16 (libMHS.so 0x024c768c): (raw16 - 8) / 65520.0
            for chunk in raw.as_chunks::<8>().0 {
                let x = (u16::from_le_bytes([chunk[0], chunk[1]]) as i32 - 8) as f32 / 65520.0;
                let y = (u16::from_le_bytes([chunk[2], chunk[3]]) as i32 - 8) as f32 / 65520.0;
                let z = (u16::from_le_bytes([chunk[4], chunk[5]]) as i32 - 8) as f32 / 65520.0;
                let dt = u16::from_le_bytes([chunk[6], chunk[7]]) as u32;
                keys.push((
                    t,
                    [
                        ext[4] + ext[0] * x,
                        ext[5] + ext[1] * y,
                        ext[6] + ext[2] * z,
                    ],
                ));
                t += dt;
            }
        }
        5 => {
            // MPARAM_LINEARKEY_8 (libMHS.so 0x024c7828): (raw8 - 8) / 240.0
            for chunk in raw.as_chunks::<4>().0 {
                let x = (chunk[0] as i32 - 8) as f32 / 240.0;
                let y = (chunk[1] as i32 - 8) as f32 / 240.0;
                let z = (chunk[2] as i32 - 8) as f32 / 240.0;
                let dt = chunk[3] as u32;
                keys.push((
                    t,
                    [
                        ext[4] + ext[0] * x,
                        ext[5] + ext[1] * y,
                        ext[6] + ext[2] * z,
                    ],
                ));
                t += dt;
            }
        }
        other => anyhow::bail!("unsupported vec3 bufType {other} during LMT conversion"),
    }

    if keys.is_empty() {
        return Ok(vec![ref_v; count]);
    }

    let mut out = Vec::with_capacity(count);
    let mut ki = 0usize;
    for f in 0..count as u32 {
        while ki + 1 < keys.len() && keys[ki + 1].0 <= f {
            ki += 1;
        }
        let (t0, v0) = keys[ki];
        if ki + 1 >= keys.len() || f <= t0 {
            out.push(v0);
        } else {
            let (t1, v1) = keys[ki + 1];
            let alpha = if t1 > t0 {
                (f - t0) as f32 / (t1 - t0) as f32
            } else {
                0.0
            };
            out.push([
                v0[0] + (v1[0] - v0[0]) * alpha,
                v0[1] + (v1[1] - v0[1]) * alpha,
                v0[2] + (v1[2] - v0[2]) * alpha,
            ]);
        }
    }
    Ok(out)
}

/// Ensure consecutive quaternions stay in the same hemisphere so SLERP never flips 360°.
pub fn enforce_continuity(samples: &mut [Quat]) {
    for i in 1..samples.len() {
        if samples[i - 1].dot(samples[i]) < 0.0 {
            samples[i] = -samples[i];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constant_tracks_use_their_reference_pose() -> Result<()> {
        let mut track = [0u8; 48];
        track[0] = 1;
        track[28..32].copy_from_slice(&2.0f32.to_le_bytes());
        assert_eq!(decode_vec3_track_64(&track, 0, 3)?, [[0., 2., 0.]; 3]);
        track[0] = 2;
        let samples = decode_quat_track_64(&track, 0, 2)?;
        assert_eq!(samples.len(), 2);
        assert!(samples.iter().all(|q| q.0 == [0., 1., 0., 0.]));
        Ok(())
    }

    #[test]
    fn truncated_records_return_errors() {
        for n in 0..48 {
            let data = vec![0; n];
            assert!(decode_vec3_track_64(&data, 0, 1).is_err());
            assert!(decode_quat_track_64(&data, 0, 1).is_err());
        }
    }
}
