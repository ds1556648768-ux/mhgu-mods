//! Optional Hunter's Notes entry for a registered large monster.
use super::{Error, LANGUAGE_SLOTS, MonsterKind, SpeciesManager};
use core::ffi::{CStr, c_char};

/// Text by GU language slot. Missing slots fall back to English, then the first translation.
pub type NoteText = [Option<&'static CStr>; LANGUAGE_SLOTS];

#[derive(Clone, Copy)]
#[repr(u8)]
pub enum NoteUnlock {
    Always,
    AfterHunt,
}

pub struct MonsterNote {
    pub description: NoteText,
    /// An empty translation array omits the third (hunting tips) page.
    pub tips: NoteText,
    pub unlock: NoteUnlock,
    /// GU monster classification (0..=13), or None for unknown.
    pub family: Option<u8>,
    /// Native danger stars (0..=8).
    pub danger: u8,
    pub capturable: bool,
}

#[doc(hidden)]
#[repr(C)]
pub struct Registration {
    pub kind: MonsterKind,
    pub unlock: u8,
    pub family: u8,
    pub danger: u8,
    pub capturable: u8,
    pub description: [*const c_char; LANGUAGE_SLOTS],
    pub tips: [*const c_char; LANGUAGE_SLOTS],
}
#[doc(hidden)]
#[repr(C)]
pub struct Service {
    pub register: unsafe extern "C" fn(*const Registration) -> i32,
}
pub(in crate::monster) const SERVICE: crate::service::Endpoint<Service> =
    crate::service::Endpoint::new(c"mhgu::MonsterNotes", *b"MNT1");

/// # Safety
/// Publish once during provider initialization with a process-lifetime table.
#[doc(hidden)]
#[deprecated(note = "publish monster::services::MonsterRegistryV1 instead")]
pub unsafe fn publish(api: &'static Service) -> bool {
    unsafe { SERVICE.publish(api) }
}

impl SpeciesManager {
    pub fn register_note(&self, kind: MonsterKind, note: &MonsterNote) -> Result<(), Error> {
        let service = crate::monster::services::MonsterRegistryV1::notes()
            .ok_or(Error::ServiceUnavailable)?;
        let pointers = |text: NoteText| text.map(|s| s.map_or(core::ptr::null(), CStr::as_ptr));
        if note.family.is_some_and(|f| f >= 14) {
            return Err(Error::InvalidDefinition);
        }
        let entry = Registration {
            kind,
            unlock: note.unlock as u8,
            family: note.family.unwrap_or(14),
            danger: note.danger,
            capturable: note.capturable.into(),
            description: pointers(note.description),
            tips: pointers(note.tips),
        };
        super::status(unsafe { (service.register)(&entry) })
    }
}
