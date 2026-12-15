//! Compile Frontier's particle colour and alpha into GU texture animation frames.
use crate::image::Image;
use anyhow::{Result, ensure};
use glam::{IVec2, Vec2};
use mhgu_resource::{model::MeshGroup, tex};

pub struct Sheet {
    id: u16,
    pub mesh: u16,
    frames: Vec<[u8; 4]>,
    scroll: Vec2,
}

fn tile(age: usize, columns: i32) -> IVec2 {
    IVec2::new(age as i32 % columns, age as i32 / columns)
}

pub struct TileSheet {
    id: u16,
    pub mesh: u16,
    offsets: Vec<Vec2>,
    grid: IVec2,
}

impl TileSheet {
    pub fn new(id: u16, mesh: u16, keys: &mut [(u32, [f32; 3])]) -> Result<Self> {
        let mut offsets = Vec::new();
        for &(_, [x, y, _]) in keys.iter() {
            let offset = Vec2::new(x, y);
            ensure!(offset.is_finite(), "invalid sprite tile offset");
            if !offsets.contains(&offset) {
                offsets.push(offset);
            }
        }
        ensure!(!offsets.is_empty(), "no sprite tiles");
        let columns = (offsets.len() as f32).sqrt().ceil() as usize;
        let rows = offsets.len().div_ceil(columns);
        let grid = IVec2::new(
            columns.next_power_of_two() as i32,
            rows.next_power_of_two() as i32,
        );
        for (_, value) in keys {
            let offset = Vec2::new(value[0], value[1]);
            let index = offsets.iter().position(|&p| p == offset).unwrap();
            let point = tile(index, grid.x).as_vec2() / grid.as_vec2();
            *value = [point.x, point.y, 0.];
        }
        Ok(Self {
            id,
            mesh,
            offsets,
            grid,
        })
    }

    pub fn path(&self, namespace: &str) -> String {
        format!(r"effect\{namespace}\tile{}", self.id)
    }

    pub fn texture(
        &self,
        mesh: &mut MeshGroup,
        original_uv: &[[f32; 2]],
        source: &Image,
    ) -> Result<Vec<u8>> {
        let size = Vec2::new(source.width as f32, source.height as f32);
        let (mut lo, mut hi) = (Vec2::splat(f32::INFINITY), Vec2::splat(f32::NEG_INFINITY));
        for &uv in original_uv {
            let p = Vec2::from_array(uv) * size;
            lo = lo.min(p);
            hi = hi.max(p);
        }
        let span = hi - lo;
        ensure!(
            span.is_finite() && span.min_element() > 0.,
            "invalid sprite bounds"
        );
        let padding = 2;
        let width = span.x.ceil() as usize;
        let height = span.y.ceil() as usize;
        let cell_width = (width + 2 * padding).next_power_of_two();
        let cell_height = (height + 2 * padding).next_power_of_two();
        let stride = cell_width * self.grid.x as usize;
        let rows = cell_height * self.grid.y as usize;
        ensure!(
            stride <= 8191 && rows <= 8191,
            "sprite tiles exceed TEX dimensions"
        );
        let mut rgba = vec![0; stride * rows * 4];
        for (i, offset) in self.offsets.iter().enumerate() {
            let tile = tile(i, self.grid.x);
            let origin = lo + *offset * size;
            for y in 0..height {
                for x in 0..width {
                    let dst_x = tile.x as usize * cell_width + padding + x;
                    let dst_y = tile.y as usize * cell_height + padding + y;
                    let dst = 4 * (dst_y * stride + dst_x);
                    let point = origin + Vec2::new(x as f32, y as f32);
                    rgba[dst..dst + 4].copy_from_slice(&sprite_pixel(source, point));
                }
            }
        }
        for (vertex, &uv) in mesh.vertices.iter_mut().zip(original_uv) {
            vertex.uv = (Vec2::from_array(uv) * size - lo + Vec2::splat(padding as f32))
                / Vec2::new(stride as f32, rows as f32);
        }
        // Stop once the shorter tile dimension reaches one texel.
        tex::rgba8_mip_limit(
            stride as u32,
            rows as u32,
            &rgba,
            cell_width.min(cell_height).ilog2() + 1,
        )
    }
}

// The atlas can end within the last tile. Do not wrap those samples to row
// zero. Interpolate premultiplied channels to keep transparent pixels neutral.
fn sprite_pixel(source: &Image, point: Vec2) -> [u8; 4] {
    let integer = point.floor();
    let sub = point - integer;
    let mut rgb = [0.; 3];
    let mut alpha = 0.;
    for (y, wy) in [(0, 1. - sub.y), (1, sub.y)] {
        for (x, wx) in [(0, 1. - sub.x), (1, sub.x)] {
            let px = integer.x as i32 + x;
            let py = integer.y as i32 + y;
            if px < 0 || py < 0 || px >= source.width as i32 || py >= source.height as i32 {
                continue;
            }
            let at = 4 * (py as usize * source.width as usize + px as usize);
            let a = f32::from(source.rgba[at + 3]) * wx * wy;
            for (value, channel) in rgb.iter_mut().zip(&source.rgba[at..at + 3]) {
                *value += f32::from(*channel) * a;
            }
            alpha += a;
        }
    }
    let [r, g, b] = rgb.map(|value| (value / alpha.max(f32::MIN_POSITIVE)).round() as u8);
    [r, g, b, alpha.round() as u8]
}

