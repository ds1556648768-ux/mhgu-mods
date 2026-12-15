//! Only the three dash wakes get these colours. The aerial dive shares the
//! XR mesh and atlas and must keep the source material.
use mhxr_weapon_port::fx_gen::{Layer, Model, ModelVariant, TextureVariant};

pub fn layer(label: &str) -> Option<Layer> {
    let (size, grey, alpha, variant) = match label {
        "JetDashLoop" => (1.32, 238, 255, &OUTER),
        "JetWake" => (1., 186, 188, &INNER),
        "JetCoast" => (0.82, 140, 23, &INNER),
        _ => return None,
    };
    Some(Layer {
        scale: 0.95 * size,
        color: Some([grey, grey, grey, alpha]),
        model: Some(variant),
        ..Layer::default()
    })
}

static INNER: ModelVariant = ModelVariant {
    key: "wake",
    adjust: |m| tint(m, 109, 0.92),
    texture: &ATLAS,
};
static OUTER: ModelVariant = ModelVariant {
    key: "outer",
    adjust: |m| tint(m, 127, 0.92 * 1.65),
    texture: &ATLAS,
};

fn tint(model: &mut Model, grey: u8, opacity: f32) {
    for material in model.materials.iter_mut() {
        material.emission = [1.; 3];
    }
    for rgba in model.colors.iter_mut() {
        rgba[..3].fill(grey);
        rgba[3] = (f32::from(rgba[3]) * opacity).round() as u8;
    }
}

static ATLAS: TextureVariant = TextureVariant {
    key: "wake",
    adjust: |rgba| {
        for pixel in rgba.as_chunks_mut::<4>().0 {
            let factor = if pixel[..3].iter().all(|&c| c > 185) {
                0.70 * 0.76
            } else {
                0.70
            };
            for c in &mut pixel[..3] {
                *c = (f32::from(*c) * factor).round() as u8;
            }
            pixel[3] = (f32::from(pixel[3]) * 0.88).round() as u8;
        }
    },
};
