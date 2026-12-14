//! Native particle drawing and release dispatch.
use super::Subscribers;
use alloc::{boxed::Box, vec::Vec};
use core::{
    cell::UnsafeCell,
    ffi::c_void,
    ptr,
    sync::atomic::{AtomicPtr, AtomicU32, Ordering},
};
use mhgu_sdk::particle::{self, DrawModel, ModelRenderer, OnRelease};

const STATE_STACK_DEPTH_OFFSET: u32 = 0x308e4;
const STATE_STACK_CAPACITY: u32 = 5;
const LIVE_BINDINGS_OFFSET: u32 = 0xac;
const FIXED_STATE_BYTES: usize = 344;
const BINDING_BYTES: usize = 8;
const MAX_BINDINGS: u32 = 4096;
const FULL_STATE: u32 = 1;
const MAX_CONTEXTS: usize = 16;

struct Renderer {
    api: &'static ModelRenderer,
    next: *mut Renderer,
}
static RENDERERS: AtomicPtr<Renderer> = AtomicPtr::new(ptr::null_mut());
static mut ORIGINAL_DRAW: *const c_void = ptr::null();

struct BatchSlot {
    renderer: *const ModelRenderer,
    snapshot_active: bool,
    used_stack: bool,
    overflow: Vec<u8>,
}

impl BatchSlot {
    const fn new() -> Self {
        Self {
            renderer: ptr::null(),
            snapshot_active: false,
            used_stack: false,
            overflow: Vec::new(),
        }
    }
}

struct BatchTable {
    owners: [AtomicU32; MAX_CONTEXTS],
    slots: [UnsafeCell<BatchSlot>; MAX_CONTEXTS],
}

// Each non-zero `owners[i]` uniquely binds slot `i` to the thread currently
// driving that GU `rRenderContext` until `release_slot` stores `0`.
unsafe impl Sync for BatchTable {}

static BATCHES: BatchTable = BatchTable {
    owners: [const { AtomicU32::new(0) }; MAX_CONTEXTS],
    slots: [const { UnsafeCell::new(BatchSlot::new()) }; MAX_CONTEXTS],
};

unsafe extern "C" fn bind_model(api: *const ModelRenderer) {
    let Some(api) = (unsafe { api.as_ref() }) else {
        return;
    };
    // Forge serializes registrations. Render callbacks only borrow the
    // published nodes, which stay resident until the process exits.
    let next = RENDERERS.load(Ordering::Acquire);
    let renderer = Box::new(Renderer { api, next });
    RENDERERS.store(Box::into_raw(renderer), Ordering::Release);
}

unsafe fn renderer(params: u32) -> Option<&'static ModelRenderer> {
    if params == 0 {
        return None;
    }
    let mut node = RENDERERS.load(Ordering::Acquire);
    while let Some(renderer) = unsafe { node.as_ref() } {
        if unsafe { (renderer.api.matches)(params) } {
            return Some(renderer.api);
        }
        node = renderer.next;
    }
    None
}

unsafe fn read<T: Copy>(address: u32, offset: u32) -> T {
    unsafe { ((address + offset) as *const T).read_unaligned() }
}

unsafe fn write<T>(address: u32, offset: u32, value: T) {
    unsafe { ((address + offset) as *mut T).write_unaligned(value) };
}

fn find_slot(context: u32) -> Option<usize> {
    (0..MAX_CONTEXTS).find(|&i| BATCHES.owners[i].load(Ordering::Acquire) == context)
}

fn acquire_slot(context: u32) -> Option<usize> {
    if context == 0 {
        return None;
    }
    if let Some(i) = find_slot(context) {
        return Some(i);
    }
    for i in 0..MAX_CONTEXTS {
        if BATCHES.owners[i]
            .compare_exchange(0, context, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            let slot = unsafe { &mut *BATCHES.slots[i].get() };
            slot.renderer = ptr::null();
            slot.snapshot_active = false;
            slot.used_stack = false;
            return Some(i);
        }
    }
    None
}