impl Sheet {
    pub fn new(id: u16, mesh: u16, life: u16, keys: &[(u32, [u8; 4])], scroll: [f32; 2]) -> Self {
        let frames = (0..=u32::from(life))
            .map(|age| {
                let next = keys.partition_point(|&(t, _)| t <= age);
                let (t, a) = keys[next.saturating_sub(1)];
                let Some(&(end, b)) = keys.get(next) else {
                    return a;
                };
                if age <= t {
                    return a;
                }
                let w = (age - t) as f32 / (end - t) as f32;
                core::array::from_fn(|i| {
                    (f32::from(a[i]) + w * (f32::from(b[i]) - f32::from(a[i]))).round() as u8
                })
            })
            .collect();
        Self {
            id,
            mesh,
            frames,
            scroll: Vec2::from_array(scroll),
        }
    }

    fn grid(&self) -> IVec2 {
        let n = self.frames.len() as i32;
        let cols = (n as f32).sqrt().ceil() as i32;
        IVec2::new(cols, (n + cols - 1) / cols)
    }

    pub fn path(&self, namespace: &str) -> String {
        format!(r"effect\{namespace}\r{}", self.id)
    }

    pub fn uv_offsets(&self) -> impl ExactSizeIterator<Item = Vec2> {
        let grid = self.grid();
        (0..self.frames.len()).map(move |age| tile(age, grid.x).as_vec2() / grid.as_vec2())
    }

    pub fn texture(
        &self,
        mesh: &mut MeshGroup,
        original_uv: &[[f32; 2]],
        src: &Image,
        wrap: bool,
        runtime_tint: bool,
    ) -> Result<Vec<u8>> {
        let size = IVec2::new(src.width as i32, src.height as i32);
        let mut lo = Vec2::splat(f32::INFINITY);
        let mut hi = Vec2::splat(f32::NEG_INFINITY);
        for &uv in original_uv {
            let xy = Vec2::from_array(uv) * size.as_vec2();
            lo = lo.min(xy);
            hi = hi.max(xy);
        }
        // One source texel of gutter on each side for GU's linear sampler.
        let start = lo.floor().as_ivec2() - IVec2::ONE;
        let cell = hi.ceil().as_ivec2() + IVec2::ONE - start;
        let grid = self.grid();
        let extent = grid * cell;
        ensure!(
            extent.min_element() > 0 && extent.max_element() <= 8191,
            "radiance sheet exceeds TEX dimensions"
        );
        let mut pixels = vec![0; (extent.x * extent.y * 4) as usize];
        let texel = |p: IVec2| {
            let p = if wrap {
                p.rem_euclid(size)
            } else {
                p.clamp(IVec2::ZERO, size - IVec2::ONE)
            };
            ((p.y * size.x + p.x) * 4) as usize
        };
        for (age, &frame) in self.frames.iter().enumerate() {
            // A scrolling sheet already bakes the emitter colour into the
            // texture. A white shader constant alone cannot undo that bake.
            let rgba = if runtime_tint { frame } else { [255; 4] };
            let tile = tile(age, grid.x) * cell;
            let scroll = self.scroll * size.as_vec2() * age as f32;
            let delta = scroll.floor();
            let frac = scroll - delta;
            let origin = start + delta.as_ivec2();
            for y in 0..cell.y {
                for x in 0..cell.x {
                    let at = origin + IVec2::new(x, y);
                    let [a, b, c, d] =
                        [at, at + IVec2::X, at + IVec2::Y, at + IVec2::ONE].map(texel);
                    let dst = (((tile.y + y) * extent.x + tile.x + x) * 4) as usize;
                    for channel in 0..4 {
                        let sample = |i: usize| f32::from(src.rgba[i + channel]);
                        let top = sample(a) + frac.x * (sample(b) - sample(a));
                        let bottom = sample(c) + frac.x * (sample(d) - sample(c));
                        pixels[dst + channel] =
                            ((top + frac.y * (bottom - top)) * f32::from(rgba[channel]) / 255.)
                                .round() as u8;
                    }
                }
            }
        }
        for (vertex, &uv) in mesh.vertices.iter_mut().zip(original_uv) {
            vertex.uv =
                (Vec2::from_array(uv) * size.as_vec2() - start.as_vec2()) / extent.as_vec2();
        }
        tex::rgba8_unmipped(extent.x as u32, extent.y as u32, &pixels)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_tint_keeps_scrolling_without_baking_the_emitter_rgba() -> Result<()> {
        let src = Image {
            width: 2,
            height: 1,
            rgba: vec![10, 80, 200, 107, 50, 31, 49, 232],
        };
        let mut mesh = MeshGroup {
            vertices: Vec::new(),
            strips: Default::default(),
        };
        let uv = [[0., 0.], [1., 1.]];
        let sheet = Sheet::new(0, 1, 2, &[(0, [20, 40, 0, 0]), (2, [60; 4])], [0.5, 0.]);
        let white = Sheet::new(0, 1, 2, &[(0, [255; 4])], [0.5, 0.]);
        let fixed = sheet.texture(&mut mesh, &uv, &src, true, false)?;
        assert_eq!(fixed, white.texture(&mut mesh, &uv, &src, true, true)?);
        assert_ne!(fixed, sheet.texture(&mut mesh, &uv, &src, true, true)?);
        Ok(())
    }
}
