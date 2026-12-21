//! GU 1.4 backing types for registered quest species and variants.
use super::{DEFINITIONS, MonsterKind, templates::TEMPLATES};
use alloc::{boxed::Box, ffi::CString, format, vec::Vec};
use core::{
    ffi::{c_char, c_void},
    ptr,
};
use mhgu_sdk::monster::{context::MonsterContext, species::OnCreate};

#[repr(C)]
struct Descriptor {
    mt: [u32; 8],
    actor_table: usize,
    parent_actor_table: usize,
}
type Create = unsafe extern "C" fn(*const u32) -> *mut c_void;

pub(super) struct SpeciesActor {
    descriptor: &'static Descriptor,
    pub on_create: Option<OnCreate>,
}

impl SpeciesActor {
    /// The cloned table belongs to this DTI for its entire lifetime.
    pub(super) fn actor_table(&self) -> *mut u32 {
        self.descriptor.actor_table as *mut u32
    }

    /// Register a DTI and vtable wrapper for `kind`.
    /// `native_actor_row == None` uses GU's common large-monster base (`uFestaEnemy`);
    /// `Some(row)` inherits the retail GU actor class at dense row `row`.
    pub fn register(
        kind: MonsterKind,
        native_actor_row: Option<u32>,
        ignore_terrain: bool,
        on_create: Option<OnCreate>,
    ) -> Result<Self, i32> {
        let base = forge::mem::text_addr();
        let (parent, table, slots) = match native_actor_row {
            None => (base + 0x18533f8, 0x1734d44, 286),
            Some(row) => {
                let parent = unsafe { *((base + 0x1731e2c + 4 * row) as *const u32) };
                let relative = parent.checked_sub(base).ok_or(2)?;
                let &(_, table, slots) =
                    TEMPLATES.iter().find(|entry| entry.0 == relative).ok_or(2)?;
                (parent, table, slots)
            }
        };
        let parent = parent as *const u32;
        let parent_methods = unsafe { *parent as *const u32 };
        let meta = unsafe { *parent.add(6) };
        if parent_methods.is_null() || meta & 0x7fffff == 0 {
            return Err(2);
        }

        let name =
            CString::new(format!("uEm{:03}_{:02}", kind.base_id(), kind.sub_id())).map_err(|_| 2)?;
        let crc: unsafe extern "C" fn(*const c_char, i32) -> u32 =
            unsafe { core::mem::transmute(base + 0x7cbdb4) };
        let find: unsafe extern "C" fn(u32) -> usize =
            unsafe { core::mem::transmute(base + 0x7aef68) };
        let id = unsafe { crc(name.as_ptr(), -1) } & 0x7fffffff;
        if unsafe { find(id) } != 0 {
            return Err(1);
        }

        let source = (base + table) as *const u32;
        let mut descriptor = Box::new(Descriptor {
            mt: [0; 8],
            actor_table: 0,
            parent_actor_table: source as usize,
        });
        // Keep the ABI prefix. The extra private word lets getDTI identify
        // the species from this individual's table, even during construction.
        let mut methods = Vec::with_capacity(slots + 3);
        methods.push(ptr::from_ref(&*descriptor) as u32);
        methods.extend_from_slice(unsafe { core::slice::from_raw_parts(source.sub(2), slots + 2) });
        methods[3 + 5] = get_dti as *const () as u32;
        if slots > 133 {
            methods[3 + 133] = emc_query as *const () as u32;
        }
        // ADB3C calls +680 after A5198 clears the per-frame flags and before
        // A6298 resolves terrain. The normal behavior hook runs after A8138.
        // Only replace the common actor's no-op, never a retail implementation.
        if ignore_terrain {
            let slot = &mut methods[3 + 680 / 4];
            if native_actor_row.is_some() || *slot != base + 0x6c028 {
                return Err(2);
            }
            *slot = skip_terrain as *const () as u32;
        }
        descriptor.actor_table = methods.leak()[3..].as_ptr() as usize;
        let mt_methods = Box::leak(Box::new([
            0,
            0,
            unsafe { *parent_methods },
            unsafe { *parent_methods.add(1) },
            create as *const () as u32,
        ]));
        let init: unsafe extern "C" fn(
            *mut u32,
            *const c_char,
            *const u32,
            u32,
            u32,
            u32,
            u32,
        ) -> *mut u32 = unsafe { core::mem::transmute(base + 0x7aedcc) };
        unsafe {
            init(
                descriptor.mt.as_mut_ptr(),
                name.into_raw(),
                parent,
                (meta & 0x7fffff) * 4,
                id,
                meta >> 29,
                (meta >> 23) & 63,
            );
        }
        descriptor.mt[0] = mt_methods[2..].as_ptr() as u32;
        Ok(Self {
            descriptor: Box::leak(descriptor),
            on_create,
        })
    }
}

