//! Mount registered private archives before GU's path-based resource lookup.
use alloc::boxed::Box;
use core::{
    ffi::{CStr, c_char},
    ptr,
    sync::atomic::{
        AtomicBool, AtomicPtr, AtomicU32,
        Ordering::{Acquire, Relaxed, Release},
    },
};
use mhgu_sdk::{
    archive::{self, Route},
    service::on_game_thread,
};

const MISSING: u32 = u32::MAX;

struct Archive {
    path: &'static CStr,
    root: AtomicU32,
    next: Option<&'static Archive>,
}

struct BoundRoute {
    route: Route,
    archive: &'static Archive,
    dependency: Option<&'static Archive>,
    wanted: AtomicBool,
    next: Option<&'static BoundRoute>,
}

// Registered paths and retained native roots live for the loader's lifetime.
static ARCHIVES: AtomicPtr<Archive> = AtomicPtr::new(ptr::null_mut());
static ROUTES: AtomicPtr<BoundRoute> = AtomicPtr::new(ptr::null_mut());
static LOADING: AtomicBool = AtomicBool::new(false);
static PENDING_ROUTES: AtomicBool = AtomicBool::new(false);

const READY: u32 = 1;
const FAILED_OR_CANCELED: u32 = 0x50;

#[derive(Clone, Copy, PartialEq, Eq)]
enum MountState {
    Ready,
    Pending,
    Missing,
}

fn resource_flags(resource: u32) -> u32 {
    if resource == 0 || resource == MISSING {
        return 0;
    }
    unsafe { AtomicU32::from_ptr((resource + 80) as *mut u32) }.load(Acquire)
}

fn archives() -> impl Iterator<Item = &'static Archive> {
    core::iter::successors(unsafe { ARCHIVES.load(Acquire).as_ref() }, |item| item.next)
}

fn routes() -> impl Iterator<Item = &'static BoundRoute> {
    core::iter::successors(unsafe { ROUTES.load(Acquire).as_ref() }, |item| item.next)
}

