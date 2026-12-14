use super::{Location, MONSTER_CAPACITY, Quest, QuestRank, Scene, Snapshot, rank};
use crate::{
    entity::roster,
    memory::{Field, Object, entry, singleton},
    service,
};
use core::mem::MaybeUninit;

/// Draw from GU's scene random source at `0x27C8F8` (distinct from particle RNG `0xB91E68`).
///
/// # Safety
/// Must run on GU's game thread after initialization.
pub unsafe fn random_u32() -> u32 {
    let draw: unsafe extern "C" fn() -> u32 = unsafe { core::mem::transmute(entry(0x27c8f8)) };
    unsafe { draw() }
}

const SERVICE: service::Endpoint<Service> = service::Endpoint::new(c"mhgu::SceneV1", *b"SCN1");

service::startup_queue!(
    SERVICE,
    c"mhgu::SceneStartupV1",
    b"SCS1",
    "Run once when the scene service is published. A live scene is not required.",
    "Drain the per-process scene startup queue after SDK installation."
);

#[repr(C)]
struct Service {
    read: unsafe extern "C" fn(*mut Snapshot) -> u32,
}

const UNAVAILABLE: u32 = 0;
const QUEST: u32 = 1;
const VILLAGE: u32 = 2;
const LOBBY: u32 = 3;
const OTHER: u32 = 4;

const SCENE: u32 = 0x188ca48;
const MODE: Field<u32> = Field::at(28);

fn quest_mode(mode: u32) -> bool {
    matches!(mode, 5 | 6 | 8)
}

fn displayed_area(scene: Object<'_>, mode: u32) -> u8 {
    scene.get(Field::at(if quest_mode(mode) { 73 } else { 77 }))
}

fn quest_data<'a>() -> Option<Object<'a>> {
    let manager = unsafe { singleton(0x188ad90) }?;
    unsafe { Object::at(manager.get(Field::at(164))) }
}

fn native_rank(desc: Object<'_>) -> u8 {
    // GU 3A8BDC maps out-of-range values to low rank, but preserves zero.
    match desc.get(Field::at(44)) {
        value @ 0..=4 => value,
        _ => 1,
    }
}

impl Scene {
    /// Lightweight GU 4DF890 lookup, without copying the monster roster.
    pub fn active_area() -> Option<u8> {
        if !service::on_game_thread() {
            return None;
        }
        let scene = unsafe { singleton(SCENE) }?;
        Some(displayed_area(scene, scene.get(MODE)))
    }

    /// Whether GU has loaded a descriptor. This can precede entering a quest.
    pub fn has_quest_data() -> bool {
        service::on_game_thread() && quest_data().is_some()
    }

    /// Rank of the loaded descriptor, independent of the displayed scene.
    pub fn quest_rank() -> Option<QuestRank> {
        if !service::on_game_thread() {
            return None;
        }
        rank(native_rank(quest_data()?))
    }

    /// Read one frame on GU's game thread. Returns None before SDK startup,
    /// off-thread, or while the required scene data is unavailable.
    pub fn current() -> Option<Self> {
        let service = unsafe { SERVICE.find_on_game_thread() }?;
        let mut output = MaybeUninit::uninit();
        let category = unsafe { (service.read)(output.as_mut_ptr()) };
        if category == UNAVAILABLE {
            return None;
        }
        let snapshot = unsafe { output.assume_init() };
        let location = Location {
            mode: snapshot.mode,
            id: snapshot.location,
            area: snapshot.area,
        };
        match category {
            QUEST if usize::from(snapshot.count) <= MONSTER_CAPACITY => {
                Some(Self::Quest(Quest(snapshot)))
            }
            VILLAGE => Some(Self::Village(location)),
            LOBBY => Some(Self::Lobby(location)),
            OTHER => Some(Self::Other {
                mode: snapshot.mode,
            }),
            _ => None,
        }
    }
}

fn capture(scene: Object<'_>, output: &mut Snapshot) -> u32 {
    output.mode = scene.get(MODE);
    output.area = displayed_area(scene, output.mode);
    match output.mode {
        mode if quest_mode(mode) => {
            let Some(desc) = quest_data() else {
                return UNAVAILABLE;
            };
            output.number = desc.get(Field::at(8));
            output.location = desc.get(Field::at(16));
            output.rank = native_rank(desc);
            if output.number == 0 || output.location >= 200 {
                return UNAVAILABLE;
            }
            output.count = roster::snapshot(&mut output.monsters);
            QUEST
        }
        2..=4 => {
            output.location = scene.get(Field::at(76));
            match output.location {
                0 | 7 => LOBBY,
                1..=6 => VILLAGE,
                _ => OTHER,
            }
        }
        _ => OTHER,
    }
}

unsafe extern "C" fn read(output: *mut Snapshot) -> u32 {
    if output.is_null() || !service::on_game_thread() {
        return UNAVAILABLE;
    }
    let Some(scene) = (unsafe { singleton(SCENE) }) else {
        return UNAVAILABLE;
    };
    // The wire format contains only numeric values. Clear unused slots on every read.
    unsafe { output.write_bytes(0, 1) };
    capture(scene, unsafe { &mut *output })
}

/// # Safety
/// Call once during the resident provider's initialization.
#[doc(hidden)]
pub unsafe fn publish() -> bool {
    static API: Service = Service { read };
    unsafe { SERVICE.publish(&API) }
}