unsafe fn copy_live_to_overflow(overflow: &mut Vec<u8>, context: u32, length: usize) -> bool {
    if overflow.capacity() < length {
        overflow.clear();
        if overflow.try_reserve_exact(length).is_err() {
            return false;
        }
    }
    let live = (context + LIVE_BINDINGS_OFFSET) as *const u8;
    let saved = overflow.as_mut_ptr();
    unsafe {
        ptr::copy_nonoverlapping(live, saved, length);
        overflow.set_len(length);
    }
    true
}

unsafe fn capture_full_state(slot: &mut BatchSlot, context: u32, base: u32) -> bool {
    let depth = unsafe { read::<u32>(context, STATE_STACK_DEPTH_OFFSET) };
    if depth > STATE_STACK_CAPACITY {
        return false;
    }
    if depth == STATE_STACK_CAPACITY {
        let binding_count = unsafe { read::<u32>(context, 4) };
        if binding_count > MAX_BINDINGS {
            return false;
        }
        let length = FIXED_STATE_BYTES + BINDING_BYTES * binding_count as usize;
        if unsafe { !copy_live_to_overflow(&mut slot.overflow, context, length) } {
            return false;
        }
        slot.used_stack = false;
        slot.snapshot_active = true;
        return true;
    }
    unsafe {
        let save_state: unsafe extern "C" fn(u32, u32) -> u32 =
            core::mem::transmute(base + 0x87a7ac);
        save_state(context, FULL_STATE);
    }
    slot.used_stack = true;
    slot.snapshot_active = true;
    true
}

unsafe fn flush_batch(context: u32, base: u32) {
    let Some(i) = find_slot(context) else {
        return;
    };
    let slot = unsafe { &mut *BATCHES.slots[i].get() };
    if slot.snapshot_active {
        if slot.used_stack {
            unsafe {
                let restore_state: unsafe extern "C" fn(u32, u32) =
                    core::mem::transmute(base + 0x87b778);
                restore_state(context, FULL_STATE);
            }
        } else {
            unsafe {
                ptr::copy_nonoverlapping(
                    slot.overflow.as_ptr(),
                    (context + LIVE_BINDINGS_OFFSET) as *mut u8,
                    slot.overflow.len(),
                );
            }
        }
        slot.snapshot_active = false;
    }
    slot.used_stack = false;
    slot.renderer = ptr::null();
    BATCHES.owners[i].store(0, Ordering::Release);
}

unsafe fn unit_batch_renderer(unit: u32, base: u32) -> Option<*const ModelRenderer> {
    if unit == 0 {
        return None;
    }
    let vtable: u32 = unsafe { read(unit, 0) };
    if vtable == 0 || unsafe { read::<u32>(vtable, 48) } != base + 0x9ba5b0 {
        return None;
    }
    let mut generator = unsafe { read::<u32>(unit, 496) };
    let mut target: Option<*const ModelRenderer> = None;
    while generator != 0 {
        if unsafe { read::<u8>(generator, 70) } != 5 {
            return None;
        }
        let params: u32 = unsafe { read(generator, 52) };
        let r = unsafe { renderer(params) }? as *const ModelRenderer;
        match target {
            None => target = Some(r),
            Some(prev) if ptr::eq(prev, r) => {}
            Some(_) => return None,
        }
        generator = unsafe { read::<u32>(generator, 12) };
    }
    target
}

unsafe fn draw_unit_batched(unit: u32, context: u32, base: u32) {
    if let Some(target) = unsafe { unit_batch_renderer(unit, base) } {
        if let Some(i) = acquire_slot(context) {
            let slot = unsafe { &mut *BATCHES.slots[i].get() };
            if slot.snapshot_active && !ptr::eq(slot.renderer, target) {
                unsafe { flush_batch(context, base) };
                if let Some(reacquired) = acquire_slot(context) {
                    unsafe { (*BATCHES.slots[reacquired].get()).renderer = target };
                }
            } else {
                slot.renderer = target;
            }
        }
    } else {
        unsafe { flush_batch(context, base) };
    }
    unsafe {
        let vtable: u32 = read(unit, 0);
        let draw_unit: unsafe extern "C" fn(u32, u32) = core::mem::transmute(read::<u32>(vtable, 48));
        draw_unit(unit, context);
    }
}

