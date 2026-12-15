//! Frontier's model-particle vertex lighting (81010F58, 81011C08, 81012112).

type Vec3 = [f32; 3];

fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross([x, y, z]: Vec3, [a, b, c]: Vec3) -> Vec3 {
    [y * c - z * b, z * a - x * c, x * b - y * a]
}

#[derive(Clone, Copy, Default)]
struct Light {
    direction: Vec3,
    rgb: Vec3,
}

#[derive(Default)]
pub(super) struct Lighting {
    ambient: Vec3,
    lights: [Light; 3],
    count: usize,
}

impl Lighting {
    pub(super) fn new(ambient: Vec3, weight: Vec3) -> Self {
        Self {
            ambient: core::array::from_fn(|i| ambient[i] * weight[i]),
            ..Self::default()
        }
    }

    pub(super) fn count(&self) -> usize {
        self.count
    }

    pub(super) fn add(&mut self, matrix: &[[f32; 4]; 4], direction: Vec3, rgb: Vec3, weight: Vec3) {
        // 81010F58 normalizes the inverse-transformed light vector. GU's
        // fLightDir already points towards the source (923650). Preserve the
        // determinant's sign for mirrored particles and omit translation.
        let xyz = |[x, y, z, _]: [f32; 4]| [x, y, z];
        let [x, y, z, _] = matrix.map(xyz);
        let cofactor = [cross(y, z), cross(z, x), cross(x, y)];
        let det = dot(x, cofactor[0]);
        let local = cofactor.map(|row| dot(row, direction));
        let length = libm::sqrtf(dot(local, local));
        if !length.is_finite() || length == 0. || !det.is_finite() || det == 0. {
            return;
        }
        let inv = if det < 0. { -1. } else { 1. } / length;
        self.lights[self.count] = Light {
            direction: local.map(|v| v * inv),
            rgb: core::array::from_fn(|i| rgb[i] * weight[i]),
        };
        self.count += 1;
    }

    pub(super) fn shade(&self, normal: u32, mut rgba: [u8; 4]) -> [u8; 4] {
        // IANonSkinBC stores a biased 10:10:10 normal and a nonlinear UNORM8
        // colour. Fold decode, lighting and re-encode into one division per
        // channel. An identity multiplier reproduces every original byte.
        let n = [0, 10, 20].map(|shift| ((normal >> shift) & 1023) as f32 * (1. / 511.5) - 1.);
        let mut gain = self.ambient;
        for light in &self.lights[..self.count] {
            let intensity = dot(n, light.direction).clamp(0., 1.);
            for (v, color) in gain.iter_mut().zip(light.rgb) {
                *v += intensity * color;
            }
        }
        const SCALE: f32 = 255. * 1.001;
        for (byte, k) in rgba.iter_mut().zip(gain) {
            let src = f32::from(*byte);
            let lit = src * k;
            // The encoded value is below SCALE + 0.5 < 256. Convert via
            // u32 to avoid an extra pair of SIMD clamps in the ARM loop.
            *byte = if lit > 0. {
                (SCALE * lit / (SCALE - src + lit) + 0.5) as u32 as u8
            } else {
                0
            };
        }
        rgba
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const IDENTITY: [[f32; 4]; 4] = [
        [1., 0., 0., 0.],
        [0., 1., 0., 0.],
        [0., 0., 1., 0.],
        [0., 0., 0., 1.],
    ];
    const X: u32 = 1023 | (512 << 10) | (512 << 20);
    const WHITE: [u8; 4] = [128, 128, 128, 183];

    #[test]
    fn ambient_does_not_reencode_alpha_or_apply_the_material_twice() {
        let identity = Lighting::new([1.; 3], [1.; 3]);
        for c in 0..=255 {
            assert_eq!(identity.shade(X, [c; 4]), [c; 4]);
        }
        let dim = Lighting::new([0.5; 3], [1., 0.5, 0.]);
        assert_eq!(dim.shade(X, WHITE), [85, 51, 0, 183]);
    }

    #[test]
    fn directional_lights_use_local_normals_and_keep_hdr_and_opacity() {
        let mut scene = Lighting::new([0.; 3], [1.; 3]);
        scene.add(&IDENTITY, [1., 0., 0.], [1., 0., 0.], [1.; 3]);
        assert_eq!(scene.shade(X, WHITE), [128, 0, 0, 183]);
        scene.add(&IDENTITY, [-1., 0., 0.], [0., 1., 0.], [1.; 3]);
        scene.add(&IDENTITY, [2., 0., 0.], [1., 0., 1.], [1., 1., 0.5]);
        assert_eq!(scene.count(), 3);
        assert_eq!(scene.shade(X, WHITE), [171, 0, 85, 183]);
        assert_eq!(scene.shade(X ^ 1023, WHITE), [0, 128, 0, 183]);
    }

    #[test]
    fn inverse_transform_includes_mirror_and_nonuniform_scale() {
        let mut m = IDENTITY;
        m[0] = [0., -2., 0., 0.];
        m[1] = [-1., 0., 0., 0.];
        m[3] = [900., 700., 300., 1.];
        let mut scene = Lighting::default();
        scene.add(&m, [-1., -2., 0.], [1.; 3], [1.; 3]);
        let v = scene.lights[0].direction;
        assert!((v[0] - core::f32::consts::FRAC_1_SQRT_2).abs() < 0.00001);
        assert_eq!(v[0], v[1]);
        assert_eq!(v[2], 0.);
        scene.add(&m, [0.; 3], [1.; 3], [1.; 3]);
        scene.add(&[[0.; 4]; 4], [1.; 3], [1.; 3], [1.; 3]);
        assert_eq!(scene.count(), 1);
    }
}
