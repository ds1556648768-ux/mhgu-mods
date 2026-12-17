//! The smithy and shop check (u16)(id - 1) against the retail maximum before
//! asking sItemData for a row. Keep the real ID for all subsequent GU calls.
use super::runtime::{placeholder, registered};
use core::ffi::c_void;
use mhgu_sdk::item::NATIVE_ITEM_COUNT;

extern "C" fn range_index<const SITE: u32>(index: u32) -> u64 {
    let index = index as u16;
    let id = index.wrapping_add(1);
    // 6FA3D8 reads the four fixed ingredients at owner + 10472 in both
    // detail modes. Category choices, scrap and shop rows require real data.
    let ingredient = matches!(SITE, 0x6fa514 | 0x6fa800);
    let compared = if id >= NATIVE_ITEM_COUNT && (registered(id) || (ingredient && placeholder(id)))
    {
        0
    } else {
        index
    };
    (u64::from(forge::mem::text_addr() + SITE + 8) << 32) | u64::from(compared)
}

// Replace the UXTH and the following instruction. All sites have the
// decremented index in r0; the original item ID is held in another register.
// Restore the live registers before setting GU's flags and resuming its branch.
macro_rules! range_hook {
    ($name:ident, $($finish:literal),+) => {
        #[unsafe(naked)]
        unsafe extern "C" fn $name<const SITE: u32>() {
            core::arch::naked_asm!(
                "sub sp, sp, #4",
                "push {{r1-r3, ip, lr}}",
                "bl {index}",
                "str r1, [sp, #20]",
                "pop {{r1-r3, ip, lr}}",
                $($finish,)+
                "pop {{pc}}",
                index = sym range_index::<SITE>,
            )
        }
    };
}
range_hook!(compare_r2, "cmp r0, r2");
range_hook!(compare_r1, "cmp r0, r1");
range_hook!(selected_material, "mov r2, r0", "mov r0, #0");

pub(super) fn install(base: u32) {
    macro_rules! bind {
        ($hook:ident, $($site:literal),+) => {
            $(unsafe {
                forge::sys::hook::forge_hook_create(
                    (base + $site) as *const c_void,
                    $hook::<$site> as *const c_void,
                    core::ptr::null_mut(),
                );
            })+
        };
    }
    // Production/upgrade selection, material details, recipe and scrap rows.
    bind!(compare_r2, 0x6f3e04, 0x6f9114, 0x6fa514, 0x6fa800, 0x6fba38);
    bind!(selected_material, 0x6fcf18);
    bind!(compare_r2, 0x6fd03c, 0x6fd0f4, 0x6fd1b0, 0x7054f4, 0x709478);
    // Shop listing, payment, price display and quantity confirmation.
    bind!(compare_r2, 0x72f2bc);
    bind!(compare_r1, 0x72f8a0, 0x72fa38, 0x72fbf8);
}
