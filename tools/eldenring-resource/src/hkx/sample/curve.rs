//! Decode once, then evaluate the active control polygon without allocating per sample.
use super::{Channel, CurveError, InvalidComponent};
use crate::hkx::spline::{Axis, Knots, Quaternions, Rotation, Scalars, Vector};
use glam::{DVec4, Vec4};
use std::f32::consts::{FRAC_1_SQRT_2, FRAC_PI_2};

type Result<T> = std::result::Result<T, CurveError>;

#[derive(Debug)]
pub(super) enum Curve {
    Constant(Vec4),
    Spline { knots: Knots, points: Vec<Vec4> },
}

impl Curve {
    fn new(knots: Knots, points: Vec<Vec4>, last: u32) -> Result<Self> {
        let degree = usize::from(knots.degree);
        let n = points.len();
        if degree > 3 || n <= degree || n != knots.point_count() {
            return Err(CurveError::Degree {
                degree: knots.degree,
                points: n,
            });
        }
        if knots.values.len() != n + degree + 1
            || !knots.values.is_sorted()
            || knots.values[degree] != 0
            || u32::from(knots.values[n]) < last
        {
            return Err(CurveError::Knots);
        }
        Ok(Self::Spline { knots, points })
    }

    /// De Boor's algorithm on a nonuniform knot vector. A repeated interior knot
    /// belongs to the span on its right. The final frame uses the last span.
    pub(super) fn at(&self, frame: f32) -> Vec4 {
        let (knots, points) = match self {
            Self::Constant(v) => return *v,
            Self::Spline { knots, points } => (knots, points),
        };
        let degree = usize::from(knots.degree);
        let u = &knots.values;
        let span = u[..points.len()].partition_point(|&k| f32::from(k) <= frame) - 1;
        let start = span - degree;
        let mut work = [DVec4::ZERO; 4];
        for (w, point) in work.iter_mut().zip(&points[start..=span]) {
            *w = point.as_dvec4();
        }
        for level in 1..=degree {
            for j in (level..=degree).rev() {
                let i = start + j;
                let left = f64::from(u[i]);
                let right = f64::from(u[i + degree + 1 - level]);
                let alpha = if left == right {
                    0.0
                } else {
                    (f64::from(frame) - left) / (right - left)
                };
                work[j] = work[j - 1].lerp(work[j], alpha);
            }
        }
        work[degree].as_vec4()
    }

    pub(super) fn vector(
        vector: Vector<'_>,
        last: u32,
        channel: Channel,
        block: usize,
        track: usize,
        invalid: &mut Vec<InvalidComponent>,
    ) -> Result<Self> {
        let mut base = if channel == Channel::Scale {
            Vec4::ONE
        } else {
            Vec4::ZERO
        };
        // Preserve the interleaving order even for an invalid range. The next axis
        // still starts at its original column in the packed point array.
        let mut columns = [None; 3];
        let mut width = 0;
        for (axis, value) in vector.axes.into_iter().enumerate() {
            let valid = match value {
                Axis::Default => true,
                Axis::Static(x) if x.is_finite() => {
                    base[axis] = x;
                    true
                }
                Axis::Static(_) => false,
                Axis::Spline { min, max } => {
                    let col = width;
                    width += 1;
                    if min.is_finite() && max.is_finite() {
                        columns[axis] = Some((col, min, max));
                        true
                    } else {
                        false
                    }
                }
            };
            if !valid {
                invalid.push(InvalidComponent {
                    block,
                    track,
                    channel,
                    axis,
                });
            }
        }
        let Some(knots) = vector.knots else {
            if width != 0 {
                return Err(CurveError::Knots);
            }
            return Ok(Self::Constant(base));
        };
        let n = knots.point_count();
        let len = match &vector.points {
            Scalars::Bits8(values) => values.len(),
            Scalars::Bits16(values) => values.len(),
        };
        if width == 0 || len != width * n {
            return Err(CurveError::PointCount);
        }
        let mut points = vec![base; n];
        for (axis, column) in columns.into_iter().enumerate() {
            let Some((col, min, max)) = column else {
                continue;
            };
            for (i, p) in points.iter_mut().enumerate() {
                let j = i * width + col;
                let weight = match &vector.points {
                    Scalars::Bits8(v) => f64::from(v[j]) / 255.0,
                    Scalars::Bits16(v) => f64::from(v[j]) / 65535.0,
                };
                // Interpolate in f64 so opposite finite f32 bounds cannot overflow.
                p[axis] = (f64::from(min) * (1.0 - weight) + f64::from(max) * weight) as f32;
                if !p[axis].is_finite() {
                    return Err(CurveError::InvalidPoint(i));
                }
            }
        }
        Self::new(knots, points, last)
    }

