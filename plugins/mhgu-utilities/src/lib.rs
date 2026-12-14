#![cfg_attr(all(target_arch = "arm", target_endian = "little"), no_std)]
extern crate alloc;

#[cfg(any(test, all(target_arch = "arm", target_endian = "little")))]
mod damage_numbers;

#[cfg(all(target_arch = "arm", target_endian = "little"))]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
mod entry {
    use super::damage_numbers;
    use forge::{imgui, sys::imgui::ImGuiTreeNodeFlags};

    #[forge::entry]
    fn start() {
        damage_numbers::publish();
        mhgu_sdk::scene::when_ready(ready);
    }

    extern "C" fn ready() {
        damage_numbers::subscribe();
    }

    #[forge::imgui_render]
    fn settings() {
        if imgui::tree_node_ex(c"MHGU Utilities", ImGuiTreeNodeFlags::Framed) {
            damage_numbers::settings();
            imgui::tree_pop();
        }
    }

    #[forge::imgui_free_render]
    fn overlay() {
        damage_numbers::draw();
    }
}
