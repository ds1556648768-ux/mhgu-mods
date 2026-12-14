//! Process-wide sItemGather slot lifetimes. GU masks the native ID to 15 bits.
use crate::gu::read;
use core::sync::atomic::{AtomicBool, Ordering};
use mhgu_sdk::{
    monster::world::{GatherNodeService, publish_gather},
    service::on_game_thread,
    sync::Shared,
};

struct Pool {
    manager: u32,
    base: u32,
    next: u64,
    slots: [u64; 128],
}

static POOL: Shared<Pool> = Shared::new(Pool {
    manager: 0,
    base: 0,
    next: 0,
    slots: [0; 128],
});

impl Pool {
    fn slot(&self, node: u32) -> Option<usize> {
        let offset = node.checked_sub(self.base)?;
        (self.base != 0 && offset < 0x4000 && offset % 128 == 0).then_some((offset / 128) as usize)
    }

    fn renew(&mut self, node: u32) {
        if let Some(i) = self.slot(node) {
            self.next = self.next.wrapping_add(1).max(1);
            self.slots[i] = self.next;
        }
    }
}

fn invalidate(node: u32) {
    POOL.with(|pool| {
        if let Some(i) = pool.slot(node) {
            pool.slots[i] = 0;
        }
    });
}

// Inline allocators (31AA6C, 31AEE8, 31B454), repopulation (31A4F4) and teardown
// (31A198, even after the singleton is cleared) all reset each affected slot here.
#[forge::hook(offset = 0x3186d4)]
unsafe fn reset_node(node: u32) -> u32 {
    // Reserve a new stamp before GU makes the slot reusable. A bare reset
    // does not expose this stamp until an allocator sets the occupied bit.
    POOL.with(|pool| pool.renew(node));
    original!(node)
}

#[forge::hook(offset = 0x31b6e0)]
unsafe fn alloc_node(manager: u32, kind: u32) -> u32 {
    let node = original!(manager, kind);
    if node != 0 {
        let base = unsafe { read::<u32>(manager, 36) };
        POOL.with(|pool| {
            if pool.manager != manager || pool.base != base {
                pool.manager = manager;
                pool.base = base;
                pool.slots.fill(0);
            }
            // The first allocation after a pool change was not tracked at reset.
            if pool.slot(node).is_some_and(|i| pool.slots[i] == 0) {
                pool.renew(node);
            }
        });
    }
    node
}

#[forge::hook(offset = 0x31aaf4)]
unsafe fn remove_node(manager: u32, node: u32) -> u32 {
    invalidate(node);
    original!(manager, node)
}

// Area changes and eviction can unlink a node inline, then release its effect.
// GU also calls this for live nodes, so only invalidate a freed slot.
#[forge::hook(offset = 0x319408)]
unsafe fn release_effect(node: u32, mode: u32) -> u32 {
    if unsafe { read::<u8>(node, 112) } & 1 == 0 {
        invalidate(node);
    }
    original!(node, mode)
}

extern "C" fn enable() -> bool {
    static ENABLED: AtomicBool = AtomicBool::new(false);
    if !on_game_thread() {
        return false;
    }
    if !ENABLED.swap(true, Ordering::AcqRel) {
        let base = forge::mem::text_addr();
        forge::install_hook!(base, reset_node);
        forge::install_hook!(base, release_effect);
        forge::install_hook!(base, remove_node);
        forge::install_hook!(base, alloc_node);
    }
    true
}

extern "C" fn generation(manager: u32, node: u32) -> u64 {
    if !on_game_thread()
        || manager == 0
        || manager != unsafe { read::<u32>(forge::mem::text_addr(), 0x1889ec0) }
    {
        return 0;
    }
    let base = unsafe { read::<u32>(manager, 36) };
    POOL.with(|pool| {
        if manager != pool.manager || base != pool.base {
            return 0;
        }
        let Some(i) = pool.slot(node) else { return 0 };
        if unsafe { read::<u8>(node, 112) } & 1 == 0 {
            return 0;
        }
        pool.slots[i]
    })
}

pub(crate) fn install() {
    static SERVICE: GatherNodeService = GatherNodeService { enable, generation };
    unsafe { publish_gather(&SERVICE) };
}