    pub(super) fn rotation(rotation: Rotation<'_>, last: u32) -> Result<Self> {
        let packed = rotation.points;
        let Some(knots) = rotation.knots else {
            return Ok(Self::Constant(unpack(&packed, 0)?.unwrap_or(Vec4::W)));
        };
        let points = (0..knots.point_count())
            .map(|i| unpack(&packed, i)?.ok_or(CurveError::PointCount))
            .collect::<Result<Vec<_>>>()?;
        // Quaternion signs are part of the fitted polynomial. Normalize the result,
        // not the individual controls, and do not flip signs or apply slerp here.
        Self::new(knots, points, last)
    }
}

/// Store the three remaining components in XYZW order, then recover the signed fourth.
fn smallest_three(codes: [u16; 3], mid: u16, omitted: usize, negative: bool) -> Vec4 {
    let step = FRAC_1_SQRT_2 / f32::from(mid);
    let mut q = Vec4::ZERO;
    for (i, x) in codes.into_iter().enumerate() {
        q[i + usize::from(i >= omitted)] = (f32::from(x) - f32::from(mid)) * step;
    }
    let magnitude = (1.0 - q.length_squared()).max(0.0).sqrt();
    q[omitted] = if negative { -magnitude } else { magnitude };
    q
}

fn polar32(bits: u32) -> Vec4 {
    let radius = ((bits >> 18) & 0x3ff) as f32 / 1023.0;
    let w = 1.0 - radius * radius;
    let r = (1.0 - w * w).max(0.0).sqrt();
    let index = bits & 0x3ffff;
    let ring = index.isqrt();
    let polar = FRAC_PI_2 * ring as f32 / 511.0;
    let azimuth = if ring == 0 {
        0.0
    } else {
        FRAC_PI_2 * (index - ring * ring) as f32 / (2 * ring) as f32
    };
    let (s, c) = polar.sin_cos();
    let (y, x) = azimuth.sin_cos();
    let mut q = Vec4::new(r * s * x, r * s * y, r * c, w);
    for i in 0..4 {
        if bits & (1 << (28 + i)) != 0 {
            q[i] = -q[i];
        }
    }
    q
}

fn unpack(points: &Quaternions<'_>, i: usize) -> Result<Option<Vec4>> {
    let q = match points {
        Quaternions::Polar32(v) => v.get(i).copied().map(polar32),
        Quaternions::ThreeComp40(v) => v.get(i).map(|&[a, b, c, d, e]| {
            let bits = u64::from_le_bytes([a, b, c, d, e, 0, 0, 0]);
            let codes = std::array::from_fn(|n| ((bits >> (12 * n)) & 0xfff) as u16);
            smallest_three(codes, 2047, usize::from((e >> 4) & 3), e & 0x40 != 0)
        }),
        Quaternions::ThreeComp48(v) => v.get(i).map(|&words| {
            let omitted = (words[0] >> 15) | ((words[1] >> 15) << 1);
            smallest_three(
                words.map(|x| x & 0x7fff),
                16383,
                usize::from(omitted),
                words[2] & 0x8000 != 0,
            )
        }),
        Quaternions::ThreeComp24(v) => v.get(i).map(|&bytes| {
            let omitted = (bytes[0] >> 7) | ((bytes[1] >> 7) << 1);
            smallest_three(
                bytes.map(|x| u16::from(x & 0x7f)),
                63,
                usize::from(omitted),
                bytes[2] & 0x80 != 0,
            )
        }),
        Quaternions::Straight16(v) => v.get(i).map(|&bits| {
            let values = std::array::from_fn(|n| f32::from((bits >> (n * 4)) & 15) - 7.0);
            Vec4::from_array(values).normalize_or_zero()
        }),
        Quaternions::Uncompressed(v) => v.get(i).copied().map(Vec4::from_array),
    };
    if q.is_some_and(|p| !p.is_finite() || !p.length_squared().is_normal()) {
        return Err(CurveError::InvalidPoint(i));
    }
    Ok(q)
}
