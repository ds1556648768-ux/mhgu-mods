use anyhow::Result;
use glam::{Vec2, vec2};
use mhgu_resource::tex;

// Keep the category mark readable at HUD size even when GU tints it by rarity.
fn rune(p: Vec2) -> f32 {
    let x = p.x.abs() * 0.96;
    let y = p.y;
    let halo = (vec2(x, y + 5.3).length() - 13.3).abs() - 1.65;
    let rings = (vec2(x - 8.8, y - 4.0).length() - 14.0).abs() - 1.65;

    // The crescent narrows to a point at either end.
    let arc = (vec2(x, y + 60.).length() - 41.5).abs() - (2.45 - x * x * 0.0043);
    let stem = x - (1.65 - (y.abs() - 24.2).max(0.) * 0.4);
    let roots = (vec2(x, y + 22.).length() - 46.).abs() - (1.9 - x * x * 0.0033);
    let spark = x + 0.65 * (y + 3.).abs() - 4.6;
    let branch = ((y - 0.55 * x + 5.).abs() - (1.7 - x * 0.09)).max(x - 12.);
    halo.min(rings)
        .min(arc)
        .min(stem)
        .min(spark)
        .min(roots)
        .min(branch)
}

pub fn icon() -> Result<Vec<u8>> {
    let mut rgba = Vec::with_capacity(64 * 64 * 4);
    for y in 0..64 {
        for x in 0..64 {
            let p = vec2(x as f32 - 31.5, y as f32 - 31.5);
            let d = rune(p);
            let core = (0.5 - d).clamp(0., 1.);
            let light = (-d * 0.67 - p.y * 0.008).clamp(0., 1.);
            let gold = glam::vec3(216., 133., 43.).lerp(glam::vec3(255., 248., 183.), light);
            let rgb = glam::vec3(30., 19., 10.).lerp(gold, core);
            let alpha = (2.05 - d).clamp(0., 1.);
            rgba.extend(rgb.extend(alpha * 255.).to_array().map(|v| v.round() as u8));
        }
    }
    tex::rgba8_unmipped(64, 64, &rgba)
}
