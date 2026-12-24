//! GU 70301C (growth/evolution) and 709824 (feeding) compute the insect
//! on a temporary GU record. Commit its payload to the selected instance.
//! The exchange list has two independent logical cursors.
use super::{
    Cell, GRID, Phase, View, for_save, gu, inventory, missing, native, physical_call, read,
    reserve, row, set, smith_slot, source, view_of,
};
use crate::equipment::inventory::{Record, StoredWeapon, WeaponParameters};
use crate::save::CHARACTER;
use core::sync::atomic::{AtomicBool, Ordering};
use mhgu_sdk::weapon::WeaponInstance;

static INSTALLED: AtomicBool = AtomicBool::new(false);

pub(crate) fn install(base: u32) {
    if !INSTALLED.swap(true, Ordering::AcqRel) {
        forge::install_hook!(base, update);
        forge::install_hook!(base, exchange);
        forge::install_hook!(base, invalidate_presets);
        forge::install_hook!(base, count);
        forge::install_hook!(base, sort_index);
        forge::install_hook!(base, exchange_input);
    }
}

fn smith(save: u32) -> Option<u32> {
    let scope = for_save(save)?;
    (matches!(scope.phase, Phase::Facility) && view_of(scope.owner) == Some(View::Smith))
        .then_some(scope.owner)
}

pub(super) fn mixed_list() -> bool {
    INSTALLED.load(Ordering::Acquire)
        && GRID.with(|grid| {
            grid.as_ref().is_some_and(|g| {
                g.rows
                    .iter()
                    .any(|r| r.equipment.native.is_some_and(|n| n.kind == 13))
            })
        })
}

fn sdk(slot: u32) -> Option<WeaponInstance> {
    row(slot, |r| {
        r.equipment
            .native
            .is_some_and(|n| n.kind == 13)
            .then_some(r.instance)
    })?
}

fn current(w: &StoredWeapon, item: WeaponInstance) -> bool {
    w.equipment == item.equipment.get() && w.upgrade == item.upgrade
}

fn changed(item: WeaponInstance) {
    super::upgraded(item);
    physical_call(|| inventory::notify_equipped_upgrade(item.id, true));
}

// GU follows 1431F8 and 145C60 with a physical 26EAA8 re-equip. An SDK
// instance has already refreshed its hunter; never equip its logical index.
pub(in crate::equipment) fn reapply(slot: u32, apply: impl FnOnce(u32) -> u32) -> Option<u32> {
    if !INSTALLED.load(Ordering::Acquire) {
        return None;
    }
    let save = reserve::save();
    let owner = smith(save)?;
    if unsafe { read::<u16>(owner, 92) } != 20 {
        return None;
    }
    Some(native(save, slot).map_or(0, |i| physical_call(|| apply(i))))
}

// 70301C invalidates preset references on native derivation.
#[forge::hook(offset = 0x147b80)]
unsafe fn invalidate_presets(save: u32, slot: u32) -> u32 {
    if smith(save).is_some() {
        return native(save, slot).map_or(0, |i| physical_call(|| original!(save, i)));
    }
    original!(save, slot)
}

#[forge::hook(offset = 0x1431f8)]
unsafe fn update(save: u32, kind: u32, slot: u32, record: u32) -> u32 {
    let Some(owner) = smith(save).filter(|_| kind == 0) else {
        return original!(save, kind, slot, record);
    };
    if record == 0 || slot != smith_slot(owner) {
        return 0xffff;
    }
    if let Some(index) = native(save, slot) {
        return physical_call(|| original!(save, kind, index, record));
    }
    let Some(item) = sdk(slot) else { return 0xffff };
    if row(slot, |r| r.record[1] & !0x8000) != Some(unsafe { read::<u32>(record, 4) } & !0x8000) {
        return 0xffff;
    }
    let Some(params) = WeaponParameters::decode(13, unsafe { read(record, 16) }) else {
        return 0xffff;
    };
    let ok = CHARACTER.with(|c| {
        let Some(w) = c
            .equipment_box
            .weapon_mut(item.id)
            .filter(|w| current(w, item))
        else {
            return false;
        };
        w.parameters = Some(params);
        true
    });
    if !ok {
        return 0xffff;
    }
    changed(item);
    slot
}

#[forge::hook(offset = 0x142b5c)]
unsafe fn count(save: u32, kind: u32, category: u32) -> u32 {
    let total = original!(save, kind, category);
    if kind != 0 || category != 20 || smith(save).is_none() {
        return total;
    }
    let extra = GRID.with(|grid| {
        grid.as_ref().map_or(0, |g| {
            g.rows
                .iter()
                .filter(|r| r.equipment.native.is_some_and(|n| n.kind == 13))
                .count()
        })
    });
    let archived = CHARACTER.with(|p| {
        p.equipment_box
            .overflow
            .values()
            .filter(|r| r[0] & 31 == 20)
            .count()
    });
    (total + (extra + archived) as u32).min(999)
}

#[forge::hook(offset = 0x149a90)]
unsafe fn sort_index(save: u32, index: u32) -> u32 {
    if smith(save).is_some()
        && let Some(i) = GRID.with(|grid| {
            grid.as_ref()?
                .preview
                .as_ref()?
                .iter()
                .position(|&slot| slot == index as usize)
        })
    {
        return i as u32;
    }
    original!(save, index)
}

