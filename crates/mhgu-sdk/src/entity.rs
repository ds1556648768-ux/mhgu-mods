//! Read-only entity values copied from a scene. None of these retain GU pointers.

use crate::monster::{ActionId, MonsterKind};

#[cfg(all(target_arch = "arm", target_endian = "little"))]
pub(crate) mod roster;

/// Identity within one hunt. A reused roster slot need not hold the same spawn.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
#[repr(C)]
pub struct MonsterSpawn {
    pub kind: u16,
    pub set_id: u16,
    pub revision: u8,
}

/// One of GU's eight part records. Unused records can be zero.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(C)]
pub struct MonsterPart {
    pub break_state: u8,
    pub break_stage: u8,
    /// Remaining stagger durability, before the next native reset.
    pub stagger_remaining: i16,
}

const LOCAL: u8 = 1;
const ENRAGED: u8 = 2;
const FATIGUED: u8 = 4;
const HYPER: u8 = 8;

/// A single observation. Read a new scene to refresh its values.
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
pub struct Monster {
    spawn: MonsterSpawn,
    slot: u8,
    area: u8,
    hp: u32,
    max_hp: u32,
    position: [f32; 3],
    yaw: u16,
    action: ActionId,
    flags: u8,
    controller: u8,
    detected_hunters: u8,
    reserved: u8,
    parts: [MonsterPart; 8],
}

impl Monster {
    pub fn spawn(&self) -> MonsterSpawn {
        self.spawn
    }

    pub fn kind(&self) -> MonsterKind {
        MonsterKind::new(self.spawn.kind)
    }

    /// Local roster index, not an identity across frames or clients.
    pub fn local_slot(&self) -> u8 {
        self.slot
    }

    pub fn area(&self) -> u8 {
        self.area
    }

    /// Current and maximum HP.
    pub fn health(&self) -> (u32, u32) {
        (self.hp, self.max_hp)
    }

    /// GU simulation position in world coordinates, before visual offsets.
    pub fn position(&self) -> [f32; 3] {
        self.position
    }

    /// Heading in GU angle units (65536 per turn).
    pub fn yaw(&self) -> u16 {
        self.yaw
    }

    pub fn current_action(&self) -> ActionId {
        self.action
    }

    pub fn locally_owned(&self) -> bool {
        self.flags & LOCAL != 0
    }

    pub fn network_controller(&self) -> Option<u8> {
        (self.controller != u8::MAX).then_some(self.controller)
    }

    pub fn detected_hunters(&self) -> u8 {
        self.detected_hunters
    }

    pub fn is_enraged(&self) -> bool {
        self.flags & ENRAGED != 0
    }

    pub fn is_fatigued(&self) -> bool {
        self.flags & FATIGUED != 0
    }

    pub fn is_ferocious(&self) -> bool {
        self.flags & HYPER != 0
    }

    pub fn parts(&self) -> &[MonsterPart; 8] {
        &self.parts
    }
}

const _: () = assert!(size_of::<Monster>() == 68);
