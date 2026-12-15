//! Adapt Frontier model-particle draws to GU 1.4.

use core::ffi::c_void;
use mhgu_sdk::particle::{self, DrawModel, ModelRenderer};

#[path = "model_light.rs"]
mod light;
#[path = "wide.rs"]
mod wide;

const ADVANCE: u32 = 0xa9a280;
const BIRTH: u32 = 0xa9958c;
const SUBMIT: u32 = 0xc90380;
const MODEL_PATH: u32 = 80;
const MODEL_DRAW_RETURNS: [u32; 4] = [0xa95d10, 0xa96458, 0xa96b28, 0xa96fa8];
const FIXED_TINT: u8 = 1 << 4;
const FACE_CAMERA_ALONG_Z: u8 = 1 << 2;
const CAMERA_DEPTH_ALONG_VIEW: u8 = 1 << 3;
const MESH_WINDOW: u8 = 1 << 4;
const NO_FOG: u8 = 1 << 5;
const NO_DEPTH_WRITE: u8 = 1 << 6;
const SINGLE_FALLBACK: u8 = 1 << 7;
const GU_NO_FOG: u32 = 0x1000;
const GU_DEPTH_BITS: u32 = 0x18;
// FZ HD pixel shader 0x37 encodes linear depth as (view_depth - 7) / 4993.
const FZ_DEPTH_RANGE: f32 = 5000. - 7.;
static mut GAME_TEXT: u32 = 0;
static mut ORIGINAL_ADVANCE: *const c_void = core::ptr::null();
static mut ORIGINAL_BIRTH: *const c_void = core::ptr::null();
static mut ORIGINAL_SUBMIT: *const c_void = core::ptr::null();

unsafe fn read<T: Copy>(address: u32, offset: u32) -> T {
    unsafe { ((address + offset) as *const T).read_unaligned() }
}

unsafe extern "C" fn matches(params: u32) -> bool {
    const PREFIX: &[u8; 16] = b"effect\\frontier_";
    params != 0 && unsafe { read::<[u8; PREFIX.len()]>(params, MODEL_PATH) == *PREFIX }
}

unsafe extern "C" fn birth(generator: u32, node: u32, emission: u32) -> u32 {
    static SEEDS: crate::sync::Shared<super::birth::Windows> =
        crate::sync::Shared::new(super::birth::Windows::new());
    unsafe {
        let original: unsafe extern "C" fn(u32, u32, u32) -> u32 =
            core::mem::transmute(ORIGINAL_BIRTH);
        let params = read::<u32>(generator, 52);
        if !matches(params) || read::<[u8; 3]>(params, 116) != *b"FZR" {
            return original(generator, node, emission);
        }
        let count = read::<u16>(params, 126);
        if count > 1 {
            // A5D7D0 uses +72 for box spread. A6B59C and A6ADAC use
            // +76 for scale and rotation. Leave GU's global RNG untouched.
            let cursors = SEEDS.with(|pending| {
                pending.sample(
                    read(params, 120),
                    read(params, 124),
                    count,
                    read(generator, 72),
                )
            });
            ((generator + 72) as *mut [u32; 2]).write_unaligned(cursors);
        }
        let result = original(generator, node, emission);
        if result == 1 && read::<u8>(params, 119) & 1 != 0 {
            // A9A280 supplies these three samples to AFB2BC every frame.
            // 81F482A4 uses a single scale sample for flag 2.
            let x = read::<u32>(node, 272);
            ((node + 276) as *mut [u32; 2]).write_unaligned([x, x]);
        }
        result
    }
}

unsafe extern "C" fn advance(generator: u32, node: u32) -> u32 {
    unsafe {
        let original: unsafe extern "C" fn(u32, u32) -> u32 =
            core::mem::transmute(ORIGINAL_ADVANCE);
        let result = original(generator, node);
        if result == 1
            && let Some(sample) = wide::Sample::new(read(generator, 52), node)
        {
            // A6B3C0 and A9A280 write absolute angle/scale keys on the
            // active side of the double buffer. Never integrate old noise.
            let lane = node + ((read::<u32>(node, 12) >> 20) & 16);
            let spin = sample.deviation(1);
            let growth = sample.deviation(2);
            let scale = read::<[f32; 3]>(lane, 208);
            let angles = read::<[f32; 3]>(lane, 96);
            for i in 0..3 {
                ((lane + 96) as *mut f32).add(i).write(angles[i] + spin[i]);
                if scale[i] != 0. {
                    ((lane + 208) as *mut f32)
                        .add(i)
                        .write((scale[i] + growth[i]).max(0.));
                }
            }
        }
        result
    }
}

