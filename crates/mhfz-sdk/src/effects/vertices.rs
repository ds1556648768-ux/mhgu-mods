//! GU vertex buffers for transient Frontier model and trail draws.
use crate::sync::Shared;

pub(crate) unsafe fn allocate(size: u32) -> Option<u32> {
    unsafe {
        let base = forge_sys::mem::forge_mem_getMainTextAddr();
        let alloc: unsafe extern "C" fn(u32, u32) -> u32 = core::mem::transmute(base + 0xb0b26c);
        let init: unsafe extern "C" fn(u32, u32, u32, u32) -> u32 =
            core::mem::transmute(base + 0xb0b2a8);
        let object = alloc(120, 16);
        if object == 0 {
            return None;
        }
        let buffer = init(object, size, 0, 0);
        (buffer != 0).then_some(buffer)
    }
}

#[derive(Clone, Copy)]
struct Page {
    buffer: u32,
    capacity: u32,
    end: u32,
    frame: u32,
}

// A dedicated pool avoids consuming GU's own 2 MiB transient geometry
// budget (3DE7C4). Reserve larger pages only for meshes that need them.
const PAGE_BYTES: u32 = 64 * 1024;
const BUDGET: u32 = 2 * 1024 * 1024;
const MAX_PAGES: usize = (BUDGET / PAGE_BYTES) as usize;
const EMPTY: Page = Page {
    buffer: 0,
    capacity: 0,
    end: 0,
    frame: 0,
};
static PAGES: Shared<[Page; MAX_PAGES]> = Shared::new([EMPTY; MAX_PAGES]);

pub(super) unsafe fn reserve(bytes: u32) -> Option<(u32, u32)> {
    if bytes == 0 || bytes > BUDGET {
        return None;
    }
    PAGES.with(|pages| unsafe {
        // C90B50 stamps the buffer with the sum of these counters. Reserve
        // before releasing the lock, even if GU has yet to queue the draw.
        let base = forge_sys::mem::forge_mem_getMainTextAddr();
        let retired = ((base + 0x2124120) as *const u32).read_volatile();
        let frame = retired.wrapping_add(((base + 0x2124124) as *const u32).read_volatile());
        let size = bytes.next_multiple_of(16);
        let finished = |stamp| retired.wrapping_sub(stamp) as i32 > 0;
        let mut budget = BUDGET;
        let mut reusable = None;
        for page in pages {
            if page.buffer == 0 {
                if reusable.is_some() {
                    break;
                }
                let capacity = size.max(PAGE_BYTES);
                if budget < capacity {
                    return None;
                }
                page.buffer = allocate(capacity)?;
                page.capacity = capacity;
                reusable = Some(page);
                break;
            }
            budget -= page.capacity;
            if page.frame == frame && page.end + size <= page.capacity {
                let offset = page.end;
                page.end += size;
                return Some((page.buffer, offset));
            }
            if reusable.is_none()
                && page.capacity >= size
                && finished(page.frame)
                && finished(((page.buffer + 4) as *const u32).read_volatile())
            {
                reusable = Some(page);
            }
        }
        let page = reusable?;
        page.frame = frame;
        page.end = size;
        Some((page.buffer, 0))
    })
}
