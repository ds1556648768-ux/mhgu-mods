//! Accel Axe particle routes and visual adjustments for GU.
use mhxr_weapon_port::fx_gen::{Effects, Layer, Model, Route};
mod wake;

// Label, PEL selector, source EFL, generator mask and entry frame.
// Slots 7 and 36..=45 stay unused.
const ROUTES: &[Route] = &[
    ("BurnerNormal", 0, "acaxe_000", 1, 0),
    ("BurnerFullAccel", 1, "acaxe_000", 2, 0),
    ("ChargeNormal", 2, "acaxe_001", 1, 0),
    ("ChargeFullAccel", 3, "acaxe_001", 2, 0),
    ("JetJump", 4, "acaxe_1021_0", 1, 0),
    ("JetDashStart", 5, "acaxe_1025_0", 1, 0),
    ("JetDashLoop", 6, "acaxe_1026_0", 1, 0),
    ("SlashX1", 8, "acaxe_1101_0", 1, 0),
    ("SlashX2", 9, "acaxe_1102_0", 1, 0),
    ("SlashX3", 10, "acaxe_1103_0", 1, 0),
    ("BurstA1Normal", 11, "acaxe_1104_0", 1, 0),
    ("BurstA1FullAccel", 12, "acaxe_1104_0", 2, 0),
    ("RisingA2", 13, "acaxe_1105_0", 1, 0),
    ("DashSlash", 14, "acaxe_1106_0", 1, 0),
    ("AirSlashX", 15, "acaxe_1107_0", 1, 0),
    ("AirBurstHover", 16, "acaxe_1109_0", 1, 0),
    ("AirBurstDive", 17, "acaxe_1110_0", 1, 0),
    ("AirBurstLand", 18, "acaxe_1111_0", 1, 0),
    ("DashPivot", 19, "acaxe_1112_0", 1, 0),
    ("HyperDashSlash", 20, "acaxe_1114_0", 1, 0),
    ("FullBurstNormal", 21, "acaxe_1120_0", 2, 0),
    ("FullBurstFullAccel", 22, "acaxe_1120_0", 1, 0),
    ("BackAvoid", 23, "acaxe_1121_0", 1, 0),
    ("FullAccel", 24, "acaxe_1122_0", 1, 0),
    ("DrawJetDash", 25, "acaxe_1142_0", 1, 0),
    ("SpinningBurst", 26, "acaxe_1302_0", 1, 0),
    ("AirDashSlash", 27, "acaxe_1301_0", 1, 0),
    ("ChargeStageFlash", 28, "acaxe_010", 1, 0),
    ("ChargeFullFlash", 29, "acaxe_010", 2, 0),
    ("ChargeReleaseFlash", 30, "acaxe_1122_0", 1, 0),
    ("DrawSlash", 31, "acaxe_1101_0", 1, 20),
    ("DashCombo2", 32, "acaxe_1102_0", 1, 24),
    ("LateSlashX3", 33, "acaxe_1103_0", 1, 26),
    ("DrawBurstNormal", 34, "acaxe_1104_0", 1, 22),
    ("DrawBurstFullAccel", 35, "acaxe_1104_0", 2, 22),
    ("JetWake", 46, "acaxe_1026_0", 1, 0),
    ("JetCoast", 47, "acaxe_1026_0", 1, 0),
];

fn layer(label: &str, stem: &str, index: usize) -> Layer {
    if let Some(layer) = wake::layer(label) {
        return layer;
    }
    let mut layer = Layer::default();
    match stem {
        // Keep the three nozzle tips and smoke for each fuel state.
        "acaxe_000" => {
            if !matches!(index, 3..=5 | 11..=13) {
                layer.scale = 0.45;
                if !matches!(index, 2 | 10) {
                    layer.mask = Some(0);
                }
            }
        }
        // The charge ring is shared between the two masks.
        "acaxe_001" => {
            layer.mask = Some(if index == 4 { 3 } else { 0 });
            layer.scale = 0.95 * if index == 4 { 1.15 } else { 1. };
        }
        "acaxe_010" => {
            layer.once = true;
            if index < 4 {
                layer.mask = Some(0);
            }
            layer.scale = 0.85;
        }
        "acaxe_1025_0" | "acaxe_1112_0" | "acaxe_1142_0" => layer.scale = 0.95 * 0.95,
        "acaxe_1109_0" | "acaxe_1110_0" | "acaxe_1122_0" => layer.scale = 0.95,
        _ => {}
    }
    layer
}

fn adjust_model(source: &str, model: &mut Model) {
    // Narrow the crescent inwards while keeping the outside on the axe blade.
    if !source.ends_with("acaxe_000") && !source.ends_with("acaxe_001") {
        return;
    }
    let radius = model
        .vertices
        .iter()
        .map(|v| v.position.y.hypot(v.position.z))
        .fold(0., f32::max);
    if radius > 0.1 {
        for v in model.vertices.iter_mut() {
            let p = &mut v.position;
            let r = p.y.hypot(p.z);
            if r > 1e-4 {
                let ratio = (radius - (radius - r) * 0.58) / r;
                p.y *= ratio;
                p.z *= ratio;
            }
            p.x *= 0.72;
        }
    }
}

fn clear_padding(source: &str, rgba: &mut [u8]) {
    // Prevent transparent mobile padding from bleeding into filtered edges.
    if source.ends_with("qe003_803_01_BM")
        || source.ends_with("qe003_006_BM")
        || source.contains("qe010_hit")
    {
        for pixel in rgba.as_chunks_mut::<4>().0 {
            if pixel[3] == 0 {
                pixel.fill(0);
            }
        }
    }
}

fn main() -> anyhow::Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [xr, gu, out] = args.as_slice() else {
        anyhow::bail!("Usage: accel-axe-assets <mhxr_dir> <mhgu_romfs_dir> <out_dir>");
    };
    mhxr_weapon_port::build(
        xr.as_ref(),
        gu.as_ref(),
        out.as_ref(),
        Effects {
            namespace: "xr_ax",
            source_dir: "effect/efl/wp/acaxe",
            routes: ROUTES,
            layer,
            adjust_model,
            adjust_texture: clear_padding,
        },
    )
}