fn bind_archive(path: &'static CStr) -> &'static Archive {
    if let Some(archive) = archives().find(|item| item.path == path) {
        return archive;
    }
    let archive = Box::leak(Box::new(Archive {
        path,
        root: AtomicU32::new(0),
        next: unsafe { ARCHIVES.load(Relaxed).as_ref() },
    }));
    ARCHIVES.store(ptr::from_mut(archive), Release);
    archive
}

unsafe extern "C" fn bind(route: *const Route) -> bool {
    let Some(&route) = (unsafe { route.as_ref() }) else {
        return false;
    };
    let namespace = route.namespace.to_bytes();
    if namespace.is_empty()
        || namespace.contains(&b'\\')
        || route.archive.is_empty()
        || route
            .dependency
            .is_some_and(|path| path.is_empty() || path == route.archive)
        || !on_game_thread()
    {
        return false;
    }
    if let Some(bound) = routes().find(|item| item.route.namespace == route.namespace) {
        return bound.route == route;
    }
    let bound = Box::new(BoundRoute {
        route,
        archive: bind_archive(route.archive),
        dependency: route.dependency.map(bind_archive),
        wanted: AtomicBool::new(false),
        next: unsafe { ROUTES.load(Relaxed).as_ref() },
    });
    ROUTES.store(Box::into_raw(bound), Release);
    true
}

fn mount(
    load: impl FnOnce(u32, usize, *const c_char, u32) -> u32,
    manager: u32,
    archive: &Archive,
    mode: u32,
) -> MountState {
    let current = archive.root.load(Acquire);
    if current == MISSING {
        return MountState::Missing;
    }
    if current != 0 {
        let status = resource_flags(current) & (READY | FAILED_OR_CANCELED);
        if status == READY {
            return MountState::Ready;
        }
        if status != 0 {
            archive.root.store(MISSING, Release);
            return MountState::Missing;
        }
        if mode == 2 {
            return MountState::Pending;
        }
        // A synchronous caller needs the in-flight async archive immediately.
        let waited = load(
            manager,
            (forge::mem::text_addr() + 0x2124df0) as usize,
            archive.path.as_ptr(),
            1,
        );
        if waited != 0 {
            let release: unsafe extern "C" fn(u32) =
                unsafe { core::mem::transmute(forge::mem::text_addr() + 0x887660) };
            unsafe { release(waited) };
        }
        return if resource_flags(current) & (READY | FAILED_OR_CANCELED) == READY {
            MountState::Ready
        } else {
            MountState::Missing
        };
    }
    let resource = load(
        manager,
        (forge::mem::text_addr() + 0x2124df0) as usize,
        archive.path.as_ptr(),
        mode,
    );
    if resource == 0 {
        archive.root.store(MISSING, Release);
        return MountState::Missing;
    }
    archive.root.store(resource, Release);
    match resource_flags(resource) & (READY | FAILED_OR_CANCELED) {
        READY => MountState::Ready,
        0 if mode == 2 => MountState::Pending,
        0 => MountState::Ready,
        _ => {
            archive.root.store(MISSING, Release);
            MountState::Missing
        }
    }
}

unsafe fn drive_pending(
    load: impl Copy + Fn(u32, usize, *const c_char, u32) -> u32,
    manager: u32,
) {
    if !PENDING_ROUTES.load(Acquire) || LOADING.load(Relaxed) || !on_game_thread() {
        return;
    }
    LOADING.store(true, Relaxed);
    let mut still_pending = false;
    for route in routes() {
        if !route.wanted.load(Acquire) {
            continue;
        }
        let dep_state = route
            .dependency
            .map_or(MountState::Ready, |dep| mount(load, manager, dep, 2));
        match dep_state {
            MountState::Pending => still_pending = true,
            MountState::Missing => route.wanted.store(false, Release),
            MountState::Ready => match mount(load, manager, route.archive, 2) {
                MountState::Pending => still_pending = true,
                MountState::Ready | MountState::Missing => route.wanted.store(false, Release),
            },
        }
    }
    PENDING_ROUTES.store(still_pending, Release);
    LOADING.store(false, Relaxed);
}

pub(crate) unsafe fn poll_pending() {
    if !PENDING_ROUTES.load(Acquire) || !on_game_thread() {
        return;
    }
    let base = forge::mem::text_addr();
    let manager = unsafe { *((base + 0x2126a64) as *const u32) };
    if manager == 0 {
        return;
    }
    unsafe {
        let vtable = *(manager as *const *const usize);
        let load_fn: unsafe extern "C" fn(u32, usize, *const c_char, u32) -> u32 =
            core::mem::transmute(*vtable.add(12));
        drive_pending(|mgr, kind, name, mode| load_fn(mgr, kind, name, mode), manager);
    }
}

#[forge::hook(offset = 0xbcad18)]
unsafe fn load_resource(manager: u32, kind: usize, path: *const c_char, flags: u32) -> u32 {
    if !LOADING.load(Relaxed) && PENDING_ROUTES.load(Acquire) && on_game_thread() {
        unsafe {
            drive_pending(
                |mgr, k, name, mode| original!(mgr, k, name, mode),
                manager,
            );
        }
    }
    if !path.is_null() && !ROUTES.load(Acquire).is_null() && !LOADING.load(Relaxed) {
        let path_bytes = unsafe { CStr::from_ptr(path) }.to_bytes();
        let mut parts = path_bytes.split(|&byte| byte == b'\\').rev();
        parts.next(); // The last component is the resource name.
        if let Some(route) =
            parts.find_map(|part| routes().find(|r| r.route.namespace.to_bytes() == part))
            && on_game_thread()
        {
            let mode = if flags == 2 { 2 } else { 1 };
            LOADING.store(true, Relaxed);
            let load = |manager, kind, name, mode| original!(manager, kind, name, mode);
            let dep_state = route
                .dependency
                .map_or(MountState::Ready, |dep| mount(load, manager, dep, mode));
            let state = match dep_state {
                MountState::Ready => mount(load, manager, route.archive, mode),
                other => other,
            };
            if state == MountState::Pending {
                route.wanted.store(true, Release);
                PENDING_ROUTES.store(true, Release);
            }
            LOADING.store(false, Relaxed);
            if state == MountState::Pending && mode == 2 {
                // Defer the inner resource lookup until the archive finishes unpacking
                // so GU does not queue a failing loose-file read for a packed asset.
                return 0;
            }
        }
    }
    original!(manager, kind, path, flags)
}

#[forge::hook(offset = 0xb39f58)]
unsafe fn read_archive(resource: u32, stream: u32) -> u32 {
    unsafe {
        let name = CStr::from_ptr((resource + 8) as *const c_char);
        if archives().any(|archive| name == archive.path)
            || crate::weapon::inventory::is_model_archive(name)
            || crate::equipment::is_model_archive(name)
        {
            // Registered archives are in dependency order. Use GU's sequential parser.
            let flags = (resource + 77) as *mut u8;
            let original_flags = flags.read();
            flags.write(original_flags | 2);
            let result = original!(resource, stream);
            flags.write((flags.read() & !2) | (original_flags & 2));
            result
        } else {
            original!(resource, stream)
        }
    }
}

pub(super) fn install(base: u32) {
    static API: archive::Service = archive::Service(bind);
    if unsafe { archive::publish(&API) } {
        forge::install_hook!(base, read_archive);
        forge::install_hook!(base, load_resource);
    }
}
