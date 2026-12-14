//! Deprecated compatibility shim; use [`crate::sound`], [`crate::scene::random_u32`], and [`crate::hunter`].

pub use crate::hunter::ContactSound;
pub use crate::sound::Bank;

/// # Safety
/// The call must run on GU's game thread after initialization.
#[deprecated(note = "use mhgu_sdk::scene::random_u32")]
pub unsafe fn random_u32() -> u32 {
    unsafe { crate::scene::random_u32() }
}

/// # Safety
/// The hunter must be a live game-thread actor.
#[deprecated(note = "use mhgu_sdk::hunter::contact or Hunter::play_contact_sound")]
pub unsafe fn contact(actor: u32, sound: ContactSound) {
    unsafe { crate::hunter::contact(actor, sound) }
}
