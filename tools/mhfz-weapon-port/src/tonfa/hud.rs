//! Weapon 11 Extreme HUD, taken from the quads at FZ 827AD00C. The two
//! small fill strips have independent amounts and share one GU texture.
use anyhow::{Context, Result, ensure};
use mhfz_resource::{image, pac};
use std::path::Path;

const CANVAS: usize = 144;
const HEIGHT: usize = 72;
const COLUMNS: usize = 32;
const WIDTH: usize = CANVAS * COLUMNS;
const ATLAS_HEIGHT: usize = 1024;

struct Tile<'a> {
    source: &'a image::Image,
    pixels: Vec<u8>,
    origin: [i32; 2],
}

impl Tile<'_> {
    fn pixel(&mut self, x: i32, y: i32, rgba: [u8; 4]) {
        let (x, y) = (x - self.origin[0], y - self.origin[1]);
        if !(0..CANVAS as i32).contains(&x) || !(0..HEIGHT as i32).contains(&y) || rgba[3] == 0 {
            return;
        }
        let at = 4 * (y as usize * CANVAS + x as usize);
        let dst = &mut self.pixels[at..at + 4];
        let alpha = u32::from(rgba[3]);
        let back = u32::from(dst[3]) * (255 - alpha) / 255;
        for i in 0..3 {
            dst[i] =
                ((u32::from(rgba[i]) * alpha + u32::from(dst[i]) * back) / (alpha + back)) as u8;
        }
        dst[3] = (alpha + back) as u8;
    }

    fn quad(&mut self, x: i32, y: i32, u: usize, v: usize, width: usize, height: usize) {
        for dy in 0..height {
            for dx in 0..width {
                let i = 4 * ((v + dy) * self.source.width as usize + u + dx);
                self.pixel(
                    x + dx as i32,
                    y + dy as i32,
                    self.source.rgba[i..i + 4].try_into().unwrap(),
                );
            }
        }
    }

    // 81ED4194 switches blend mode for the EX sweep. On GU's alpha-blended
    // sprite, store the grayscale light as opacity so black leaves the bar visible.
    fn ex_sweep(&mut self, x: i32, u: usize) {
        for y in 0..12 {
            for dx in 0..27 {
                let at = 4 * ((223 + y) * self.source.width as usize + u + dx);
                let [r, g, b, alpha] = self.source.rgba[at..at + 4].try_into().unwrap();
                let light = u16::from(r.max(g).max(b)) * u16::from(alpha);
                self.pixel(
                    x + dx as i32,
                    y as i32,
                    [255, 255, 255, ((light + 127) / 255) as u8],
                );
            }
        }
    }

    fn base(&mut self, long: bool, timer: usize) {
        self.quad(
            105,
            50,
            182,
            if long { 173 } else { 198 },
            if long { 70 } else { 37 },
            24,
        );
        self.quad(186, 36, 136, 173, 27, 45);
        self.countdown(timer);
        self.quad(178, 36, 0, 132, 54, 45);
        for n in 0..4 {
            self.quad(211 + 24 * n, 65, 0, 178, 33, 16);
        }
        self.quad(308, 65, 55, 157, 40, 17);
        self.quad(218, 36, 0, 223, 31, 26);
        for n in 0..4 {
            self.quad(249 + 28 * n, 36, 31, 223, 28, 26);
        }
        self.quad(361, 37, 220, 199, 21, 19);
    }

    // 81ED4194 joins 16 triangle slices and ends at the current fraction.
    // Bake the final angle at quarter-slice intervals for GU's sprite renderer.
    fn countdown(&mut self, timer: usize) {
        let center = [210, 58];
        let mut start = [210, 38];
        let cross = |a: [i32; 2], b: [i32; 2], p: [i32; 2]| {
            (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
        };
        for slice in 1..=timer.div_ceil(4) {
            let angle = (4 * slice).min(timer) as f32 * std::f32::consts::PI / 64.;
            let (sin, cos) = angle.sin_cos();
            let end = [(210. - 20. * sin) as i32, (58. - 20. * cos) as i32];
            if cross(center, start, end) != 0 {
                for y in 38..=78 {
                    for x in 190..=210 {
                        let p = [x, y];
                        if cross(center, start, p) <= 0
                            && cross(start, end, p) <= 0
                            && cross(end, center, p) <= 0
                        {
                            self.pixel(x, y, [235, 235, 235, 255]);
                        }
                    }
                }
            }
            start = end;
        }
    }

    fn ex(&mut self, x: i32, width: usize, full: bool, color: [u8; 4]) {
        for dy in 1..11 {
            for dx in 0..width {
                self.pixel(x + dx as i32, dy, color);
            }
        }
        if full {
            self.quad(x, 0, 218, 235, 28, 12);
        }
    }
}

