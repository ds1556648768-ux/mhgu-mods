//! Private resources for equipment using GU's built-in equipment effect templates.
#![cfg(all(target_arch = "arm", target_endian = "little"))]
#![no_std]

use mhgu_sdk::{archive, equipment};

#[allow(clippy::not_unsafe_ptr_arg_deref)]
#[forge::entry]
fn main() {
    equipment::when_ready(register);
}

extern "C" fn register() {
    if !archive::bind(archive::Route {
        namespace: c"frontier_relics",
        archive: cr"arc\frontier\relics",
        dependency: None,
    }) {
        forge::log::prelude::warn!("Frontier equipment archive registration failed");
        return;
    }
    mhfz_sdk::effects::model::install();
}
