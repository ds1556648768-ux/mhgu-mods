//! Versioned services published in the process-wide MT type table.
use crate::memory::entry;
use core::{
    ffi::{CStr, c_char},
    marker::PhantomData,
};

pub(crate) type Init = extern "C" fn();

// The first waiting NRO publishes its queue in the process-wide type table.
// Its callbacks keep allocation and deallocation within that same NRO.
#[repr(C)]
pub(crate) struct Startup {
    pub enqueue: extern "C" fn(Init),
    pub drain: extern "C" fn(),
}

/// Typed identifier for a versioned service in the process-wide MT type table.
pub(crate) struct Endpoint<T: 'static> {
    name: &'static CStr,
    magic: u32,
    _marker: PhantomData<fn() -> &'static T>,
}

impl<T: 'static> Endpoint<T> {
    pub const fn new(name: &'static CStr, tag: [u8; 4]) -> Self {
        Self {
            name,
            magic: u32::from_le_bytes(tag),
            _marker: PhantomData,
        }
    }

    /// # Safety
    /// Call once during provider initialization with a process-lifetime service.
    pub unsafe fn publish(&self, api: &'static T) -> bool {
        unsafe { publish(self.name, self.magic, api) }
    }

    /// # Safety
    /// Call only on the serialized game thread while the engine's type table is live.
    pub unsafe fn find(&self) -> Option<&'static T> {
        unsafe { find(self.name, self.magic) }
    }

    /// # Safety
    /// Same contract as [`Self::find`], returning `None` off the GU startup thread.
    pub unsafe fn find_on_game_thread(&self) -> Option<&'static T> {
        unsafe { find_on_game_thread(self.name, self.magic) }
    }
}

pub(crate) fn when_ready(
    startup: &Endpoint<Startup>,
    local: &'static Startup,
    ready: impl FnOnce() -> bool,
    init: Init,
) {
    if !on_game_thread() {
        return;
    }
    if ready() {
        init();
        return;
    }
    unsafe {
        if let Some(queue) = startup.find() {
            (queue.enqueue)(init);
        } else if startup.publish(local) {
            (local.enqueue)(init);
        }
    }
}

// Called by a provider on the init thread after installing its hooks.
pub(crate) unsafe fn finish_startup(startup: &Endpoint<Startup>) {
    if let Some(queue) = unsafe { startup.find() } {
        (queue.drain)();
    }
}

macro_rules! startup_queue {
    ($service:expr, $startup_name:literal, $startup_tag:literal, $when_ready_doc:literal, $finish_doc:literal) => {
        $crate::service::startup_queue!(@ready || unsafe { $service.find() }.is_some(),
            $startup_name, $startup_tag, $when_ready_doc, $finish_doc);
    };
    (@ready $ready:expr, $startup_name:literal, $startup_tag:literal, $when_ready_doc:literal, $finish_doc:literal) => {
        const STARTUP: $crate::service::Endpoint<$crate::service::Startup> =
            $crate::service::Endpoint::new($startup_name, *$startup_tag);

        static WAITING: $crate::sync::Shared<alloc::vec::Vec<$crate::service::Init>> =
            $crate::sync::Shared::new(alloc::vec::Vec::new());

        extern "C" fn enqueue(init: $crate::service::Init) {
            WAITING.with(|waiting| waiting.push(init));
        }

        extern "C" fn drain() {
            for init in WAITING.with(core::mem::take) {
                init();
            }
        }

        #[doc = $when_ready_doc]
        pub fn when_ready(init: extern "C" fn()) {
            static LOCAL: $crate::service::Startup = $crate::service::Startup { enqueue, drain };
            $crate::service::when_ready(
                &STARTUP,
                &LOCAL,
                $ready,
                init,
            );
        }

        #[doc = $finish_doc]
        #[doc(hidden)]
        pub unsafe fn finish_startup() {
            unsafe { $crate::service::finish_startup(&STARTUP) };
        }
    };
}
pub(crate) use startup_queue;

#[repr(C)]
struct Published<T: 'static> {
    dti: [u32; 8], // GU 7AEDCC initializes all eight fields in caller-owned storage.
    magic: u32,
    api: &'static T,
}

fn descriptor(name: &CStr) -> *const u32 {
    unsafe {
        let crc: unsafe extern "C" fn(*const c_char, i32) -> u32 =
            core::mem::transmute(entry(0x7cbdb4));
        let find: unsafe extern "C" fn(u32) -> *const u32 = core::mem::transmute(entry(0x7aef68));
        find(crc(name.as_ptr(), -1) & 0x7fff_ffff)
    }
}

/// Provider only. The published DTI is never unloaded.
///
/// # Safety
/// Call on the serialized Forge init thread. The API and its NRO must stay
/// loaded for the process lifetime.
#[doc(hidden)]
pub unsafe fn publish<T>(name: &'static CStr, magic: u32, api: &'static T) -> bool {
    use alloc::boxed::Box;
    if !descriptor(name).is_null() {
        return false;
    }
    let storage = Box::leak(Box::new(Published {
        dti: [0; 8],
        magic,
        api,
    }));
    let init: unsafe extern "C" fn(*mut u32, *const c_char, u32, u32, u32, u32, u32) -> *mut u32 =
        unsafe { core::mem::transmute(entry(0x7aedcc)) };
    unsafe { init(storage.dti.as_mut_ptr(), name.as_ptr(), 0, 0, 0, 0, 0) };
    true
}

/// # Safety
/// The name and magic must identify the published API type `T`. Call only
/// on the serialized game thread while the engine's type table is live.
#[doc(hidden)]
pub unsafe fn find<T>(name: &CStr, magic: u32) -> Option<&'static T> {
    let ptr = descriptor(name);
    if ptr.is_null() {
        return None;
    }
    unsafe {
        // A CRC collision with a different native type is not our descriptor.
        if CStr::from_ptr(ptr.add(1).read() as *const c_char) != name {
            return None;
        }
        let p = ptr.cast::<Published<T>>();
        if (*p).magic != magic {
            return None;
        }
        Some((*p).api)
    }
}

/// # Safety
/// Same contract as [`find`], except it returns `None` off the GU startup thread.
#[doc(hidden)]
pub unsafe fn find_on_game_thread<T>(name: &'static CStr, magic: u32) -> Option<&'static T> {
    if !on_game_thread() {
        return None;
    }
    unsafe { find(name, magic) }
}

/// MT service lookup is only performed on the initialized GU startup thread.
#[doc(hidden)]
pub fn on_game_thread() -> bool {
    // GU 1.4: the main module's initializer 7AF404 constructs the process-lifetime
    // default MT allocator at 18A6190. Its constructor 7AAF00 records the startup
    // thread at +56, using this same nn::os::GetCurrentThread import.
    const STARTUP_THREAD: u32 = 0x18a6190 + 56;
    unsafe {
        let owner = (entry(STARTUP_THREAD) as *const u32).read();
        if owner == 0 {
            return false;
        }
        let current: unsafe extern "C" fn() -> u32 = core::mem::transmute(entry(0x13effd4));
        current() == owner
    }
}
