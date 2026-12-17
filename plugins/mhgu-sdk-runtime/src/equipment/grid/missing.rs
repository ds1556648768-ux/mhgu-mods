//! Box labels and cleanup records. Equipping uses the separate GU loadout
//! in equipment::fallback, never the copy with the original jewels.
use super::{Cell, GRID, gu, inventory, physical_call, read, reserve};
use crate::{
    equipment::{self, inventory::Record, tables},
    save::CHARACTER,
    weapon::trade,
};
use alloc::{ffi::CString, format};
use mhgu_sdk::{
    amulet::NATIVE_AMULET_TIER_COUNT,
    armor::NATIVE_ARMOR_SERIES_COUNT,
    weapon::{WeaponKind, native},
};

// 13C208 selects the series table for armor, the tier table for charms
// and the individual weapon base table (w05 has no table). Only trust a
// complete live table. An unknown row inside a third-party table is theirs.
pub(in crate::equipment) fn native_missing(data: Record) -> bool {
    let kind = (data[0] & 31) as u8;
    let id = data[0] >> 16;
    let (slot, retail, stride) = match kind {
        1..=5 => (
            15,
            NATIVE_ARMOR_SERIES_COUNT,
            tables::ARMOR_SERIES_FNS.stride,
        ),
        6 if id <= 255 => (62, NATIVE_AMULET_TIER_COUNT, tables::AMULET_DATA_FNS.stride),
        7..=21 => {
            let weapon = WeaponKind::from_gu(kind - 7).unwrap();
            if !native::is_valid_extended_index(weapon, id as u16) {
                return false;
            }
            let desc = tables::weapon_table(weapon).unwrap();
            (
                20 + desc.s_equip_slot as u32,
                u32::from(native::native_weapon_count(weapon)),
                desc.base_fns.stride,
            )
        }
        _ => return false,
    };
    if id < retail {
        return false;
    }
    unsafe {
        let manager = read::<u32>(forge::mem::text_addr(), 0x1856b18);
        if manager == 0 {
            return false;
        }
        let table = read::<u32>(manager, 4 * slot);
        if table == 0 || read::<u32>(table, 100) < retail {
            return false;
        }
        let rows = read::<u32>(table, 108);
        if rows == 0 {
            return false;
        }
        if id >= read::<u32>(table, 100) {
            if gu!(0x13c208, manager, u32::from(kind), id) != 0 {
                return false;
            }
            return match kind {
                1..=5 => !equipment::has_pending_armor_series(id),
                6 => !equipment::has_amulet_tier(id),
                _ => !equipment::has_pending_native_weapon(kind - 7, id as u16),
            };
        }
        // The SDK initializes mIndex even for holes. Check the actual part
        // flag, or the constructor defaults plus the absence of a registration.
        if !tables::added_row(table, rows, id as usize) {
            return false;
        }
        let row = rows + id * stride as u32;
        if read::<u32>(row, 4) != id {
            return false;
        }
        match kind {
            1..=5 => read::<u8>(row, 9 + u32::from(kind)) == 0,
            6 => {
                read::<u32>(row, 8) == 0
                    && read::<u8>(row, 12) == 0
                    && !equipment::has_amulet_tier(id)
            }
            _ => {
                read::<u16>(row, 8) == 0
                    && read::<u8>(row, 15) == 0
                    && read::<u32>(row, 16) == 0
                    && !equipment::has_pending_native_weapon(kind - 7, id as u16)
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Info {
    pub kind: u8, // zero is an independent SDK weapon
    pub id: u16,
    pub upgrade: u16,
    fused: bool,
    jewels: [u16; 3],
}

impl Info {
    pub fn part(self) -> u32 {
        if (1..=6).contains(&self.kind) {
            u32::from(self.kind)
        } else {
            0
        }
    }

    pub fn inspect(save: u32, cell: Cell) -> Option<Self> {
        let data = match cell {
            Cell::Empty => return None,
            Cell::Sdk(id) => {
                let w = CHARACTER.with(|p| p.equipment_box.weapon(id).copied())?;
                return (!inventory::is_equipment_registered(w.equipment)).then_some(Self {
                    kind: 0,
                    id: w.equipment,
                    upgrade: w.upgrade,
                    fused: false,
                    jewels: w.decorations,
                });
            }
            Cell::Native(i) => reserve::item(save, i)?,
            Cell::Archived(id) => CHARACTER.with(|p| p.equipment_box.overflow.get(&id).copied())?,
        };
        native_missing(data).then_some(Self {
            kind: (data[0] & 31) as u8,
            id: (data[0] >> 16) as u16,
            upgrade: ((data[0] >> 5) & 31) as u16,
            fused: data[1] as u16 != 0,
            jewels: [
                (data[1] >> 16) as u16,
                data[2] as u16,
                (data[2] >> 16) as u16,
            ],
        })
    }

    pub fn price(self) -> Option<u32> {
        trade::with_jewels(0, self.jewels)
    }

    pub fn eligibility(self, save: u32, cell: Cell) -> u32 {
        if equipped(save, cell) {
            1
        } else if self.fused || self.price().is_none() || Self::inspect(save, cell) != Some(self) {
            2
        } else {
            0
        }
    }
}

pub(super) fn equipped(save: u32, cell: Cell) -> bool {
    match cell {
        Cell::Sdk(id) => inventory::selection() == Some(id),
        Cell::Native(i) => physical_call(|| unsafe { gu!(0x1444b4, save, 0, u32::from(i)) != 0 }),
        _ => false,
    }
}

// The backing weapon is protected from sale but not marked as worn when
// the hunter has selected an independent weapon.
pub(super) fn worn(save: u32, cell: Cell) -> bool {
    if let Cell::Native(i) = cell
        && inventory::selection().is_some()
        && reserve::item(save, i).is_some_and(|data| data[0] & 31 >= 7)
    {
        return false;
    }
    equipped(save, cell)
}

pub(super) struct Placeholder {
    pub info: Info,
    pub name: CString,
    // 19A8D8 and the sale warning must see the original jewels.
    pub record: [u32; 11],
}

impl Placeholder {
    pub fn new(info: Info) -> Self {
        let kind = match info.kind {
            1 => "Head",
            2 => "Chest",
            3 => "Arms",
            4 => "Waist",
            5 => "Legs",
            6 => "Charm",
            _ => "Weapon",
        };
        let name = CString::new(format!("Missing {kind} #{}", info.id)).unwrap();
        let mut record = [0; 11];
        // GU's "remove all" counts occupied sockets, then walks the first
        // N entries. Preserve sparse saved sockets but pack the display copy.
        let mut jewels = info.jewels.into_iter().filter(|&id| id != 0);
        let [a, b, c] = core::array::from_fn(|_| jewels.next().unwrap_or(0));
        record[2] = u32::from(a) << 16;
        record[3] = u32::from(b) | u32::from(c) << 16;
        Self { info, name, record }
    }

    pub fn clear_jewels(&mut self) {
        self.info.jewels = [0; 3];
        self.record[2..4].fill(0);
    }
}

pub(super) fn record(slot: u32) -> Option<u32> {
    GRID.with(|g| {
        let grid = g.as_ref()?;
        let missing = grid.missing.get(grid.slots.get(slot as usize)?)?;
        Some(missing.record.as_ptr() as u32)
    })
}

pub(super) fn at(slot: u32) -> Option<(Cell, Info)> {
    GRID.with(|g| {
        let grid = g.as_ref()?;
        let cell = *grid.slots.get(slot as usize)?;
        Some((cell, grid.missing.get(&cell)?.info))
    })
}

// 5B91E0 needs a nonzero type to draw the sprite.
pub(super) static ICON: [u32; 11] = [0, 7, 0, 0, 0, 0, 0, 0, 0, 0, 0];

pub(super) fn label(panel: u32) {
    let Some(slot) = super::panel_slot(panel) else {
        return;
    };
    let Some((name, info, count)) = GRID.with(|g| {
        let grid = g.as_ref()?;
        let missing = grid.missing.get(grid.slots.get(slot as usize)?)?;
        let info = missing.info;
        let count = grid
            .missing
            .values()
            .filter(|m| (m.info.kind, m.info.id) == (info.kind, info.id))
            .count() as u32;
        Some((missing.name.as_ptr() as u32, info, count))
    }) else {
        return;
    };
    unsafe {
        if read::<u32>(panel, 84) == 2 {
            gu!(0x5b90a8, panel, name, info.price().unwrap_or(u32::MAX), 3);
        } else {
            let room = gu!(0x142a38, reserve::save(), 0) != 0;
            gu!(0x5b8f38, panel, name, 1, count, u32::from(room), 3);
        }
    }
}
