//! Read-only scene snapshots. Query on the GU game thread and keep only owned values.

pub use crate::monster::QuestRank;
use crate::{
    entity::{Monster, MonsterSpawn},
    stage::MapId,
};

pub const MONSTER_CAPACITY: usize = 10;

/// A village or gathering hub, including offline visits.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Location {
    pub mode: u32,
    pub id: u8,
    pub area: u8,
}

/// An owned observation of the current GU scene.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
#[allow(
    clippy::large_enum_variant,
    reason = "keep per-frame queries allocation-free"
)]
pub enum Scene {
    Quest(Quest),
    Village(Location),
    Lobby(Location),
    Other { mode: u32 },
}

/// All loaded, living roster members at the time of the query, in GU slot order.
#[derive(Clone, Debug, PartialEq)]
pub struct Quest(Snapshot);

impl Quest {
    pub fn number(&self) -> u32 {
        self.0.number
    }

    pub fn rank(&self) -> Option<QuestRank> {
        rank(self.0.rank)
    }

    pub fn map_id(&self) -> MapId {
        MapId(self.0.location % 100)
    }

    pub fn is_night(&self) -> bool {
        self.0.location >= 100
    }

    /// Currently displayed area, which can differ from a monster's area.
    pub fn area(&self) -> u8 {
        self.0.area
    }

    pub fn monsters(&self) -> impl ExactSizeIterator<Item = &Monster> {
        self.0.monsters[..usize::from(self.0.count)].iter()
    }

    pub fn displayed_monsters(&self) -> impl Iterator<Item = &Monster> {
        self.monsters()
            .filter(|monster| monster.area() == self.area() || monster.area() == u8::MAX)
    }

    pub fn monster_at(&self, slot: u8) -> Option<&Monster> {
        self.monsters().find(|monster| monster.local_slot() == slot)
    }

    /// Compare only within one hunt. GU's unassigned set ID is not unique.
    pub fn find_spawn(&self, spawn: MonsterSpawn) -> Option<&Monster> {
        if spawn.set_id == u16::MAX {
            return None;
        }
        self.monsters().find(|monster| monster.spawn() == spawn)
    }
}

impl Scene {
    pub fn mode(&self) -> u32 {
        match self {
            Self::Quest(quest) => quest.0.mode,
            Self::Village(location) | Self::Lobby(location) => location.mode,
            Self::Other { mode } => *mode,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
#[repr(C)]
struct Snapshot {
    mode: u32,
    number: u32,
    location: u8,
    area: u8,
    count: u8,
    rank: u8,
    monsters: [Monster; MONSTER_CAPACITY],
}

const _: () = assert!(size_of::<Snapshot>() == 692);

fn rank(value: u8) -> Option<QuestRank> {
    match value {
        1 => Some(QuestRank::Low),
        2 => Some(QuestRank::High),
        3 => Some(QuestRank::Arena),
        4 => Some(QuestRank::G),
        _ => None,
    }
}

#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub mod camera;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
mod runtime;
#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub use runtime::{finish_startup, publish, random_u32, when_ready};