// C90380 takes the first four words in r0-r3, six more on the stack,
// and a specular multiplier in s0.
#[repr(C)]
#[derive(Clone, Copy)]
struct DrawArgs {
    effect: u32,
    context: u32,
    mesh: u32,
    transform: u32,
    color: u32,
    light_gain: u32,
    particle: u32,
    volume: u32,
    uv: u32,
    mode: u32,
}

const _: () =
    assert!(core::mem::offset_of!(DrawArgs, color) == 16 && core::mem::size_of::<DrawArgs>() == 40);

core::arch::global_asm!(
    ".syntax unified",
    ".arm",
    ".fpu vfpv3",
    ".text",
    ".align 2",
    ".global frontier_model_submit",
    ".hidden frontier_model_submit",
    ".hidden frontier_model_packet",
    ".type frontier_model_submit,%function",
    "frontier_model_submit:",
    "push {r0-r4,lr}",
    "mov r0,sp",
    "mov r1,lr",
    "vmov r2,s0",
    "bl frontier_model_packet",
    "add sp,sp,#20",
    "pop {pc}",
    ".global frontier_call_model",
    ".hidden frontier_call_model",
    ".type frontier_call_model,%function",
    "frontier_call_model:",
    "push {r4-r6,lr}",
    "sub sp,sp,#24",
    "mov r6,r0",
    "mov r5,r1",
    "vmov s0,r2",
    "add ip,r6,#16",
    "ldmia ip!,{r0-r3}",
    "stmia sp,{r0-r3}",
    "ldmia ip,{r0,r1}",
    "strd r0,r1,[sp,#16]",
    "ldmia r6,{r0-r3}",
    "blx r5",
    "add sp,sp,#24",
    "pop {r4-r6,pc}",
    options(raw),
);

unsafe extern "C" {
    fn frontier_model_submit();
    fn frontier_call_model(args: *const DrawArgs, original: *const c_void, specular: u32) -> u32;
}

