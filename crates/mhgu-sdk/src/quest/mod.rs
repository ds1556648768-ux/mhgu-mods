//! Runtime quest manager for MHGU 1.4.
//!
//! Retail MHGU 1.4 uses 7-digit quest IDs (`< 10_000_000`), which are protected
//! from modification. Append-only custom quests must use 8-digit IDs starting at
//! [`FIRST_CUSTOM_QUEST_ID`] (`10_000_000`), where the lower 7 digits keep GU's
//! native category / star / index layout.

#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub mod intro;

/// First custom quest ID allowed for append-only quest registration.
/// All IDs strictly below this threshold belong to retail MHGU and are protected.
pub const FIRST_CUSTOM_QUEST_ID: u32 = 10_000_000;

/// Returns `true` if `quest_id` is in the append-only custom quest range (`>= 10_000_000`).
pub const fn is_valid_custom_quest_id(quest_id: u32) -> bool {
    quest_id >= FIRST_CUSTOM_QUEST_ID
}

#[cfg(all(target_arch = "arm", target_endian = "little"))]
mod runtime {
    use super::intro::Intro;
    use alloc::{vec, vec::Vec};
    use core::{ffi::{CStr, c_char}, marker::PhantomData};

    /// Decision for GU's quest-counter unlock query (`0x3d7e90`).
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    #[repr(C)]
    pub enum UnlockDecision {
        /// Fall back to GU's native unlock check for the queried quest number.
        Native,
        /// Report the quest as unlocked.
        Unlocked,
        /// Report the quest as locked regardless of GU's script state.
        Locked,
    }

    /// Callback invoked by GU's quest-counter unlock check for a quest number.
    ///
    /// Multiple plugins may register callbacks; the first non-`Native` decision wins.
    pub type UnlockCallback = extern "C" fn(quest_number: u32) -> UnlockDecision;

    /// Entry appended to GU's `rQuestGroup` table (`quest\quest_group`).
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    #[repr(C)]
    pub struct QuestGroup {
        pub quest_id: u32,
        pub group: [u8; 3],
    }

    #[repr(C)]
    #[doc(hidden)]
    pub struct Service {
        pub register_unlock: unsafe extern "C" fn(UnlockCallback) -> i32,
        pub is_unlocked: unsafe extern "C" fn(u32) -> i32,
        pub register_group: unsafe extern "C" fn(*const QuestGroup) -> i32,
        pub read_romfs: unsafe extern "C" fn(
            relative_path: *const c_char,
            buf: *mut u8,
            capacity: usize,
            out_len: *mut usize,
        ) -> i32,
    }

    const SERVICE: crate::service::Endpoint<Service> =
        crate::service::Endpoint::new(c"mhgu::Quest", *b"QST4");

    /// The four original QST4 functions remain the exact ABI prefix.
    #[doc(hidden)]
    #[repr(C)]
    pub struct ServiceV5 {
        pub base: Service,
        pub register_intro: extern "C" fn(&'static Intro) -> bool,
    }

    const QUEST_V5: crate::service::Endpoint<ServiceV5> =
        crate::service::Endpoint::new(c"mhgu::QuestV5", *b"QST5");

    #[derive(Debug, PartialEq, Eq)]
    pub enum Error {
        ServiceUnavailable,
        InvalidQuestId,
        IntroRejected,
    }

    /// Game-thread handle to `mhgu-sdk-runtime`'s quest service.
    #[derive(Clone, Copy)]
    pub struct QuestManager {
        api: &'static Service,
        register_intro: Option<extern "C" fn(&'static Intro) -> bool>,
        thread: PhantomData<*const ()>,
    }

    impl QuestManager {
        /// Acquire the quest manager on GU's game thread.
        pub fn current() -> Option<Self> {
            let current = unsafe { QUEST_V5.find_on_game_thread() };
            let api = current
                .map(|s| &s.base)
                .or_else(|| unsafe { SERVICE.find_on_game_thread() })?;
            Some(Self {
                api,
                register_intro: current.map(|s| s.register_intro),
                thread: PhantomData,
            })
        }

        /// Bind one introduction per custom quest. An older QST4 runtime
        /// still handles ordinary quests but cannot play registered intros.
        pub fn register_intro(&self, scene: &'static Intro) -> Result<(), Error> {
            if !super::is_valid_custom_quest_id(scene.quest_id) {
                return Err(Error::InvalidQuestId);
            }
            let register = self.register_intro.ok_or(Error::ServiceUnavailable)?;
            register(scene).then_some(()).ok_or(Error::IntroRejected)
        }

        /// Register a quest-counter unlock callback. Re-registering the same callback is idempotent.
        pub fn register_unlock(&self, callback: UnlockCallback) -> Result<(), Error> {
            if unsafe { (self.api.register_unlock)(callback) } == 0 {
                Ok(())
            } else {
                Err(Error::ServiceUnavailable)
            }
        }

        /// Query GU's native unlock state for `quest_number`.
        ///
        /// Returns `None` if GU's quest script manager is unavailable.
        pub fn is_unlocked(&self, quest_number: u32) -> Option<bool> {
            match unsafe { (self.api.is_unlocked)(quest_number) } {
                0 => Some(false),
                1 => Some(true),
                _ => None,
            }
        }

        /// Register an entry to append to GU's `rQuestGroup` table on load.
        ///
        /// Only custom quest IDs (`>= FIRST_CUSTOM_QUEST_ID`) are accepted; retail
        /// IDs (`< 10_000_000`) are protected and return [`Error::InvalidQuestId`].
        pub fn register_group(&self, entry: QuestGroup) -> Result<(), Error> {
            match unsafe { (self.api.register_group)(&entry) } {
                0 => Ok(()),
                2 => Err(Error::InvalidQuestId),
                _ => Err(Error::ServiceUnavailable),
            }
        }

        /// Read a small file under RomFS (relative to the mount root, e.g. `"nativeNX/..."`).
        pub fn read_romfs(&self, relative_path: &CStr) -> Result<Option<Vec<u8>>, Error> {
            let mut small = [0u8; 4096];
            let mut len = 0usize;
            let rc = unsafe {
                (self.api.read_romfs)(
                    relative_path.as_ptr(),
                    small.as_mut_ptr(),
                    small.len(),
                    &mut len,
                )
            };
            match rc {
                0 => Ok(Some(small[..len].to_vec())),
                1 => Ok(None),
                2 => {
                    let mut buf = vec![0u8; len];
                    let rc2 = unsafe {
                        (self.api.read_romfs)(
                            relative_path.as_ptr(),
                            buf.as_mut_ptr(),
                            buf.len(),
                            &mut len,
                        )
                    };
                    if rc2 == 0 {
                        buf.truncate(len);
                        Ok(Some(buf))
                    } else {
                        Err(Error::ServiceUnavailable)
                    }
                }
                _ => Err(Error::ServiceUnavailable),
            }
        }
    }

    impl ServiceV5 {
        /// # Safety
        /// Publish once from the resident runtime during initialization.
        pub unsafe fn publish(&'static self) -> bool {
            unsafe { SERVICE.publish(&self.base) && QUEST_V5.publish(self) }
        }
    }

    /// # Safety
    /// Call once during provider initialization with a process-lifetime service.
    #[doc(hidden)]
    #[deprecated(note = "publish quest::ServiceV5 instead")]
    pub unsafe fn publish(api: &'static Service) -> bool {
        unsafe { SERVICE.publish(api) }
    }
}

#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub use runtime::*;