unsafe extern "C" fn skip_terrain(actor: u32) {
    if let Some(mut ctx) = unsafe { MonsterContext::from_raw(actor) } {
        ctx.suppress_terrain_correction();
    }
}

unsafe extern "C" fn get_dti(actor: *const *const u32) -> *const Descriptor {
    unsafe { *(*actor).sub(3) as *const Descriptor }
}

unsafe extern "C" fn emc_query(actor: *const *const u32, selector: u32) -> i32 {
    if let Some(value) = crate::monster::dispatch_emc_query(actor as u32, selector) {
        return value;
    }
    let desc = unsafe { &*get_dti(actor) };
    let parent_fn: unsafe extern "C" fn(*const *const u32, u32) -> i32 =
        unsafe { core::mem::transmute(*((desc.parent_actor_table as *const u32).add(133))) };
    unsafe { parent_fn(actor, selector) }
}
unsafe extern "C" fn create(dti: *const u32) -> *mut c_void {
    let species = unsafe { &*dti.cast::<Descriptor>() };
    let parent = species.mt[4] as *const u32;
    let base = forge::mem::text_addr();
    let actor = if parent as u32 == base + 0x18533f8 {
        // uFestaEnemy's DTI Create returns null. Allocate with its heap and
        // run its real constructor, paired with its original deleting destructor.
        let allocator: unsafe extern "C" fn(*const u32) -> usize =
            unsafe { core::mem::transmute(base + 0x7aa47c) };
        let heap = unsafe { allocator(parent) };
        if heap == 0 {
            return ptr::null_mut();
        }
        let allocate: unsafe extern "C" fn(usize, u32, u32, u32) -> *mut c_void =
            unsafe { core::mem::transmute(*(*(heap as *const *const u32)).add(8)) };
        let p = unsafe { allocate(heap, (species.mt[6] & 0x7fffff) * 4, 16, species.mt[7]) };
        if p.is_null() {
            return p;
        }
        let init: unsafe extern "C" fn(*mut c_void) -> *mut c_void =
            unsafe { core::mem::transmute(base + 0xc9cf0) };
        unsafe { init(p) }
    } else {
        let factory: Create = unsafe { core::mem::transmute(*(*parent as *const u32).add(2)) };
        unsafe { factory(parent) }
    };
    if !actor.is_null() {
        let table = actor.cast::<usize>();
        if unsafe { table.read() } != species.parent_actor_table {
            // Another factory supplied an incompatible concrete type. Use its
            // own deleting destructor and report a failed spawn to GU.
            let destroy: unsafe extern "C" fn(*mut c_void) =
                unsafe { core::mem::transmute(*(table.read() as *const usize).add(1)) };
            unsafe { destroy(actor) };
            return ptr::null_mut();
        }
        unsafe { table.write(species.actor_table) };
    }
    actor
}

// Select the DTI before GU's virtual constructor call. Preserve the comparison
// for the special retail actor 88, its allocator and the original scene linkage.
#[unsafe(naked)]
unsafe extern "C" fn spawn() {
    core::arch::naked_asm!("mov r1,r4","bl {select}","mov r6,r0","cmp r4,#88","bx r1",select=sym select);
}

unsafe extern "C" fn select(row: u32, raw: u32) -> u64 {
    let base = forge::mem::text_addr();
    let registered = u16::try_from(raw).ok().and_then(|id| {
        DEFINITIONS
            .with(|defs| Some(defs.get(&MonsterKind(id))?.actor.descriptor.mt.as_ptr() as u32))
    });
    let dti =
        registered.unwrap_or_else(|| unsafe { *((base + 0x1731e2c + 4 * row) as *const u32) });
    (u64::from(base + 0x4ec04) << 32) | u64::from(dti)
}

#[forge::hook(offset = 0x6fb14)]
unsafe fn initialize(
    actor: u32,
    id: u32,
    mode: u32,
    context: u32,
    set: u32,
    flags: u32,
    extra: u32,
) -> u32 {
    let result = original!(actor, id, mode, context, set, flags, extra);
    let callback = u16::try_from(id)
        .ok()
        .and_then(|id| DEFINITIONS.with(|defs| defs.get(&MonsterKind(id))?.actor.on_create));
    if let Some(callback) = callback
        && let Some(mut context) = unsafe { MonsterContext::from_raw(actor) }
    {
        callback(&mut context);
    }
    result
}

pub(super) fn install_factory() {
    unsafe {
        forge::sys::hook::forge_hook_create(
            (forge::mem::text_addr() + 0x4ebfc) as *const c_void,
            spawn as *const c_void,
            ptr::null_mut(),
        );
    }
}
pub(super) fn install_init() {
    forge::install_hook!(forge::mem::text_addr(), initialize);
}