fn face_camera_along_z(matrix: &mut [[f32; 4]; 4], eye: [f32; 4]) {
    let cross =
        |[x, y, z]: [f32; 3], [a, b, c]: [f32; 3]| [y * c - z * b, z * a - x * c, x * b - y * a];
    let length = |[x, y, z]: [f32; 3]| libm::sqrtf(x * x + y * y + z * z);
    let xyz = |[x, y, z, _]: [f32; 4]| [x, y, z];
    let forward = xyz(matrix[2]);
    let axis_length = length(forward);
    if axis_length <= 0. || !axis_length.is_finite() {
        return;
    }
    let axis = forward.map(|v| v / axis_length);
    let sight = core::array::from_fn(|i| eye[i] - matrix[3][i]);
    let side = cross(sight, axis);
    let side_length = length(side);
    if side_length <= 0.01 || !side_length.is_finite() {
        return;
    }
    // Vita 8171A364 rotates the XZ plane around its longitudinal axis.
    let side_axis = side.map(|v| v / side_length);
    let normal_axis = cross(axis, side_axis);
    for (basis, direction) in matrix[..2].iter_mut().zip([side_axis, normal_axis]) {
        let scale = length(xyz(*basis));
        for (component, value) in basis[..3].iter_mut().zip(direction) {
            *component = value * scale;
        }
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn frontier_model_packet(
    saved: *const u32,
    return_address: u32,
    specular: u32,
) -> u32 {
    unsafe {
        // The entry stub pushes r0-r4 and lr below the original stack.
        let stack = saved.add(6);
        let [effect, context, mesh, transform] = saved.cast::<[u32; 4]>().read();
        let [color, light_gain, particle, volume, uv, mode] = stack.cast::<[u32; 6]>().read();
        let mut args = DrawArgs {
            effect,
            context,
            mesh,
            transform,
            color,
            light_gain,
            particle,
            volume,
            uv,
            mode,
        };
        let submit = |args: &DrawArgs| frontier_call_model(args, ORIGINAL_SUBMIT, specular);
        let base = GAME_TEXT;
        if !MODEL_DRAW_RETURNS.contains(&return_address.wrapping_sub(base)) {
            return submit(&args);
        }
        // A956D8 saves the generator at sp+0x44 in all four submit branches.
        let generator = *stack.add(0x44 / 4);
        let params: u32 = read(generator, 52);
        if !matches(params) {
            return submit(&args);
        }

        let main_pass = read::<u32>(context, 360) & 0x2080000 == 0;
        let blend = read::<u16>(args.particle, 0) >> 5;
        let frontier_draw = read::<[u8; 3]>(params, 136) == *b"FZF";
        let shading = if frontier_draw {
            read::<u8>(params, 119)
        } else {
            0
        };
        // 81013748 replaces the shared RGBA constant before the shader gain.
        // Material opacity, vertex colour and atlas alpha remain independent.
        let color: u32 = if shading & FIXED_TINT != 0 {
            u32::MAX
        } else {
            read(args.color, 0)
        };
        let color = if main_pass && matches!(blend, 0 | 1) {
            // Match the 0.7 RGB gain in FZ HD's particle shader (0x37).
            // B007FC maps these selectors to additive and alpha blending.
            let [r, g, b, alpha] = color.to_le_bytes();
            let scale = |channel: u8| ((7 * u16::from(channel) + 5) / 10) as u8;
            u32::from_le_bytes([scale(r), scale(g), scale(b), alpha])
        } else {
            color
        };
        args.color = (&raw const color) as u32;

        if !frontier_draw {
            return submit(&args);
        }
        let mut matrix: [[f32; 4]; 4] = read(args.transform, 0);
        args.transform = (&raw const matrix) as u32;
        let draw_flags: u8 = read(params, 139);
        // A9958C stores the sampled scale at node+224. C90380 receives
        // node+24. Before this mesh becomes active, skip the zero-scale
        // submission entirely, including both depth samples.
        if draw_flags & MESH_WINDOW != 0 && read::<[f32; 3]>(particle, 200) == [0.; 3] {
            return 0;
        }
        // Apply displacement to this packet only. GU already integrates
        // the mean path (including gravity) and owns the live anchor.
        if let Some(sample) = wide::Sample::new(params, particle - 24) {
            let offset = sample.deviation(0);
            for (component, delta) in matrix[3][..3].iter_mut().zip(offset) {
                *component += delta;
            }
        }
        let has_view = read::<u32>(context, 0xd7c) & !15 != 0;
        let camera: unsafe extern "C" fn(u32) -> *const [[f32; 4]; 4] =
            core::mem::transmute(base + 0x885824);
        if draw_flags & FACE_CAMERA_ALONG_Z != 0 && has_view {
            face_camera_along_z(&mut matrix, (*camera(context))[3]);
        }
        if draw_flags & CAMERA_DEPTH_ALONG_VIEW != 0 && has_view {
            let offset: f32 = read(params, 272);
            let depth = (*camera(context))[2];
            for (position, direction) in matrix[3][..3].iter_mut().zip(depth) {
                *position += direction * offset;
            }
        }
        for (axis, basis) in matrix[..2].iter_mut().enumerate() {
            // C90380 receives the particle at +24. Reuse the fixed scale
            // samples A9958C stores at particle +272 and +276.
            // Shared scale must not correlate the two mirror decisions.
            // The native colour variate is unused by the equal RGBA endpoints.
            let mirror = if read::<[u8; 3]>(params, 116) == *b"FZR" {
                read::<u16>(particle, 234) & (1 << axis) != 0
            } else {
                read::<f32>(particle, 248 + 4 * axis as u32) >= 0.5
            };
            if draw_flags & (1 << axis) != 0 && mirror {
                for component in basis {
                    // MHGURecomp's plugin interpreter rejects NEON VNEG.F32.
                    let mut bits = component.to_bits();
                    core::arch::asm!(
                        "eor {bits}, {bits}, #0x80000000",
                        bits = inout(reg) bits,
                        options(pure, nomem, nostack, preserves_flags),
                    );
                    *component = f32::from_bits(bits);
                }
            }
        }

        if !main_pass {
            return submit(&args);
        }
        if matches!((shading >> 2) & 3, 1 | 3) {
            return light::draw(args, &matrix, params, shading, specular);
        }
        draw_main(args, params, specular)
    }
}

unsafe fn draw_main(mut args: DrawArgs, params: u32, specular: u32) -> u32 {
    unsafe {
        let submit = |args: &DrawArgs| frontier_call_model(args, ORIGINAL_SUBMIT, specular);
        let DrawArgs {
            context, particle, ..
        } = args;
        let has_view = read::<u32>(context, 0xd7c) & !15 != 0;
        let draw_flags: u8 = read(params, 139);
        let color: u32 = read(args.color, 0);
        let threshold: f32 = read(params, 140);
        let soft = threshold > 0. && threshold.is_finite();
        let alpha = color >> 24;
        let mut flags: [u32; 2] = read(particle, 0);
        if draw_flags & NO_FOG != 0 {
            // C90B50 passes zero to BD3C2C, disabling FFog and FFogVTF.
            flags[1] |= GU_NO_FOG;
        }
        let test_only = soft || draw_flags & NO_DEPTH_WRITE != 0;
        if test_only {
            flags[1] &= !GU_DEPTH_BITS;
        }
        args.particle = flags.as_ptr() as u32;
        if soft && has_view {
            // C90B50 binds tDepthMap from the active render targets. Its
            // eighth argument is the integer fTransparencyVolume range.
            let targets = read::<u32>(context, 480);
            if targets != 0 && read::<u32>(targets, 640) != 0 {
                args.volume = (threshold * FZ_DEPTH_RANGE + 0.5) as u32;
                args.volume = args.volume.max(1);
                return submit(&args);
            }
        }
        if !soft || alpha == 0 || !has_view || draw_flags & SINGLE_FALLBACK != 0 {
            if test_only && alpha == 255 && args.volume == 0 {
                // Opaque vertex alpha can still sample a transparent texture.
                // C90B50 otherwise forces DSZTestWrite before decoding flags.
                // Scope GU's translucent sort category to this one command.
                let sort = (context + 356) as *mut u32;
                let saved = sort.read();
                if !matches!(saved & 31, 15 | 17) {
                    sort.write((saved & !31) | 17);
                    let result = submit(&args);
                    sort.write(saved);
                    return result;
                }
            }
            return submit(&args);
        }

        let base = GAME_TEXT;
        let camera: unsafe extern "C" fn(u32) -> *const [[f32; 4]; 4] =
            core::mem::transmute(base + 0x885824);
        let view: unsafe extern "C" fn(u32) -> *const [[f32; 4]; 4] =
            core::mem::transmute(base + 0x885804);
        let view = &*view(context);
        let eye = (*camera(context))[3];
        let mut matrix: [[f32; 4]; 4] = read(args.transform, 0);
        args.transform = (&raw const matrix) as u32;
        let depth = -(matrix[3][0] * view[0][2]
            + matrix[3][1] * view[1][2]
            + matrix[3][2] * view[2][2]
            + view[3][2]);
        if !depth.is_finite() || depth < 1. {
            return submit(&args);
        }

        let fade_scale = (threshold * FZ_DEPTH_RANGE) / depth;
        if !fade_scale.is_finite() {
            return submit(&args);
        }
        let original = matrix;
        let blend = read::<u16>(particle, 0) >> 5;
        let [near_alpha, far_alpha] = super::fade::split(alpha as u8, blend);
        let mut result = 0;
        for (fraction, part) in [(0.25, near_alpha), (0.75, far_alpha)] {
            if part == 0 {
                continue;
            }
            // Test at the midpoints of the FZ fade range. Scaling about
            // the eye keeps the projected footprint the same for both samples.
            let scale = 1. + fraction * fade_scale;
            for (basis, old) in matrix[..3].iter_mut().zip(&original[..3]) {
                for (component, value) in basis[..3].iter_mut().zip(old) {
                    *component = *value * scale;
                }
            }
            for axis in 0..3 {
                matrix[3][axis] = eye[axis] + (original[3][axis] - eye[axis]) * scale;
            }
            let color = (color & 0x00ff_ffff) | (u32::from(part) << 24);
            args.color = (&raw const color) as u32;
            result = submit(&args);
        }
        result
    }
}

unsafe extern "C" fn draw(
    native: DrawModel,
    generator: u32,
    params: u32,
    context: u32,
    gain: u32,
) -> u32 {
    unsafe {
        crate::trail::draw_bound(generator, (params + MODEL_PATH) as *const u8, || {
            native(generator, context, gain)
        })
    }
}

/// Install the shared provider once, after the GU model-particle service.
pub fn install() {
    static RENDERER: ModelRenderer = ModelRenderer { matches, draw };
    if !mhgu_sdk::service::on_game_thread() || !unsafe { crate::trail::install() } {
        return;
    }
    if !particle::bind_model(&RENDERER) {
        return;
    }
    unsafe {
        let base = forge_sys::mem::forge_mem_getMainTextAddr();
        GAME_TEXT = base;
        forge_sys::hook::forge_hook_create(
            (base + ADVANCE) as *const _,
            advance as *const _,
            &raw mut ORIGINAL_ADVANCE,
        );
        forge_sys::hook::forge_hook_create(
            (base + BIRTH) as *const _,
            birth as *const _,
            &raw mut ORIGINAL_BIRTH,
        );
        forge_sys::hook::forge_hook_create(
            (base + SUBMIT) as *const _,
            frontier_model_submit as *const _,
            &raw mut ORIGINAL_SUBMIT,
        );
    }
}
