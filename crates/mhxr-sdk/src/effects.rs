//! Preserve GU's stage render state around native XR model particles.
use mhgu_sdk::particle::{self, DrawModel, ModelRenderer};

unsafe extern "C" fn matches(params: u32) -> bool {
    unsafe { particle::model_path_starts_with(params, b"effect\\xr_") }
}

unsafe extern "C" fn draw(
    native: DrawModel,
    generator: u32,
    _: u32,
    context: u32,
    gain: u32,
) -> u32 {
    unsafe { native(generator, context, gain) }
}

pub(crate) fn install() -> bool {
    static RENDERER: ModelRenderer = ModelRenderer { matches, draw };
    particle::bind_model(&RENDERER)
}