// PC 11324E1C requests bank 4, selector 33. Its four animated layers
// use the same atlas as the fist icon, with one ring and three crosses.
struct FistFlash<'a> {
    geometry: &'a [u8],
    commands: &'a [u8],
    keys: &'a [u8],
}

fn half(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes(bytes[offset..offset + 2].try_into().unwrap())
}

fn word(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

impl<'a> FistFlash<'a> {
    fn parse(bytes: &'a [u8]) -> Result<Self> {
        let section = |at| {
            bytes
                .get(word(bytes, at) as usize..)
                .context("missing Tonfa HUD animation section")
        };
        ensure!(bytes.len() >= 28, "short Tonfa HUD animation");
        let geometry = section(16)?;
        let animation = section(24)?;
        ensure!(
            geometry.len() >= 14 && animation.len() >= 26,
            "short Tonfa HUD tables"
        );
        let selectors = word(animation, 8) as usize;
        let commands = word(animation, 16) as usize;
        let keys = word(animation, 12) as usize;
        let index = selectors + 2 * 33;
        ensure!(
            index + 2 <= animation.len(),
            "missing Tonfa HUD selector 33"
        );
        let start = commands + 20 * usize::from(half(animation, index));
        let commands = animation
            .get(start..start + 100)
            .context("short Tonfa HUD clip")?;
        ensure!(
            half(commands, 2) == 4 && word(commands, 12) == 109,
            "unexpected Tonfa HUD flash clip"
        );
        let keys = animation.get(keys..).context("missing Tonfa HUD keys")?;
        for layer in commands[20..].chunks_exact(20) {
            let group = usize::from(half(layer, 4));
            let lookup = word(geometry, 8) as usize + 2 * group;
            let first = usize::from(half(layer, 8));
            let count = usize::from(half(layer, 10));
            ensure!(
                half(layer, 0) == 1
                    && lookup + 2 <= geometry.len()
                    && count >= 2
                    && (first + count) * 36 <= keys.len(),
                "invalid Tonfa HUD layer"
            );
            let shapes = usize::from(half(geometry, lookup));
            ensure!(
                shapes + 4 <= geometry.len()
                    && shapes + 4 + 28 * usize::from(half(geometry, shapes)) <= geometry.len(),
                "invalid Tonfa HUD quads"
            );
        }
        Ok(Self {
            geometry,
            commands,
            keys,
        })
    }

    fn draw(&self, tile: &mut Tile<'_>, phase: u32) {
        for layer in self.commands[20..].chunks_exact(20) {
            let first = 36 * usize::from(half(layer, 8));
            let count = 36 * usize::from(half(layer, 10));
            let Some((a, b)) = self.keys[first..first + count]
                .windows(72)
                .step_by(36)
                .map(|pair| pair.split_at(36))
                .find(|(a, b)| word(a, 0) <= phase && phase <= word(b, 0) && a[34] != 0)
            else {
                continue;
            };
            let t = (phase - word(a, 0)) as f32 / (word(b, 0) - word(a, 0)) as f32;
            let f = |key, offset| f32::from_bits(word(key, offset));
            let lerp = |offset| f(a, offset) + t * (f(b, offset) - f(a, offset));
            let center = [209. + lerp(8), 58. + lerp(12)];
            let scale = [lerp(16), lerp(20)];
            let alpha = f32::from(a[7]) + t * (f32::from(b[7]) - f32::from(a[7]));
            let start = half(a, 32);
            let distance = half(b, 32).wrapping_sub(start) as i16;
            let rotation = f32::from(start) + t * f32::from(distance);
            let lookup = word(self.geometry, 8) as usize + 2 * usize::from(half(layer, 4));
            let group = &self.geometry[usize::from(half(self.geometry, lookup))..];
            for quad in group[4..4 + 28 * usize::from(half(group, 0))].chunks_exact(28) {
                tile.flash_quad(quad, center, scale, rotation, alpha);
            }
        }
    }
}

impl Tile<'_> {
    fn flash_quad(
        &mut self,
        quad: &[u8],
        center: [f32; 2],
        scale: [f32; 2],
        rotation: f32,
        alpha: f32,
    ) {
        let uv = [usize::from(half(quad, 8)), usize::from(half(quad, 10))];
        let size = [f32::from(half(quad, 12)), f32::from(half(quad, 14))];
        let offset = [
            f32::from(half(quad, 16) as i16),
            f32::from(half(quad, 18) as i16),
        ];
        let radians = core::f32::consts::TAU / 65536.;
        let (sin, cos) = (rotation * radians).sin_cos();
        let (row_sin, row_cos) = (f32::from(half(quad, 24)) * radians).sin_cos();
        for y in self.origin[1]..self.origin[1] + HEIGHT as i32 {
            for x in self.origin[0]..self.origin[0] + HEIGHT as i32 {
                let dx = x as f32 + 0.5 - center[0];
                let dy = y as f32 + 0.5 - center[1];
                let px = (dx * cos + dy * sin) / scale[0] - offset[0];
                let py = (dy * cos - dx * sin) / scale[1] - offset[1];
                let u = px * row_cos + py * row_sin;
                let v = py * row_cos - px * row_sin;
                if u >= 0. && v >= 0. && u < size[0] && v < size[1] {
                    let i = 4
                        * ((uv[1] + v as usize) * self.source.width as usize + uv[0] + u as usize);
                    let mut rgba: [u8; 4] = self.source.rgba[i..i + 4].try_into().unwrap();
                    rgba[3] = (f32::from(rgba[3]) * alpha / 255.) as u8;
                    self.pixel(x, y, rgba);
                }
            }
        }
    }
}