extern "C" fn trampoline_unit_draw(unit: u32, context: u32) {
    let base = forge::mem::text_addr();
    unsafe { draw_unit_batched(unit, context, base) };
}

unsafe extern "C" fn draw_model(generator: u32, context: u32, gain: u32) -> u32 {
    unsafe {
        let native: DrawModel = core::mem::transmute(ORIGINAL_DRAW);
        let base = forge::mem::text_addr();
        if read::<u32>(generator, 176) == 0 {
            return native(generator, context, gain);
        }
        if read::<u8>(generator, 70) != 5 {
            flush_batch(context, base);
            return native(generator, context, gain);
        }
        let params: u32 = read(generator, 52);
        let Some(renderer) = renderer(params) else {
            flush_batch(context, base);
            return native(generator, context, gain);
        };

        let draw = || (renderer.draw)(native, generator, params, context, gain);
        if let Some(i) = find_slot(context) {
            let slot = &mut *BATCHES.slots[i].get();
            if ptr::eq(slot.renderer, renderer as *const ModelRenderer) {
                if !slot.snapshot_active && !capture_full_state(slot, context, base) {
                    return 0;
                }
                return draw();
            }
            flush_batch(context, base);
        }

        let depth = read::<u32>(context, STATE_STACK_DEPTH_OFFSET);
        if depth > STATE_STACK_CAPACITY {
            return 0;
        }
        if depth == STATE_STACK_CAPACITY {
            // GU 87A7AC/87B778 copy the live bindings at +0xAC. Mirror
            // their full-state copy using a slot-reused buffer when available.
            let binding_count = read::<u32>(context, 4);
            if binding_count > MAX_BINDINGS {
                return 0;
            }
            let length = FIXED_STATE_BYTES + BINDING_BYTES * binding_count as usize;
            let live = (context + LIVE_BINDINGS_OFFSET) as *mut u8;
            if let Some(i) = acquire_slot(context) {
                let slot = &mut *BATCHES.slots[i].get();
                if !copy_live_to_overflow(&mut slot.overflow, context, length) {
                    BATCHES.owners[i].store(0, Ordering::Release);
                    return 0;
                }
                let result = draw();
                ptr::copy_nonoverlapping(slot.overflow.as_ptr(), live, slot.overflow.len());
                BATCHES.owners[i].store(0, Ordering::Release);
                return result;
            }
            let mut snapshot = Vec::<u8>::new();
            if snapshot.try_reserve_exact(length).is_err() {
                return 0;
            }
            let saved = snapshot.as_mut_ptr();
            ptr::copy_nonoverlapping(live, saved, length);
            let result = draw();
            ptr::copy_nonoverlapping(saved, live, length);
            return result;
        }

        // Preserve the bindings needed by later passes, including the stage
        // fog table. GU keeps the particle's draw packet in the command list.
        let save_state: unsafe extern "C" fn(u32, u32) -> u32 =
            core::mem::transmute(base + 0x87a7ac);
        let restore_state: unsafe extern "C" fn(u32, u32) = core::mem::transmute(base + 0x87b778);
        save_state(context, FULL_STATE);
        let result = draw();
        restore_state(context, FULL_STATE);
        result
    }
}

#[forge::hook(offset = 0xba62a8)]
unsafe fn dispatch_jobs(mgr: u32, mode: u32) -> u32 {
    let base = forge::mem::text_addr();
    let render_active = !RENDERERS.load(Ordering::Acquire).is_null();
    if mode == 1 && render_active {
        let count = unsafe { read::<u32>(mgr, 136) };
        let mut any_batched = false;
        let mut all_unit_draws = true;
        for i in 0..count {
            let job = mgr + 204 + 12 * i;
            if unsafe { read::<u32>(job, 4) != 48 || read::<u32>(job, 8) != 1 } {
                all_unit_draws = false;
                break;
            }
            if !any_batched && unsafe { unit_batch_renderer(read::<u32>(job, 0), base) }.is_some()
            {
                any_batched = true;
            }
        }
        if all_unit_draws && any_batched {
            let handler = trampoline_unit_draw as *const () as u32;
            for i in 0..count {
                let job = mgr + 204 + 12 * i;
                unsafe {
                    write(job, 4, handler);
                    write(job, 8, 0u32);
                }
            }
        }
    }
    let threads = if mode == 1 && render_active {
        unsafe { read::<u32>(mgr, 148) }.clamp(1, MAX_CONTEXTS as u32)
    } else {
        0
    };
    let result = unsafe { original!(mgr, mode) };
    if threads != 0 {
        for w in 0..threads {
            let ctx = unsafe { read::<u32>(mgr, 228432 + 368 * w + 352) };
            if ctx != 0 {
                unsafe { flush_batch(ctx, base) };
            }
        }
    }
    result
}

