//! GU resource lookups, owned native references and persistent loader caches.
use crate::{
    memory::{Field, entry, singleton},
    sync::Shared,
};
use core::{
    ffi::{CStr, c_char},
    ptr::NonNull,
    sync::atomic::{AtomicU32, Ordering},
};

const SYNC: u32 = 1;
const ASYNC: u32 = 2;
const READY: u32 = 1;
const FAILED_OR_CANCELED: u32 = 0x50;

#[derive(Clone, Copy)]
#[repr(C)]
pub struct ResourcePath {
    kind: u32,
    path: &'static CStr,
}

impl ResourcePath {
    pub(crate) const fn new(kind: u32, path: &'static CStr) -> Self {
        Self { kind, path }
    }

    unsafe fn load(&self, mode: u32) -> Option<ResourceRef> {
        let manager = unsafe { singleton(0x2126a64) }?;
        let vtable: *const usize = manager.get(Field::at(0));
        let load: unsafe extern "C" fn(u32, usize, *const c_char, u32) -> u32 =
            unsafe { core::mem::transmute(vtable.add(12).read()) };
        // BCAD18 gives the caller one reference even on pending or failed loads.
        let address = unsafe { load(manager.addr(), entry(self.kind), self.path.as_ptr(), mode) };
        NonNull::new(address as *mut u8).map(ResourceRef)
    }

    pub(crate) unsafe fn open(&self) -> Option<ResourceRef> {
        let resource = unsafe { self.load(SYNC) }?;
        unsafe { ready(resource.addr()) }?;
        Some(resource)
    }
}

/// One GU reference, owned and released on the game thread.
pub struct ResourceRef(NonNull<u8>);

impl ResourceRef {
    fn addr(&self) -> u32 {
        self.0.as_ptr() as u32
    }
}

impl Clone for ResourceRef {
    fn clone(&self) -> Self {
        let retain: unsafe extern "C" fn(u32) = unsafe { core::mem::transmute(entry(0x887648)) };
        unsafe { retain(self.addr()) };
        Self(self.0)
    }
}

impl Drop for ResourceRef {
    fn drop(&mut self) {
        unsafe { release(self.addr()) }
    }
}

#[repr(C)]
pub struct CachedResource {
    source: ResourcePath,
    pointer: Shared<u32>,
}

impl CachedResource {
    pub(crate) const fn new(kind: u32, path: &'static CStr) -> Self {
        Self {
            source: ResourcePath::new(kind, path),
            pointer: Shared::new(0),
        }
    }

    /// Queue a load or retry a failed request at the next hunt's preparation.
    pub(crate) unsafe fn preload(&self) {
        let failed = self.pointer.with(|pointer| {
            if unsafe { flags(*pointer) } & FAILED_OR_CANCELED != 0 {
                core::mem::take(pointer)
            } else {
                0
            }
        });
        if failed != 0 {
            unsafe { release(failed) };
        }
        unsafe { self.request(ASYNC) };
    }

    /// Keep lazy loading for callers that had no hunt preparation. A queued
    /// resource is safe to consume only once the native worker marks it ready.
    pub(crate) unsafe fn get(&self) -> Option<u32> {
        unsafe { self.request(SYNC) }
    }

    /// The HUD can poll continuously while the native texture loads.
    pub(crate) unsafe fn get_async(&self) -> Option<u32> {
        unsafe { self.request(ASYNC) }
    }

    unsafe fn request(&self, mode: u32) -> Option<u32> {
        if let Some(cached) = self
            .pointer
            .with(|pointer| (*pointer != 0).then(|| unsafe { ready(*pointer) }))
        {
            return cached;
        }
        let resource = unsafe { self.source.load(mode) }?;
        let (kept, ready) = self.pointer.with(|pointer| {
            let kept = *pointer == 0;
            if kept {
                *pointer = resource.addr();
            }
            (kept, unsafe { ready(*pointer) })
        });
        // Only the winner transfers its reference to the persistent cache.
        if kept {
            core::mem::forget(resource);
        }
        ready
    }
}

/// Keep a ready resource alive until the native consumer has taken its own reference.
pub trait Resource {
    unsafe fn with_ready<T>(&self, use_ready: impl FnOnce(u32) -> Option<T>) -> Option<T>;
}

impl Resource for ResourcePath {
    unsafe fn with_ready<T>(&self, use_ready: impl FnOnce(u32) -> Option<T>) -> Option<T> {
        let resource = unsafe { self.open() }?;
        use_ready(resource.addr())
    }
}

impl Resource for ResourceRef {
    unsafe fn with_ready<T>(&self, use_ready: impl FnOnce(u32) -> Option<T>) -> Option<T> {
        use_ready(self.addr())
    }
}

impl Resource for CachedResource {
    unsafe fn with_ready<T>(&self, use_ready: impl FnOnce(u32) -> Option<T>) -> Option<T> {
        unsafe { self.get() }.and_then(use_ready)
    }
}

unsafe fn flags(resource: u32) -> u32 {
    if resource == 0 {
        return 0;
    }
    // BC74E0 publishes this aligned status word after parse and finalization.
    unsafe { AtomicU32::from_ptr((resource + 80) as *mut u32) }.load(Ordering::Acquire)
}

unsafe fn ready(resource: u32) -> Option<u32> {
    (unsafe { flags(resource) } & (READY | FAILED_OR_CANCELED) == READY).then_some(resource)
}

unsafe fn release(resource: u32) {
    let release: unsafe extern "C" fn(u32) = unsafe { core::mem::transmute(entry(0x887660)) };
    unsafe { release(resource) };
}
