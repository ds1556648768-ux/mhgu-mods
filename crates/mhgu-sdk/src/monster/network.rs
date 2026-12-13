//! CommonLarge replication. The controller supplies action data, and may
//! publish independent snapshots between actions. Words are little-endian.
use super::{ActionId, MonsterKind, context::MonsterContext};
use crate::service;

pub type Words = [u32; 4];

#[repr(C)]
pub struct Codec {
    /// Called while GU serializes the requested action, before its first tick.
    pub pack: extern "C" fn(&MonsterContext<'_>, ActionId, &mut Words),
    /// Called immediately before GU applies the received action.
    pub unpack: extern "C" fn(&MonsterContext<'_>, ActionId, &Words),
    /// Optional controller updates. The codec owns ordering and validation.
    pub snapshot: Option<extern "C" fn(&MonsterContext<'_>, &Words)>,
}

#[doc(hidden)]
#[repr(C)]
pub struct Service {
    pub register: extern "C" fn(MonsterKind, &'static Codec) -> bool,
    pub send: extern "C" fn(&MonsterContext<'_>, &Words) -> bool,
}

const SERVICE: service::Endpoint<Service> =
    service::Endpoint::new(c"mhgu::MonsterReplication", *b"MRP1");

/// Register once after the CommonLarge species is installed.
pub fn register(kind: MonsterKind, codec: &'static Codec) -> bool {
    unsafe { SERVICE.find_on_game_thread() }.is_some_and(|s| (s.register)(kind, codec))
}

/// Publish a snapshot for this spawn from the current AI controller.
pub fn send(ctx: &MonsterContext<'_>, words: &Words) -> bool {
    unsafe { SERVICE.find_on_game_thread() }.is_some_and(|s| (s.send)(ctx, words))
}

/// # Safety
/// The runtime must keep the service resident for the lifetime of the process.
#[doc(hidden)]
pub unsafe fn publish(service: &'static Service) -> bool {
    unsafe { SERVICE.publish(service) }
}
