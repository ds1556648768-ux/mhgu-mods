//! Start GU's hurt-row traversal at the selected overlap. The BDD, expanded
//! volumes and attack shape are shared by every contact and remain read-only.
use core::sync::atomic::{AtomicBool, Ordering};
use mhgu_sdk::combat::collision::hurt;

pub(super) fn enable() {
    static INSTALLED: AtomicBool = AtomicBool::new(false);
    if !INSTALLED.swap(true, Ordering::AcqRel) {
        unsafe {
            forge::sys::hook::forge_hook_create(
                (forge::mem::text_addr() + 0x16c2f4) as _,
                begin_rows as _,
                core::ptr::null_mut(),
            );
        }
    }
}

// 16C2F4 follows GU's copy of the current attack shape to the stack. The
// normal path replays both displaced words and the native empty-table test.
// For a preselected row update both r7 (44-byte BDD row) and r9 (volume
// index). 16C308 is also the loop back edge and must remain untouched.
#[unsafe(naked)]
unsafe extern "C" fn begin_rows() {
    core::arch::naked_asm!(
        "mov r0,r6",
        "mov r1,r4",
        "mov r2,r5",
        "add r3,sp,#0x130",
        "bl {select}",
        "mov ip,r0",
        "cmp r1,#0",
        "movne r9,r1",
        "movne r2,#44",
        "mlane r7,r1,r2,r7",
        "movw r1,#0xffff",
        "ldrh r0,[r7]",
        "bx ip",
        select = sym select,
    );
}

unsafe extern "C" fn select(manager: u32, hit: u32, target: u32, sphere: *mut [f32; 3]) -> u64 {
    let base = forge::mem::text_addr();
    let Some((index, point)) = hurt::first_hurt_row(manager, hit, target) else {
        return u64::from(base + 0x16c2fc);
    };
    if let Some(point) = point {
        // Explicitly targeted spheres only. Ordinary priorities keep GU's xyz.
        unsafe { sphere.write(point) };
    }
    let resume = if index == 0 { 0x16c2fc } else { 0x16c308 };
    u64::from(base + resume) | (u64::from(index) << 32)
}
