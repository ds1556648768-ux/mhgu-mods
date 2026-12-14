//! CommonLarge replication. The controller supplies action data, and may
//! publish independent snapshots between actions. Words are little-endian.
use super::{ActionId, MonsterKind, context::MonsterContext};
use crate::service;

pub type Words = [u32; 4];

pub type Unpack = extern "C" fn(&MonsterContext<'_>, ActionId, &Words);
pub type CheckedUnpack = extern "C" fn(&MonsterContext<'_>, ActionId, &Words) -> bool;

/// With a checked codec, returning false discards the entire tagged action
/// before GU restores its pose and resets the current action cursor.
pub type CheckedCodec = Codec<CheckedUnpack>;

#[repr(C)]
pub struct Codec<U = Unpack> {
    /// Called while GU serializes the requested action, before its first tick.
    pub pack: extern "C" fn(&MonsterContext<'_>, ActionId, &mut Words),
    /// Called immediately before GU applies the received action.
    pub unpack: U,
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

#[doc(hidden)]
#[repr(transparent)]
pub struct CheckedService(pub extern "C" fn(MonsterKind, &'static CheckedCodec) -> bool);

const CHECKED: service::Endpoint<CheckedService> =
    service::Endpoint::new(c"mhgu::MonsterReplication::Checked", *b"MRC1");

/// Register a codec that can reject stale actions before native dispatch.
pub fn register_checked(kind: MonsterKind, codec: &'static CheckedCodec) -> bool {
    unsafe { CHECKED.find_on_game_thread() }.is_some_and(|s| (s.0)(kind, codec))
}

/// # Safety
/// Publish once from the resident runtime on GU's initialization thread.
#[doc(hidden)]
pub unsafe fn publish_checked(service: &'static CheckedService) -> bool {
    unsafe { CHECKED.publish(service) }
}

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