// Never let an archived row's location change while reading its partner.
#[derive(Clone, Copy)]
struct Glaive {
    item: Option<WeaponInstance>,
    cell: Cell,
    data: WeaponParameters,
    class: u32,
}

impl Glaive {
    fn at(save: u32, slot: u32) -> Option<Self> {
        if missing::at(slot).is_some() {
            return None;
        }
        let cell = source(slot);
        // Copy the small payload, not a pointer to a bank slot. Resolving
        // an overflow row must not evict either half of the planned swap.
        let mut scratch = [0u32; 11];
        let record = scratch.as_mut_ptr() as u32;
        let (item, raw) = match cell {
            Cell::Sdk(_) => (
                Some(sdk(slot)?),
                row(slot, |r| unsafe {
                    read::<Record>(r.record.as_ptr() as u32, 4)
                })?,
            ),
            Cell::Native(i) => (None, reserve::item(save, i)?),
            Cell::Archived(id) => (
                None,
                CHARACTER.with(|c| c.equipment_box.overflow.get(&id).copied())?,
            ),
            Cell::Empty => return None,
        };
        if raw[0] & 31 != 20 {
            return None;
        }
        scratch[1..10].copy_from_slice(&raw);
        unsafe {
            let tables = read::<u32>(forge::mem::text_addr(), 0x1856b18);
            if tables == 0 || read::<u32>(tables, 268) == 0 {
                return None;
            }
            let data = WeaponParameters::decode(13, read(record, 16))?;
            if gu!(0x13f540, tables, raw[3] & 255) != 0 {
                return None;
            }
            let class = gu!(0xdcc6c, record);
            matches!(class, 1 | 2).then_some(Self {
                item,
                cell,
                data,
                class,
            })
        }
    }
}

pub(super) fn eligible(save: u32, slot: u32, other: u32, mode: u32) -> bool {
    slot != other && Glaive::at(save, slot).is_some_and(|g| g.class == 10 - mode)
}

fn pair(save: u32, a: u32, b: u32) -> Option<[Glaive; 2]> {
    let first = Glaive::at(save, a)?;
    let second = Glaive::at(save, b)?;
    (first.cell != second.cell && first.class == second.class).then_some([first, second])
}

#[forge::hook(offset = 0x145c60)]
unsafe fn exchange(save: u32, a: u32, b: u32) {
    if smith(save).is_none() {
        return original!(save, a, b);
    }
    let Some([first, second]) = pair(save, a, b) else {
        return;
    };
    let swaps = [(first, second.data), (second, first.data)];
    let committed = CHARACTER.with(|c| {
        let bag = &mut c.equipment_box;
        if swaps.iter().any(|(g, _)| match g.cell {
            Cell::Sdk(id) => !g.item.is_some_and(|item| {
                bag.weapon(id)
                    .is_some_and(|w| current(w, item) && w.parameters.is_none_or(|p| p == g.data))
            }),
            Cell::Archived(id) => !bag.overflow.contains_key(&id),
            Cell::Native(_) => false,
            Cell::Empty => true,
        }) {
            return false;
        }
        // Same 24-byte exchange as 145C60. No rank, gems or box links move.
        for (g, data) in swaps {
            match g.cell {
                Cell::Sdk(id) => bag.weapon_mut(id).unwrap().parameters = Some(data),
                Cell::Native(i) => unsafe { set(save, 44 + 44 * u32::from(i), data.bytes()) },
                Cell::Archived(id) => {
                    let row = bag.overflow.get_mut(&id).unwrap();
                    unsafe { set(row.as_mut_ptr() as u32, 12, data.bytes()) };
                }
                Cell::Empty => unreachable!(),
            }
        }
        true
    });
    if committed {
        for item in [first.item, second.item].into_iter().flatten() {
            changed(item);
        }
    }
}

// GU's confirm path reads save+236028+logicalSlot directly, outside its
// 2,000-byte mask for a large box. Reproduce just that transition with the
// same pair validation as the commit. GU retains navigation and confirmation.
#[forge::hook(offset = 0x708258)]
unsafe fn exchange_input(owner: u32) -> u32 {
    let save = reserve::save();
    if smith(save) != Some(owner)
        || unsafe { read::<u8>(owner, 6) } != 0
        || unsafe { read::<u32>(owner, 108) } & 0x7000 != 0x2000
    {
        return original!(owner);
    }
    unsafe {
        let a = smith_slot(owner);
        let b = smith_slot(owner + 36);
        if pair(save, a, b).is_none() {
            gu!(0x54f260, 0, 3);
            return 0;
        }
        gu!(0x54ecc0, owner + 8396, 1);
        gu!(0x54ecc0, owner + 8072, 1);
        set(owner, 6, 2u8);
        set(owner, 67, 0u8);
        set(owner, 104, b as u16);
        set(owner, 168, 7.5f32);
        let panel = gu!(0x65cb3c, owner, 5);
        let page = if panel != 0 {
            gu!(0x5853d8, panel, 25)
        } else {
            99
        };
        let columns = u32::from(read::<u8>(owner, 8086)).max(1);
        let index = if page == 99 { 0 } else { page };
        set(owner, 8088, (index / columns) as u16);
        set(owner, 8085, (index % columns) as u8);
        gu!(0x70a30c, owner, a / 100, a % 100, b / 100, b % 100);
        gu!(0x65e5bc, 20, 1, 14, 195, 0, 0, 0);
        gu!(0x65e794, 0);
        gu!(0x54f260, 0, 1);
    }
    0
}
