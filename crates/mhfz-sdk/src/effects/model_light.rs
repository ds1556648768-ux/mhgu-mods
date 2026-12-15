//! Preserve GU's EFL fog, volume and blend permutations while supplying
//! Frontier's per-vertex lighting through the model's colour stream.
use super::{DrawArgs, draw_main, read};
use crate::effects::{lighting::Lighting, vertices};
use core::mem::MaybeUninit;

const MATERIAL_LIGHT: u8 = 1 << 5;
const STRIDE: u32 = 24;

unsafe fn scene(
    ctx: u32,
    slot: u32,
    matrix: &[[f32; 4]; 4],
    params: u32,
    shading: u8,
) -> Option<Lighting> {
    unsafe {
        let count = usize::from((shading >> 2) & 3);
        // A9AF40 -> C9016C builds both buffers for this emitter before
        // C90380. BD0DAC binds CBAmbient, BD2ADC packs eight LIGHT_PARAMs.
        let ambient = read::<u32>(ctx, 516 + 8 * 0x21c) & !15;
        let dynamic = read::<u32>(ctx, 516 + 8 * 0x21f) & !15;
        if ambient == 0 && dynamic == 0 {
            return None;
        }
        let [ambient_weight, diffuse_weight] = if shading & MATERIAL_LIGHT != 0 {
            let table = params + u32::from(read::<u16>(params, 112));
            if slot >= read::<u32>(table, 0) {
                return None;
            }
            read(table, 4 + slot * 24)
        } else {
            [[1.; 3]; 2]
        };
        let rgb = if ambient == 0 {
            [0.; 3]
        } else {
            read(ambient, 0)
        };
        let mut lighting = Lighting::new(rgb, ambient_weight);
        if dynamic != 0 {
            for i in 0..8 {
                let slot = dynamic + i * 192;
                // 921FDC binds FDynamicLightN to the concrete light type.
                // Its low 12 bits survive the feature-key XOR. 923650 can
                // also represent a sun as a spot at direction * 10^9.
                let kind = read::<u32>(ctx, 520 + 8 * (0x53e + i)) & 0xfff;
                let balance = match kind {
                    0x54e | 0x551 => 1.,            // FInfiniteLight, FInfiniteLightD
                    0x54f => read::<f32>(slot, 44), // FInfiniteLightB
                    0x55f if read::<[f32; 3]>(slot, 0).iter().any(|p| p.abs() > 1e8) => {
                        read(slot, 44)
                    }
                    _ => continue, // specular-only and local lights
                };
                if balance <= 0. || !balance.is_finite() {
                    continue;
                }
                let color: [f32; 3] = read(slot, 32);
                lighting.add(
                    matrix,
                    read(slot, 16),
                    color.map(|c| c * balance),
                    diffuse_weight,
                );
                if lighting.count() == count {
                    break;
                }
            }
        }
        // A bound, black ambient is valid even when there is no sun.
        (ambient != 0 || lighting.count() > 0).then_some(lighting)
    }
}

#[derive(Clone, Copy)]
struct Stream {
    buffer: u32,
    offset: u32,
}

unsafe fn prepare(model: u32, draw: u32, lighting: &Lighting) -> Option<Stream> {
    unsafe {
        let source = read::<u32>(model, 164);
        if source == 0 {
            return None;
        }
        let bytes = u32::from(read::<u16>(draw, 2)) * STRIDE;
        let src = read::<u32>(source, 24);
        if src == 0
            || read::<u32>(draw, 20) != 0x207d603b
            || read::<u8>(draw, 10) != STRIDE as u8
            || read::<u32>(draw, 16) != 0
            || bytes > read::<u32>(source, 20)
        {
            return None;
        }
        let (buffer, offset) = vertices::reserve(bytes)?;
        let mapped = read::<u32>(buffer, 24);
        if mapped == 0 {
            return None;
        }
        let dst = mapped + offset;
        core::ptr::copy_nonoverlapping(src as *const u8, dst as *mut u8, bytes as usize);
        let mut pos = dst;
        while pos < dst + bytes {
            let rgba = lighting.shade(read(pos, 12), read(pos, 20));
            ((pos + 20) as *mut [u8; 4]).write(rgba);
            pos += STRIDE;
        }
        Some(Stream { buffer, offset })
    }
}

impl Stream {
    #[inline(never)]
    unsafe fn submit(
        self,
        args: DrawArgs,
        model: u32,
        draw: u32,
        params: u32,
        specular: u32,
    ) -> u32 {
        unsafe {
            // C90B50 reads the draw synchronously, including the material
            // lookup B48D70 at rModel+532. Only the GPU buffer and offset
            // enter the command list. Never rebind the shared cache or MOD.
            let mut effect: [MaybeUninit<u32>; 154] = read(args.effect, 0);
            let mut model: [MaybeUninit<u32>; 134] = read(model, 0);
            let mut draw: [MaybeUninit<u32>; 12] = read(draw, 0);
            draw[4].write(self.offset);
            model[116 / 4].write(draw.as_ptr() as u32);
            model[120 / 4].write(1);
            model[164 / 4].write(self.buffer);
            effect[112 / 4].write(model.as_ptr() as u32);
            let local = DrawArgs {
                effect: effect.as_ptr() as u32,
                mesh: 0,
                ..args
            };
            draw_main(local, params, specular)
        }
    }
}

pub(super) unsafe fn draw(
    mut args: DrawArgs,
    matrix: &[[f32; 4]; 4],
    params: u32,
    shading: u8,
    specular: u32,
) -> u32 {
    unsafe {
        // B49090 gives A956D8 only the first draw of the requested group.
        // A Frontier object may have several strips with different materials.
        let model = read::<u32>(args.effect, 112);
        if model == 0 || args.mesh >= read::<u32>(model, 120) {
            return draw_main(args, params, specular);
        }
        let draws = read::<u32>(model, 116);
        if draws == 0 {
            return draw_main(args, params, specular);
        }
        let group = read::<u32>(draws, 48 * args.mesh + 4) & 0xfff;
        let mut shared = None;
        let mut result = 0;
        for index in args.mesh..read::<u32>(model, 120) {
            let draw = draws + 48 * index;
            let binding: u32 = read(draw, 4);
            if binding & 0xfff != group {
                continue;
            }
            args.mesh = index;
            let slot = (binding >> 12) & 0xfff;
            let stream = shared.or_else(|| {
                let lighting = scene(args.context, slot, matrix, params, shading)?;
                prepare(model, draw, &lighting)
            });
            if shading & MATERIAL_LIGHT == 0 {
                // The generated strips index the same vertex-colour stream.
                shared = stream;
            }
            result = match stream {
                Some(stream) => stream.submit(args, model, draw, params, specular),
                None => draw_main(args, params, specular),
            };
        }
        result
    }
}
