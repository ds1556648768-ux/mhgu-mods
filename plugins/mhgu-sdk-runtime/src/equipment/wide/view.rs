//! SDK-owned GU class rows. cEquip can carry only five rank bits. Each
//! block of 32 ranks gets a stable base row, so two records can refer to
//! different levels of the same weapon without changing global game data.
use super::{FIRST_WEAPON_CLASS, inventory, read, records, set};
use alloc::{boxed::Box, collections::BTreeMap, vec::Vec};
use mhgu_sdk::sync::Shared;

const RANKS: usize = 32;

// All fourteen GU 1.4 rWeaponXXBaseData classes have 90 virtuals. Keep
// their getters except the byte-index joins for text and level data.
type Table = [u32; 90];
static TABLES: Shared<BTreeMap<(u32, bool), &'static Table>> = Shared::new(BTreeMap::new());

unsafe fn vtable(stock: u32, upper: bool) -> u32 {
    TABLES.with(|tables| {
        let table = tables.entry((stock, upper)).or_insert_with(|| {
            let mut table = Box::new(unsafe { (stock as *const Table).read() });
            table[60 / 4] = name as *const () as u32;
            table[64 / 4] = description as *const () as u32;
            if upper {
                // Level display, limit break and final-rank predicates.
                table[116 / 4] = pass_rank::<116> as *const () as u32;
                table[124 / 4] = pass_rank::<124> as *const () as u32;
                table[128 / 4] = pass_rank::<128> as *const () as u32;
                table[132 / 4] = pass_rank::<132> as *const () as u32;
            }
            table[188 / 4] = name_at as *const () as u32;
            table[192 / 4] = description_at as *const () as u32;
            table[216 / 4] = level_at as *const () as u32;
            Box::leak(table)
        });
        table.as_ptr() as u32
    })
}

pub(super) struct Bases {
    first: u32,
    stride: u32,
    count: u32,
    stock: u32,
}

impl Bases {
    pub(super) fn new(mut row: Vec<u32>, levels: usize) -> Self {
        let stock = row[0];
        let words = row.len();
        let count = levels.div_ceil(RANKS);
        row.reserve((count - 1) * words);
        for page in 0..count {
            if page != 0 {
                row.extend_from_within(..words);
            }
            row[page * words] = unsafe { vtable(stock, page != 0) };
        }
        Self {
            first: Box::into_raw(row.into_boxed_slice()) as *mut u32 as u32,
            stride: (words * 4) as u32,
            count: count as u32,
            stock,
        }
    }

    pub(super) fn at(&self, upgrade: u16) -> u32 {
        self.first + (u32::from(upgrade) / RANKS as u32) * self.stride
    }

    // Only model allocation and native special-skill registration mutate rows.
    pub(super) unsafe fn write<T: Copy>(&self, offset: u32, value: T) {
        for i in 0..self.count {
            unsafe { set(self.first + i * self.stride, offset, value) };
        }
    }
}

fn definition(base: u32, rank: u32) -> Option<(inventory::RegisteredEquipment, u32)> {
    let id = unsafe { read::<u16>(base, 4) };
    let w = inventory::definition(id)?;
    let rows = &w.native?.bases;
    let delta = base.checked_sub(rows.first)?;
    let page = delta / rows.stride;
    if page >= rows.count || delta % rows.stride != 0 {
        return None;
    }
    // An explicit full-width rank (e.g. a level-table lookup) is already absolute.
    let offset = if rank < RANKS as u32 {
        page * RANKS as u32
    } else {
        0
    };
    Some((w, offset + rank))
}

extern "C" fn pass_rank<const OFFSET: u32>(base: u32, rank: u32) -> u32 {
    let Some((w, rank)) = definition(base, rank) else {
        return 0;
    };
    unsafe {
        let original: unsafe extern "C" fn(u32, u32) -> u32 =
            core::mem::transmute(read::<u32>(w.native.unwrap().bases.stock, OFFSET));
        original(base, rank)
    }
}

extern "C" fn name(base: u32) -> u32 {
    definition(base, 0).map_or(0, |(w, _)| w.name.as_ptr() as u32)
}

extern "C" fn description(base: u32) -> u32 {
    definition(base, 0).map_or(0, |(w, _)| w.details.as_ptr() as u32)
}

extern "C" fn name_at(base: u32, rank: u32) -> u32 {
    definition(base, rank).map_or(0, |(w, rank)| {
        w.at_upgrade(rank as u16).name.as_ptr() as u32
    })
}

extern "C" fn description_at(base: u32, rank: u32) -> u32 {
    definition(base, rank).map_or(0, |(w, rank)| {
        w.at_upgrade(rank as u16).details.as_ptr() as u32
    })
}

extern "C" fn level_at(base: u32, rank: u32) -> u32 {
    let Some((w, rank)) = definition(base, rank) else {
        return 0;
    };
    // 127070 uses the first row if the requested rank is out of range.
    let rank = if (rank as usize) < w.levels.len() {
        rank
    } else {
        0
    };
    w.native.unwrap().level(rank as u16)
}

// A category/index without a record is only meaningful while GU is consuming
// that view. Never claim untracked IDs (in particular GU's 0xffff sentinel).
static VIEWS: Shared<Vec<(u32, u32, u32)>> = Shared::new(Vec::new());

pub(crate) fn with_view<T>(weapon: records::DisplayEquipment, f: impl FnOnce() -> T) -> T {
    let Some(n) = weapon.definition.native else {
        return f();
    };
    if !mhgu_sdk::service::on_game_thread() {
        return f();
    }
    let class = FIRST_WEAPON_CLASS + u32::from(n.kind);
    let id = u32::from(weapon.definition.equipment.id.get());
    VIEWS.with(|v| v.push((class, id, n.bases.at(weapon.upgrade))));
    let result = f();
    VIEWS.with(|v| v.pop());
    result
}

fn lookup(category: u32, id: u32) -> Option<u32> {
    if !(256..=65535).contains(&id)
        || !(7..=21).contains(&category)
        || !mhgu_sdk::service::on_game_thread()
    {
        return None;
    }
    VIEWS.with(|views| {
        views
            .iter()
            .rev()
            .find_map(|&(class, key, base)| (key == id && class == category).then_some(base))
    })
}

#[forge::hook(offset = 0x13c208)]
unsafe fn base_by_index(manager: u32, category: u32, id: u32) -> u32 {
    lookup(category, id).unwrap_or_else(|| original!(manager, category, id))
}

#[forge::hook(offset = 0x13f0a0)]
unsafe fn level_by_index(manager: u32, category: u32, id: u32, rank: u32) -> u32 {
    if let Some(base) = lookup(category, id) {
        return level_at(base, rank);
    }
    original!(manager, category, id, rank)
}

pub(super) fn install(base: u32) {
    forge::install_hook!(base, base_by_index);
    forge::install_hook!(base, level_by_index);
}
