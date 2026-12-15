//! Extra data for explicitly registered GU CommonLarge monsters.
use crate::gu::{gu, read, set};
use alloc::collections::BTreeMap;
use mhgu_sdk::{
    monster::{
        ActionId, MonsterKind,
        context::MonsterContext,
        network::{CheckedCodec, CheckedService, Codec, Service, Words},
    },
    scene::MONSTER_CAPACITY,
    service::on_game_thread,
    sync::Shared,
};

#[derive(Clone, Copy)]
enum Registered {
    Native(&'static Codec),
    Checked(&'static CheckedCodec),
}

impl Registered {
    fn snapshot(self) -> Option<extern "C" fn(&MonsterContext<'_>, &Words)> {
        match self {
            Self::Native(c) => c.snapshot,
            Self::Checked(c) => c.snapshot,
        }
    }
}

static CODECS: Shared<BTreeMap<MonsterKind, Registered>> = Shared::new(BTreeMap::new());
const ACTION_TAG: u16 = u16::from_le_bytes(*b"R1");
pub(crate) const SNAPSHOT: u32 = u32::from_le_bytes(*b"MRS1");

pub(super) fn install() {
    unsafe {
        static NETWORK: mhgu_sdk::monster::services::MonsterNetworkV1 =
            mhgu_sdk::monster::services::MonsterNetworkV1 {
                replication: &Service { register, send },
                checked: &CheckedService(register_checked),
            };
        NETWORK.publish();
    }
}

extern "C" fn register(kind: MonsterKind, codec: &'static Codec) -> bool {
    register_codec(kind, Registered::Native(codec))
}

extern "C" fn register_checked(kind: MonsterKind, codec: &'static CheckedCodec) -> bool {
    register_codec(kind, Registered::Checked(codec))
}

fn register_codec(kind: MonsterKind, codec: Registered) -> bool {
    on_game_thread()
        && crate::species::common_large(kind)
        && CODECS.with(
            |codecs| match (*codecs.entry(kind).or_insert(codec), codec) {
                (Registered::Native(a), Registered::Native(b)) => core::ptr::eq(a, b),
                (Registered::Checked(a), Registered::Checked(b)) => core::ptr::eq(a, b),
                _ => false,
            },
        )
}

fn codec(ctx: &MonsterContext<'_>) -> Option<Registered> {
    CODECS.with(|codecs| codecs.get(&ctx.kind()).copied())
}

// The header's enemy index is local to the sender. Resolve by set and revision.
unsafe fn find<'a>(data: u32, owned: bool) -> Option<MonsterContext<'a>> {
    let roster = unsafe { read::<u32>(forge::mem::text_addr(), 0x1851fe0) };
    if roster == 0 {
        return None;
    }
    let member = unsafe { read::<u8>(data, 1) };
    let set_id = unsafe { read::<u16>(data, 4) };
    let revision = unsafe { read::<u8>(data, 6) };
    (0..MONSTER_CAPACITY as u32).find_map(|slot| {
        let actor = unsafe { read::<u32>(roster, 28 + 4 * slot) };
        let ctx = unsafe { MonsterContext::from_raw(actor) }?;
        let spawn = ctx.spawn();
        (spawn.set_id == set_id
            && spawn.revision == revision
            && ctx.locally_owned() == owned
            && ctx.network_controller() == Some(member))
        .then_some(ctx)
    })
}

unsafe fn action(data: u32) -> ActionId {
    unsafe { ActionId::new(read(data, 107), read(data, 69)) }
}

// CB330 zeros 20 species bytes. B17D8/B17F4 consume the first two.
// 1EB1E8 maps data +132 to packet +150. Keep GU and GroundHold flags intact.
pub(crate) unsafe fn pack_action(packet: u32, data: u32) {
    if CODECS.with(|codecs| codecs.is_empty()) || unsafe { read::<u8>(data, 3) } != 1 {
        return;
    }
    let Some(ctx) = (unsafe { find(data, true) }) else {
        return;
    };
    let Some(codec) = codec(&ctx) else { return };
    let mut words = Words::default();
    let pack = match codec {
        Registered::Native(c) => c.pack,
        Registered::Checked(c) => c.pack,
    };
    pack(&ctx, unsafe { action(data) }, &mut words);
    unsafe {
        set(packet, 152, ACTION_TAG);
        set(packet, 154, words);
    }
}

// The shared CC154 hook has already matched set, revision and controller.
pub(crate) unsafe fn unpack_action(actor: u32, data: u32) -> bool {
    if unsafe { read::<u16>(data, 134) } == ACTION_TAG
        && let Some(ctx) = unsafe { MonsterContext::from_raw(actor) }
        && let Some(codec) = codec(&ctx)
    {
        let words: Words = unsafe { read(data, 136) };
        let action = unsafe { action(data) };
        match codec {
            Registered::Native(c) => (c.unpack)(&ctx, action, &words),
            Registered::Checked(c) => return (c.unpack)(&ctx, action, &words),
        }
    }
    true
}

pub(crate) unsafe fn local_member() -> u8 {
    let get: unsafe extern "C" fn() -> u32 =
        unsafe { core::mem::transmute(forge::mem::text_addr() + 0x49694) };
    unsafe { get() as u8 }
}

pub(crate) unsafe fn send_context() -> Option<(u32, u8)> {
    unsafe {
        let base = forge::mem::text_addr();
        let network = read::<u32>(base, 0x18843f0);
        if network == 0 {
            return None;
        }
        let process = gu!(0x227b3c, network, 68);
        if process == 0 || read::<u8>(process, 16) == 0 || read::<u32>(process, 36) == 0 {
            return None;
        }
        Some((process, local_member()))
    }
}

// netEmUniqueData type 9. The first eight bytes match the native routing header.
#[repr(C)]
#[derive(Clone, Copy)]
struct Snapshot {
    priority: u8,
    master: u8,
    uid: u8,
    kind: u8,
    set_id: u16,
    revision: u8,
    enemy: u8,
    magic: u32,
    species: MonsterKind,
    area: u8,
    reserved: u8,
    words: Words,
    padding: [u8; 8],
}

const _: () = assert!(size_of::<Snapshot>() == 40);

extern "C" fn send(ctx: &MonsterContext<'_>, words: &Words) -> bool {
    if !on_game_thread()
        || !ctx.locally_owned()
        || ctx.health().0 == 0
        || codec(ctx).and_then(Registered::snapshot).is_none()
    {
        return false;
    }
    let Some(controller) = ctx.network_controller() else {
        return false;
    };
    let Some(slot) = ctx.roster_slot() else {
        return false;
    };
    let Some((process, member)) = (unsafe { send_context() }) else {
        return false;
    };
    if controller != member {
        return false;
    }
    let spawn = ctx.spawn();
    let packet = Snapshot {
        priority: 0,
        master: member,
        uid: 0,
        kind: 9,
        set_id: spawn.set_id,
        revision: spawn.revision,
        enemy: slot as u8,
        magic: SNAPSHOT,
        species: ctx.kind(),
        area: ctx.character().area(),
        reserved: 0,
        words: *words,
        padding: [0; 8],
    };
    unsafe { gu!(0x1f00f8, process, (&raw const packet) as u32) != 0 }
}

// Called only for accepted type-9 packets with the MRS1 tag on the game thread.
pub(crate) unsafe fn receive(data: u32, source: u8) -> Option<()> {
    let packet: Snapshot = unsafe { read(data, 0) };
    if packet.master != source {
        return None;
    }
    let ctx = unsafe { find(data, false) }?;
    if ctx.kind() != packet.species || ctx.character().area() != packet.area || ctx.health().0 == 0
    {
        return None;
    }
    codec(&ctx)?.snapshot()?(&ctx, &packet.words);
    Some(())
}
