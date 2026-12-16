//! CommonLarge replication. The controller supplies action data, and may
//! publish independent snapshots between actions. Words are little-endian.
use super::{ActionId, MonsterKind, context::MonsterContext};
use crate::{entity::MonsterSpawn, service};

pub type Words = [u32; 4];

/// Optional ordering for checked codecs whose snapshots are independent of
/// action entries. Keep one per actor and store the serial in the codec's
/// own payload. A repeated action ID can still be a genuinely new action.
#[derive(Default)]
pub struct ActionSequence {
    sender: Option<(MonsterSpawn, u8)>,
    serial: u16,
}

impl ActionSequence {
    pub fn issue(&mut self) -> u16 {
        self.sender = None;
        self.serial = self.serial.wrapping_add(1);
        self.serial
    }

    /// Call only after validating the payload. GU has already matched the
    /// controller and spawn. A handoff or new spawn starts a fresh stream.
    pub fn accept(&mut self, ctx: &MonsterContext<'_>, serial: u16) -> bool {
        let Some(controller) = ctx.network_controller() else {
            return false;
        };
        let sender = Some((ctx.spawn(), controller));
        if self.sender == sender && serial.wrapping_sub(self.serial) as i16 <= 0 {
            return false;
        }
        self.sender = sender;
        self.serial = serial;
        true
    }
}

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

pub(in crate::monster) const SERVICE: service::Endpoint<Service> =
    service::Endpoint::new(c"mhgu::MonsterReplication", *b"MRP1");

#[doc(hidden)]
#[repr(transparent)]
pub struct CheckedService(pub extern "C" fn(MonsterKind, &'static CheckedCodec) -> bool);

pub(in crate::monster) const CHECKED: service::Endpoint<CheckedService> =
    service::Endpoint::new(c"mhgu::MonsterReplication::Checked", *b"MRC1");

/// Register a codec that can reject stale actions before native dispatch.
#[deprecated(note = "use monster::MonsterEntity::replication with monster::register")]
pub fn register_checked(kind: MonsterKind, codec: &'static CheckedCodec) -> bool {
    bind_checked(kind, codec)
}

pub(in crate::monster) fn bind_checked(kind: MonsterKind, codec: &'static CheckedCodec) -> bool {
    crate::monster::services::MonsterNetworkV1::checked().is_some_and(|s| (s.0)(kind, codec))
}

/// # Safety
/// Publish once from the resident runtime on GU's initialization thread.
#[doc(hidden)]
#[deprecated(note = "publish monster::services::MonsterNetworkV1 instead")]
pub unsafe fn publish_checked(service: &'static CheckedService) -> bool {
    unsafe { CHECKED.publish(service) }
}

/// Register once after the CommonLarge species is installed.
#[deprecated(note = "use monster::MonsterEntity::replication with monster::register")]
pub fn register(kind: MonsterKind, codec: &'static Codec) -> bool {
    bind(kind, codec)
}

pub(in crate::monster) fn bind(kind: MonsterKind, codec: &'static Codec) -> bool {
    crate::monster::services::MonsterNetworkV1::replication()
        .is_some_and(|s| (s.register)(kind, codec))
}

/// Publish a snapshot for this spawn from the current AI controller.
pub fn send(ctx: &MonsterContext<'_>, words: &Words) -> bool {
    crate::monster::services::MonsterNetworkV1::replication().is_some_and(|s| (s.send)(ctx, words))
}

/// # Safety
/// The runtime must keep the service resident for the lifetime of the process.
#[doc(hidden)]
#[deprecated(note = "publish monster::services::MonsterNetworkV1 instead")]
pub unsafe fn publish(service: &'static Service) -> bool {
    unsafe { SERVICE.publish(service) }
}