#[forge::hook(offset = 0xc06e4c)]
unsafe fn sunit_draw(sunit: u32, ctx: u32) -> u32 {
    if RENDERERS.load(Ordering::Acquire).is_null() {
        return unsafe { original!(sunit, ctx) };
    }
    let base = forge::mem::text_addr();
    let mgr = unsafe { read::<u32>(base, 0x2126764) };
    let threads = if mgr != 0 {
        unsafe { read::<u32>(mgr, 148) }
    } else {
        1
    };
    let forced_single = unsafe { read::<u8>(base, 0x212041c) } != 0;
    if threads != 1 && !forced_single {
        return unsafe { original!(sunit, ctx) };
    }
    unsafe {
        let scope_enter: unsafe extern "C" fn(*mut u32, u32) =
            core::mem::transmute(base + 0xccb794);
        let scope_exit: unsafe extern "C" fn(*mut u32) -> u32 =
            core::mem::transmute(base + 0xccb7c8);
        let pass_begin: unsafe extern "C" fn(u32, u32, u32, u32) -> u32 =
            core::mem::transmute(base + 0xb0087c);
        let pass_end: unsafe extern "C" fn(u32, u32, u32) -> u32 =
            core::mem::transmute(base + 0xb008c0);

        let mut guard = u32::MAX;
        scope_enter(&raw mut guard, 4);
        pass_begin(ctx, 0, 0, 1);

        let view_flags: u32 = read(ctx, 360);
        let v6 = view_flags >> 16;
        let mask = 1u32.checked_shl(view_flags & 0xff).unwrap_or(0) & 0x3ff;
        let group_mask: u64 = read(sunit, 3376);
        let mut cat = 0u32;
        loop {
            let unit_mgr: u32 = read(base, 0x2126f48);
            if unit_mgr == 0 || cat >= read::<u32>(unit_mgr, 0x61c) {
                break;
            }
            if read::<u8>(sunit + 24 * cat + 36, 0) & 4 != 0 {
                let mut unit: u32 = read(unit_mgr + 24 * cat + 40, 0);
                while unit != 0 {
                    let next: u32 = read(unit, 20);
                    let u_g: u32 = read(unit, 16);
                    if (u_g & v6) != 0 {
                        let u_f: u32 = read(unit, 12);
                        let pass_word: u32 = read(ctx, 364);
                        if (u_f & 0x4807) == 0x4802
                            && (u_g & (pass_word & 0xffff)) == (pass_word >> 16)
                            && (((u_f >> 16) & mask) != 0)
                            && ((read::<u64>(unit, 32) & !group_mask) == 0)
                        {
                            draw_unit_batched(unit, ctx, base);
                        }
                    }
                    unit = next;
                }
            }
            cat += 1;
        }

        flush_batch(ctx, base);
        pass_end(ctx, 0, 0);
        scope_exit(&raw mut guard)
    }
}

