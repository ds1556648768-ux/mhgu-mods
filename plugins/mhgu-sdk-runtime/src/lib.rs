#![cfg_attr(all(target_arch = "arm", target_endian = "little"), no_std)]
extern crate alloc;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
mod bgm;
#[cfg(any(test, all(target_arch = "arm", target_endian = "little")))]
mod equipment;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
mod gather;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
mod ground_hold;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
mod gu;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
mod hunter_interaction;
#[cfg(any(test, all(target_arch = "arm", target_endian = "little")))]
mod item;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
mod monster;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
mod monster_ailments;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
mod monster_native;
#[cfg(any(test, all(target_arch = "arm", target_endian = "little")))]
mod monster_rewards;
#[cfg(any(test, all(target_arch = "arm", target_endian = "little")))]
mod quest;
#[cfg(any(test, all(target_arch = "arm", target_endian = "little")))]
mod save;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
mod species;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
mod stage;

#[cfg(all(target_arch = "arm", target_endian = "little"))]
mod shortcuts;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
mod weapon;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
mod world_contact;

#[cfg(all(target_arch = "arm", target_endian = "little"))]
// Forge 1.5 generates a safe extern handler that dereferences its ABI argument.
#[allow(clippy::not_unsafe_ptr_arg_deref)]
mod entry {
    use super::{equipment, ground_hold, item, monster, save, shortcuts, weapon, world_contact};

    #[forge::entry]
    fn start() {
        let base = forge::mem::text_addr();
        shortcuts::install(base);
        if weapon::install(base) {
            equipment::install_inventory(base);
        }
        save::install(base);
        world_contact::install(base);
        ground_hold::install(base);
        crate::hunter_interaction::install();
        crate::quest::install();
        crate::stage::install();
        crate::bgm::install();
        crate::gather::install();
        crate::species::install();
        monster::install(base);
        crate::monster_rewards::install();
        item::install(base);
        equipment::install(base);
        unsafe {
            if mhgu_sdk::scene::publish() {
                mhgu_sdk::scene::finish_startup();
            }
            mhgu_sdk::weapon::style::registry::finish_startup();
            mhgu_sdk::stage::finish_startup();
            mhgu_sdk::item::finish_startup();
        }
        item::scan_romfs();
        unsafe {
            mhgu_sdk::monster::finish_startup();
            mhgu_sdk::equipment_effect::finish_startup();
        }
        crate::monster_rewards::scan_romfs();
        equipment::scan_romfs();
        crate::quest::scan_romfs();
    }
}