pub(super) fn texture(dat: &Path, color: [u8; 4]) -> Result<Vec<u8>> {
    let bundle = pac::decode(crate::read(&dat.join("mhf.bin"))?)?;
    let source = image::decode(&pac::member(&bundle, 4)?)?;
    let animation = pac::member(&bundle, 20)?;
    let flash = FistFlash::parse(&animation)?;
    let mut atlas = vec![0; WIDTH * ATLAS_HEIGHT * 4];
    let mut tile = Tile {
        source: &source,
        pixels: vec![0; CANVAS * HEIGHT * 4],
        origin: [0, 0],
    };
    for frame in 0..447 {
        tile.origin = [0, 0];
        tile.pixels.fill(0);
        match frame {
            0..=129 => {
                tile.origin = [105, 36];
                tile.base(frame >= 65, frame % 65);
            }
            130 => {
                tile.origin = [249, 36];
                tile.base(false, 0);
            }
            131..=135 => {
                for n in 0..frame - 130 {
                    tile.quad(24 * n as i32, 0, 115, 247, 19, 8);
                }
            }
            136..=159 => tile.quad(0, 0, 219, 247, frame - 135, 8),
            160..=164 => {
                for n in 0..frame - 159 {
                    tile.ex(28 * n as i32, 28, true, color);
                }
            }
            165..=192 => tile.ex(0, frame - 164, false, color),
            193..=197 => {
                for n in 0..frame - 192 {
                    tile.quad(24 * n as i32, 0, 231, 105, 23, 11);
                }
            }
            198..=221 => tile.quad(0, 0, 231, 105, frame - 197, 11),
            222..=226 => {
                for n in 0..frame - 221 {
                    tile.quad((28 * n) as i32, 0, 224, 118, 30, 13);
                }
            }
            227..=253 => tile.quad(0, 0, 224, 118, frame - 225, 13),
            254..=333 => {
                let (phase, cells) = ((frame - 254) / 5, (frame - 254) % 5 + 1);
                let u = (222 * (15 - phase) + 165 * phase) / 15;
                for n in 0..cells {
                    tile.ex_sweep((28 * n) as i32, u);
                }
            }
            334..=337 => tile.quad(0, 0, 154 + 16 * (frame - 334), 235, 15, 15),
            338..=446 => {
                tile.origin = [174, 24];
                tile.quad(202, 51, 202, 235, 15, 15);
                flash.draw(&mut tile, (frame - 338) as u32);
            }
            _ => unreachable!(),
        }
        // Normal sprites occupy 48 source rows at the original HUD scale.
        // The dance flash uses the full cell to retain its taller footprint.
        let rows = if frame < 338 { 48 } else { HEIGHT };
        for y in 0..rows {
            let src = 4 * y * CANVAS;
            let dst = 4 * ((frame / COLUMNS * HEIGHT + y) * WIDTH + frame % COLUMNS * CANVAS);
            atlas[dst..dst + 4 * CANVAS].copy_from_slice(&tile.pixels[src..src + 4 * CANVAS]);
        }
    }
    mhgu_resource::tex::rgba8_unmipped(WIDTH as u32, ATLAS_HEIGHT as u32, &atlas)
}