#[forge::hook(offset = 0x96afcc)]
unsafe fn scene_unit_draw(scene: u32, ctx: u32) -> u32 {
    if RENDERERS.load(Ordering::Acquire).is_null() {
        return unsafe { original!(scene, ctx) };
    }
    let base = forge::mem::text_addr();
    let mut cat = 0u32;
    let mut unit_mgr: u32 = unsafe { read(base, 0x2126f48) };
    while unit_mgr != 0 && cat < unsafe { read::<u32>(unit_mgr, 0x61c) } {
        if unsafe { read::<u8>(unit_mgr + 24 * cat + 36, 0) } & 4 != 0 {
            let mut unit: u32 = unsafe { read(unit_mgr + 24 * cat + 40, 0) };
            while unit != 0 {
                let next: u32 = unsafe { read(unit, 20) };
                if unit != scene {
                    let u_f: u32 = unsafe { read(unit, 12) };
                    if (u_f & 0x4807) == 0x4802
                        && (unsafe { read::<u32>(scene, 0xb0) } & (u_f >> 16) & 0x3ff) != 0
                        && (unsafe { read::<u32>(scene, 0xac) } & unsafe { read::<u32>(unit, 16) }) != 0
                    {
                        unsafe { draw_unit_batched(unit, ctx, base) };
                    }
                }
                unit = next;
            }
        }
        unit_mgr = unsafe { read(base, 0x2126f48) };
        cat += 1;
    }
    unsafe { flush_batch(ctx, base) };
    unit_mgr
}

static RELEASE_SERVICE: particle::ReleaseService = particle::ReleaseService(bind_release);
static RELEASE_OBSERVERS: Subscribers = Subscribers::new();

extern "C" fn bind_release(id: u32, released: OnRelease) -> bool {
    let Some(entry) = super::registered_entry(id) else {
        return false;
    };
    entry
        .particle_release
        .store(released as *mut (), Ordering::Release);
    RELEASE_OBSERVERS.include(entry);
    true
}

struct Observer {
    callback: OnRelease,
    next: *mut Observer,
}
static OBSERVERS: AtomicPtr<Observer> = AtomicPtr::new(ptr::null_mut());
extern "C" fn subscribe(callback: OnRelease) {
    let head = OBSERVERS.load(Ordering::Acquire);
    let mut current = head;
    while let Some(node) = unsafe { current.as_ref() } {
        if core::ptr::fn_addr_eq(node.callback, callback) {
            return;
        }
        current = node.next;
    }
    OBSERVERS.store(
        Box::into_raw(Box::new(Observer {
            callback,
            next: head,
        })),
        Ordering::Release,
    );
}

#[forge::hook(offset = 0x32a104)]
unsafe fn release_unit(unit: u32) -> u32 {
    for entry in RELEASE_OBSERVERS.entries() {
        let callback = entry.particle_release.load(Ordering::Acquire);
        if !callback.is_null() {
            let released: OnRelease = unsafe { core::mem::transmute(callback) };
            released(unit);
        }
    }
    let mut current = OBSERVERS.load(Ordering::Acquire);
    while let Some(node) = unsafe { current.as_ref() } {
        (node.callback)(unit);
        current = node.next;
    }
    crate::equipment::effects::on_particle_release(unit);
    original!(unit)
}

// 2D6634 and related hunter actions invoke 282624 -> vtable+336 with `(effect, pos, flag)`.
#[forge::hook(offset = 0x282624)]
unsafe fn shell_effect(actor: u32, effect: u32, pos: u32, flag: u32) -> u32 {
    if let Some(allow) = unsafe { crate::weapon::style::shell_effect_filter(actor) }
        && !unsafe { allow(actor, effect) }
    {
        return 0;
    }
    original!(actor, effect, pos, flag)
}

pub(super) fn install(base: u32) {
    static MODELS: particle::ModelService = particle::ModelService(bind_model);
    if unsafe { particle::publish_model(&MODELS) } {
        unsafe {
            forge::sys::hook::forge_hook_create(
                (base + 0xa956d8) as *const _,
                draw_model as *const _,
                &raw mut ORIGINAL_DRAW,
            );
        }
        forge::install_hook!(base, dispatch_jobs);
        forge::install_hook!(base, sunit_draw);
        forge::install_hook!(base, scene_unit_draw);
    }
    if unsafe { particle::publish_release(&RELEASE_SERVICE) } {
        forge::install_hook!(base, release_unit);
        static API: particle::ParticleObservers = particle::ParticleObservers(subscribe);
        unsafe { particle::publish_observers(&API) };
    }
    forge::install_hook!(base, shell_effect);
}
