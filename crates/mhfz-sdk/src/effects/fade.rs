//! Two depth tests approximate FZ HD shader 0x37. The near test covers
//! half the fade range. The far test must account for the blend equation.
const fn far_coverage() -> [u8; 256] {
    let mut table = [0; 256];
    let mut alpha = 0;
    while alpha < table.len() {
        // Source-over at texel coverage t yields (n+f)t - nf*t². Keep n
        // at half opacity for pixels passing only the first test. Balance
        // the positive peak and the error at t=1 over all t in [0,1]:
        // n+f-a = 2(sqrt(2)-1)nf. No texture readback or per-draw division.
        let near = (alpha / 2) as f64;
        let far =
            (alpha as f64 - near) / (1. - 2. * (core::f64::consts::SQRT_2 - 1.) * near / 255.);
        table[alpha] = (far + 0.5) as u8;
        alpha += 1;
    }
    table
}

pub(super) fn split(alpha: u8, blend: u16) -> [u8; 2] {
    const FAR: [u8; 256] = far_coverage();
    let near = alpha / 2;
    // B007FC selector 1 uses source-over. Additive and reverse subtract
    // accumulate the source contribution linearly.
    let far = if blend == 1 {
        FAR[alpha as usize]
    } else {
        alpha - near
    };
    [near, far]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_pass_coverage_across_all_texels() {
        let mut worst = 0.;
        for alpha in 0..=255u8 {
            for blend in [0, 6] {
                let [a, b] = split(alpha, blend);
                assert_eq!(a + b, alpha);
            }
            let [n, f] = split(alpha, 1);
            assert_eq!(n, alpha / 2);
            let mut max_error = 0.;
            let mut baseline = 0.;
            for texel in 0..=255 {
                let t = texel as f32 / 255.;
                let near = f32::from(n) * t;
                let error = |far: u8| {
                    libm::fabsf(
                        near + f32::from(far) * t * (1. - near / 255.) - f32::from(alpha) * t,
                    )
                };
                max_error = f32::max(max_error, error(f));
                baseline = f32::max(baseline, error(alpha - n));
            }
            assert!(max_error <= baseline + 0.5);
            worst = f32::max(worst, max_error);
        }
        assert!(worst < 19.);
    }
}
