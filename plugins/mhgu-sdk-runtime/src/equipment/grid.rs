//! Shared hunter equipment grid for equipment management, the smithy and weapon shop.
use super::{
    fallback,
    inventory::{INVENTORY_LIMIT, NATIVE_SLOTS},
    layout::{self, Cell},
};
use crate::{
    gu::{gu, read, set},
    save::CHARACTER,
    weapon::{inventory, menu::ranged, style::arts},
};
use alloc::{collections::BTreeMap, vec::Vec};
use mhgu_sdk::{sync::Shared, weapon::WeaponInstance};

// Temporary UI copies use GU's great sword category.
const WEAPON_RECORD_TAG: u32 = 7;

#[repr(C)]
struct Row {
    record: [u32; 11],
    instance: WeaponInstance,
    equipment: inventory::RegisteredEquipment,
    ranged: bool,
}

struct Grid {
    owner: u32,
    panel: u32,
    rows: Vec<Row>,
    slots: Vec<Cell>,
    missing: BTreeMap<Cell, missing::Placeholder>,
    filter: (u32, u32),
    preview: Option<Vec<usize>>,
    view: View,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Management,
    Smith,
    Decorations,
    Sale,
    NativeUpgrade,
}

#[derive(Clone, Copy)]
enum Phase {
    Opening,
    Comparison,
    Input,
    Draw,
    Facility,
}

#[derive(Clone, Copy)]
struct Scope {
    owner: u32,
    save: u32,
    thread: u32,
    phase: Phase,
    compared_current: bool,
    draw_start: u32,
    sorted: bool,
}

static GRID: Shared<Option<Grid>> = Shared::new(None);
static SCOPE: Shared<Option<Scope>> = Shared::new(None);

fn thread_id() -> u32 {
    let current: unsafe extern "C" fn() -> u32 =
        unsafe { core::mem::transmute(forge::mem::text_addr() + 0x13effd4) };
    unsafe { current() }
}

fn scope() -> Option<Scope> {
    SCOPE
        .with(|scope| *scope)
        .filter(|scope| scope.thread == thread_id())
}

fn for_save(save: u32) -> Option<Scope> {
    scope().filter(|scope| scope.save == save)
}

fn with_scope<T>(owner: u32, phase: Phase, native: impl FnOnce() -> T) -> T {
    let save = unsafe { read(forge::mem::text_addr(), 0x1856fe8) };
    let thread = thread_id();
    let previous = SCOPE.with(|scope| {
        scope.replace(Scope {
            owner,
            save,
            thread,
            phase,
            compared_current: false,
            draw_start: 0,
            sorted: false,
        })
    });
    let result = native();
    SCOPE.with(|scope| *scope = previous);
    result
}

pub(crate) fn close() {
    GRID.with(|grid| *grid = None);
}

fn owner_is(owner: u32) -> bool {
    GRID.with(|grid| grid.as_ref().is_some_and(|grid| grid.owner == owner))
}

fn row<T>(slot: u32, f: impl FnOnce(&Row) -> T) -> Option<T> {
    GRID.with(|grid| {
        let grid = grid.as_ref()?;
        let Cell::Sdk(id) = *grid.slots.get(slot as usize)? else {
            return None;
        };
        let index = grid
            .rows
            .binary_search_by_key(&id, |r| r.instance.id)
            .ok()?;
        Some(f(&grid.rows[index]))
    })
}

// GU returns a record even for a vacant in-range slot. In the smithy
// 6FF02C needs that record to clear the last weapon's branches and hint.
fn row_or_empty(slot: u32) -> u32 {
    static EMPTY: [u32; 11] = [0; 11];
    if slot >= INVENTORY_LIMIT as u32 {
        return 0;
    }
    row(slot, |r| r.record.as_ptr() as u32).unwrap_or(EMPTY.as_ptr() as u32)
}

fn save_grid(grid: &Grid) {
    CHARACTER.with(|p| {
        layout::store(&mut p.equipment_box, &grid.slots, |i| {
            reserve::item(reserve::save(), i)
        })
    });
}

// Calls on an already translated index must never translate it a second time.
pub(crate) fn physical_call<T>(f: impl FnOnce() -> T) -> T {
    if scope().is_none() {
        return f();
    }
    let previous = SCOPE.with(Option::take);
    let result = f();
    SCOPE.with(|s| *s = previous);
    result
}

fn source(slot: u32) -> Cell {
    GRID.with(|g| {
        g.as_ref()
            .and_then(|g| g.slots.get(slot as usize))
            .copied()
            .unwrap_or_default()
    })
}

fn native(save: u32, slot: u32) -> Option<u32> {
    for_save(save)?;
    let cell = GRID.with(|g| {
        let grid = g.as_ref()?;
        let cell = *grid.slots.get(slot as usize)?;
        (!grid.missing.contains_key(&cell)).then_some(cell)
    })?;
    resident(save, slot, cell)
}

fn resident(save: u32, slot: u32, cell: Cell) -> Option<u32> {
    match cell {
        Cell::Native(index) => Some(u32::from(index)),
        Cell::Archived(id) => reserve::resident(save, id, slot),
        _ => None,
    }
}

fn draw_slot(slot: u32) -> u32 {
    let Some(s) = scope() else {
        return slot;
    };
    let logical = s.draw_start + slot;
    if s.sorted {
        GRID.with(|g| g.as_ref()?.preview.as_ref()?.get(logical as usize).copied())
            .map_or(logical, |i| i as u32)
    } else {
        logical
    }
}

fn panel_slot(panel: u32) -> Option<u32> {
    let cursor = unsafe { read::<u32>(panel, 88) };
    (cursor != 0).then(|| {
        draw_slot(unsafe {
            u32::from(read::<u8>(cursor, 20)) + 10 * u32::from(read::<u8>(cursor, 21))
        })
    })
}

fn populate(owner: u32, panel: u32, view: View) {
    let rows: Vec<Row> = inventory::inventory()
        .into_iter()
        .filter_map(|(instance, entry)| {
            let (_, equipment) = inventory::definition(instance.equipment.get())?;
            let mut record = [0; 11];
            // DADF0 copies bytes 4..40 into the native comparison and socket panels.
            // 6F5940 checks for a real catalogue row before opening the
            // jewel picker. Only its UI copy uses the stock starter sword.
            let base = if view == View::Decorations { 1 } else { 0xffff };
            record[1] = WEAPON_RECORD_TAG | (base << 16);
            record[9] = u32::from_le_bytes(*b"FZBX");
            record[7] = u32::from(instance.equipment.get());
            record[8] = u32::from(instance.upgrade);
            let [a, b, c] = crate::weapon::decorations::installed(instance.id);
            record[2] = u32::from(a) << 16;
            record[3] = u32::from(b) | u32::from(c) << 16;
            Some(Row {
                record,
                instance,
                equipment,
                ranged: ranged(entry.style.weapon),
            })
        })
        .collect();
    let save = reserve::save();
    let size = reserve::capacity();
    let present = (0..size).filter(|&i| reserve::used(save, i));
    let slots = CHARACTER.with(|p| layout::merge(&p.equipment_box, present, usize::from(size)));
    let mut missing = BTreeMap::new();
    for &cell in &slots {
        if let Some(info) = missing::Info::inspect(save, cell) {
            let mut placeholder = missing::Placeholder::new(info);
            if view == View::Sale {
                // 6EAE68 gates the sale prompt on a nonzero ID. Leave
                // category zero so no catalogue stats are shown.
                placeholder.record[1] = 1 << 16;
            }
            missing.insert(cell, placeholder);
        }
    }
    let grid = Grid {
        owner,
        panel,
        rows,
        slots,
        missing,
        view,
        filter: (
            match view {
                View::Management => 1,
                View::Decorations => 4,
                View::Sale => 5,
                View::Smith | View::NativeUpgrade => 6,
            },
            0xffff,
        ),
        preview: None,
    };
    save_grid(&grid);
    GRID.with(|g| *g = Some(grid));
}

fn equipped_sdk_slot() -> Option<usize> {
    let equipped = inventory::selection()?;
    GRID.with(|g| {
        g.as_ref()?
            .slots
            .iter()
            .position(|&cell| cell == Cell::Sdk(equipped))
    })
}

// GU enters the equipment grid from the third stock smithy row (6F1AE8).
#[forge::hook(offset = 0x6f2b30)]
unsafe fn open_smith(owner: u32) -> u32 {
    open_facility(owner, View::Smith, || original!(owner))
}

#[forge::hook(offset = 0x6f2fd8)]
unsafe fn open_decorations(owner: u32) -> u32 {
    open_facility(owner, View::Decorations, || original!(owner))
}

#[forge::hook(offset = 0x6e9388)]
unsafe fn open_sale(owner: u32) -> u32 {
    open_facility(owner, View::Sale, || original!(owner))
}

fn open_facility(owner: u32, view: View, open: impl FnOnce() -> u32) -> u32 {
    if !crate::save::character_loaded() || reserve::save() == 0 {
        return open();
    }
    populate(owner, unsafe { gu!(0x65cb3c, owner, 8) }, view);
    with_scope(owner, Phase::Facility, || {
        let result = open();
        // 6FE108 starts at cell zero even if the equipped weapon is on
        // another page. Refresh the same panels as a smithy cursor move.
        if view != View::Sale
            && let Some(slot) = equipped_sdk_slot().map(|i| i as u32)
            && slot != smith_slot(owner)
            && row(slot, |_| ()).is_some()
        {
            set_smith_slot(owner, slot);
            unsafe {
                gu!(0x6ff02c, owner, slot / 100, slot % 100, 1, 0, 0, 0, 0);
                if view == View::Decorations {
                    gu!(0x6fe2dc, owner);
                    gu!(0x6fe43c, owner);
                } else {
                    gu!(0x7026b8, owner);
                    gu!(0x702784, owner);
                }
            }
        }
        result
    })
}

fn view_of(owner: u32) -> Option<View> {
    GRID.with(|g| g.as_ref().filter(|g| g.owner == owner).map(|g| g.view))
}

fn facility_input(owner: u32, view: View, input: impl FnOnce() -> u32) -> u32 {
    if view_of(owner) != Some(view) {
        return input();
    }
    let result = with_scope(owner, Phase::Facility, input);
    if result == 2 {
        close();
    }
    result
}

#[forge::hook(offset = 0x6f5940)]
unsafe fn decoration_input(owner: u32) -> u32 {
    facility_input(owner, View::Decorations, || original!(owner))
}

#[forge::hook(offset = 0x6eae68)]
unsafe fn sale_input(owner: u32) -> u32 {
    facility_input(owner, View::Sale, || original!(owner))
}

// 6FE108 initializes a 10x10 cursor at owner + 8360.
fn smith_slot(owner: u32) -> u32 {
    unsafe {
        u32::from(read::<u16>(owner, 8384)) * 100
            + u32::from(read::<u8>(owner, 8381)) * 10
            + u32::from(read::<u8>(owner, 8380))
    }
}

fn set_smith_slot(owner: u32, slot: u32) {
    unsafe {
        set(owner, 8380, (slot % 10) as u8);
        set(owner, 8381, (slot / 10 % 10) as u8);
        set(owner, 8384, (slot / 100) as u16);
    }
}

#[forge::hook(offset = 0x6f7220)]
unsafe fn smith_input(owner: u32) -> u32 {
    let view = view_of(owner);
    let Some(View::Smith | View::NativeUpgrade) = view else {
        return original!(owner);
    };
    let mut physical = view == Some(View::NativeUpgrade);
    // 70301C writes the cursor index straight to 1431F8 and 147B80. Hand
    // GU its real slot for the entire recipe/kinsect flow, including previews.
    if !physical
        && unsafe { read::<u8>(owner, 5) == 1 && read::<u32>(owner, 108) & 0x7000 == 0x2000 }
    {
        let slot = smith_slot(owner);
        if missing::at(slot).is_none()
            && let Some(index) = resident(reserve::save(), slot, source(slot))
        {
            set_smith_slot(owner, index);
            GRID.with(|g| g.as_mut().unwrap().view = View::NativeUpgrade);
            physical = true;
        }
    }
    let result = if physical {
        original!(owner)
    } else {
        with_scope(owner, Phase::Facility, || original!(owner))
    };
    let state = unsafe { read::<u8>(owner, 5) };
    if result == 2 {
        close();
    } else if physical && state == 1 {
        let item = Cell::Native(smith_slot(owner) as u16);
        let slot = GRID.with(|g| {
            let grid = g.as_mut()?;
            grid.view = View::Smith;
            grid.slots.iter().position(|&cell| cell == item)
        });
        set_smith_slot(owner, slot.unwrap_or(0) as u32);
    }
    if result == 2 || state == 1 {
        crate::weapon::model::preview(0);
    }
    result
}

pub(crate) fn smith_instance(owner: u32, slot: Option<u32>) -> Option<WeaponInstance> {
    scope().filter(|s| s.owner == owner && matches!(s.phase, Phase::Facility))?;
    if view_of(owner) != Some(View::Smith) {
        return None;
    }
    let slot = slot.unwrap_or_else(|| smith_slot(owner));
    let id = row(slot, |r| r.instance.id)?;
    inventory::owned_equipment(id).map(|(item, _)| item)
}

pub(crate) fn upgraded(item: WeaponInstance) {
    GRID.with(|grid| {
        if let Some(row) = grid
            .as_mut()
            .and_then(|g| g.rows.iter_mut().find(|r| r.instance.id == item.id))
        {
            row.instance = item;
            if let Some((_, equipment)) = inventory::definition(item.equipment.get()) {
                row.equipment = equipment;
            }
            let [a, b, c] = crate::weapon::decorations::installed(item.id);
            row.record[2] = u32::from(a) << 16;
            row.record[3] = u32::from(b) | u32::from(c) << 16;
            row.record[7] = u32::from(item.equipment.get());
            row.record[8] = u32::from(item.upgrade);
        }
    });
}

mod management;
mod missing;
pub(super) use missing::native_missing;
pub(crate) mod reserve;

#[forge::hook(offset = 0x718084)]
unsafe fn update_child(owner: u32) -> u32 {
    let kind = unsafe { read::<u32>(owner, 132) };
    // The two charm-only controllers build private filtered lists with GU indices.
    let state = unsafe { read::<u32>(owner, 88) };
    if !matches!(kind, 0 | 2 | 4 | 5)
        || !matches!(state, 1 | 2)
        || !crate::save::character_loaded()
        || reserve::save() == 0
    {
        if owner_is(owner) {
            close();
        }
        return original!(owner);
    }
    let opening = state == 1;
    if opening || !owner_is(owner) {
        if opening {
            let pad = unsafe { read::<u32>(forge::mem::text_addr(), 0x188c670) };
            if pad == 0 || unsafe { read::<u32>(pad, 27644) } & 0x2000 == 0 {
                if owner_is(owner) {
                    close();
                }
                return original!(owner);
            }
        }
        populate(owner, unsafe { gu!(0x65cb3c, owner, 2) }, View::Management);
    }
    let phase = if opening && kind == 0 {
        Phase::Opening
    } else {
        Phase::Input
    };
    let result = with_scope(owner, phase, || original!(owner));
    if result == 0 || unsafe { read::<u32>(owner, 88) } == 1 {
        close();
    } else if opening
        && matches!(kind, 0 | 2)
        && let Some(slot) = equipped_sdk_slot()
    {
        unsafe {
            set(owner, 392, (slot % 10) as u8);
            set(owner, 393, (slot / 10 % 10) as u8);
            set(owner, 396, (slot / 100) as u16);
            set(owner, 824, slot as u32);
            with_scope(owner, Phase::Input, || gu!(0x72ab38, owner, kind, 0));
        }
    }
    result
}

pub(crate) unsafe fn projected(record: u32) -> Option<crate::weapon::records::DisplayEquipment> {
    if record == 0 || scope().is_none() {
        return None;
    }
    unsafe {
        if read::<u16>(record, 4) & 31 != WEAPON_RECORD_TAG as u16
            || read::<u32>(record, 36) != u32::from_le_bytes(*b"FZBX")
        {
            return None;
        }
        let mut w = crate::weapon::records::DisplayEquipment::registered(
            read(record, 28),
            read(record, 32),
        )?;
        w.jewels = read(record, 10);
        Some(w)
    }
}

unsafe extern "C" fn box_size(save: u32, kind: u32) -> u32 {
    if kind == 0 && for_save(save).is_some() {
        return GRID.with(|g| g.as_ref().map_or(0, |g| g.slots.len() as u32));
    }
    physical_capacity(kind)
}

fn physical_capacity(kind: u32) -> u32 {
    // 1418E4 loads the player pointer through a PC-relative literal.
    let (base_slots, slots_per_unlock) = match kind {
        0 => (1000, 200),
        1 => (300, 100),
        _ => return 0,
    };
    unsafe {
        let player = read::<u32>(forge::mem::text_addr(), 0x1897f78);
        if player == 0 {
            return base_slots;
        }
        let flags = read::<u32>(player, 2392);
        base_slots
            + (flags & (3 << 21)).count_ones() * 200
            + gu!(0x525878, player) * slots_per_unlock
    }
}

#[forge::hook(offset = 0x14394c)]
unsafe fn cell(save: u32, kind: u32, page: u32, slot: u32) -> u32 {
    if kind == 0
        && let Some(scope) = for_save(save)
    {
        let slot = draw_slot(page * 100 + slot);
        if let Some(i) = native(save, slot) {
            return save + 28 + 44 * i;
        }
        // The native initializer's actor comparison is for retail equipment.
        if matches!(scope.phase, Phase::Opening) {
            return 0;
        }
        if matches!(scope.phase, Phase::Facility) {
            if view_of(scope.owner) == Some(View::Sale)
                && let Some(ptr) = missing::record(slot)
            {
                return ptr;
            }
            return row_or_empty(slot);
        }
        if missing::at(slot).is_some() {
            return missing::ICON.as_ptr() as u32;
        }
        return row(slot, |r| r.record.as_ptr() as u32).unwrap_or(0);
    }
    original!(save, kind, page, slot)
}

#[forge::hook(offset = 0x143894)]
unsafe fn selection(save: u32, kind: u32, slot: u32) -> u32 {
    if kind == 0
        && let Some(scope) = for_save(save)
    {
        let slot = draw_slot(slot);
        if let Some(i) = native(save, slot) {
            return save + 28 + 44 * i;
        }
        let view = view_of(scope.owner);
        if matches!(view, Some(View::Smith | View::Sale)) {
            return row_or_empty(slot);
        }
        // The Change Equipment controller and its stat comparison can use
        // ordinary GU records. Other controllers still need the stored gems.
        if view == Some(View::Management)
            && unsafe { read::<u32>(scope.owner, 132) } == 0
            && let Some((_, info)) = missing::at(slot)
        {
            return fallback::record(info.part());
        }
        if matches!(scope.phase, Phase::Comparison) {
            // Native comparison reads only the retail weapon category here.
            let current = unsafe { inventory::current_equipment() };
            return if current != 0 && row(slot, |_| ()).is_some() {
                current + 24
            } else {
                0
            };
        }
        if let Some(ptr) = missing::record(slot) {
            return ptr;
        }
        return row_or_empty(slot);
    }
    original!(save, kind, slot)
}

#[forge::hook(offset = 0x144c04)]
unsafe fn can_equip(save: u32, slot: u32) -> u32 {
    if let Some(index) = native(save, slot) {
        return physical_call(|| unsafe { gu!(0x144c04, save, index) });
    }
    if let Some(s) = for_save(save) {
        let equipped = inventory::selection();
        if let Some((cell, info)) = missing::at(slot) {
            // Wearing an armor part again removes it. A weapon must be
            // replaced, including a missing SDK weapon over a native one.
            return u32::from(
                unsafe { read::<u32>(s.owner, 132) } == 0
                    && (info.part() != 0 || !missing::worn(save, cell)),
            );
        }
        return u32::from(row(slot, |r| Some(r.instance.id) != equipped) == Some(true));
    }
    // GU 144C04 rejects its current weapon before testing weapon compatibility.
    // A return to that same physical record is a real change from an SDK weapon.
    if slot < 2000 && save != 0 && inventory::selection().is_some() {
        unsafe {
            let manager = read::<u32>(forge::mem::text_addr(), 0x1885b58);
            let eq = gu!(0x277454, manager);
            if (7..=21).contains(&(read::<u8>(save, 32 + slot * 44) & 31))
                && eq != 0
                && gu!(0xe100c, eq + 4, 0) == slot
                && gu!(0x276278, manager) != 0
            {
                return 1;
            }
        }
    }
    original!(save, slot)
}

#[forge::hook(offset = 0x1440c8)]
unsafe fn category(save: u32, kind: u32, slot: u32) -> u32 {
    if kind == 0
        && let Some(i) = native(save, slot)
    {
        return physical_call(|| original!(save, kind, i));
    }
    if kind == 0 && for_save(save).is_some() {
        if let Some((_, info)) = missing::at(slot) {
            return info.part();
        }
        return if row(slot, |_| ()).is_some() { 0 } else { 6 };
    }
    original!(save, kind, slot)
}

#[forge::hook(offset = 0x144190)]
unsafe fn occupied(save: u32, kind: u32, slot: u32) -> u32 {
    if kind == 0
        && let Some(i) = native(save, slot)
    {
        return physical_call(|| original!(save, kind, i));
    }
    if kind == 0 && for_save(save).is_some() {
        return u32::from(source(slot) != Cell::Empty);
    }
    original!(save, kind, slot)
}

#[forge::hook(offset = 0x141944)]
unsafe fn equipment_type(save: u32, kind: u32, slot: u32) -> u32 {
    if kind == 0
        && let Some(i) = native(save, slot)
    {
        return physical_call(|| original!(save, kind, i));
    }
    if kind == 0 && for_save(save).is_some() {
        if let Some((_, info)) = missing::at(slot) {
            return if info.kind == 0 {
                WEAPON_RECORD_TAG
            } else {
                u32::from(info.kind)
            };
        }
        return row(slot, |r| r.record[1] & 31).unwrap_or(0);
    }
    original!(save, kind, slot)
}

// GU also calls 144590 before selling or mutating the physical backing slot.
// Keep those checks physical and resolve the visible mark at its UI callers.
#[unsafe(naked)]
unsafe extern "C" fn equipped(_save: u32, _slot: u32) -> u32 {
    core::arch::naked_asm!("mov r2, lr", "b {query}", query = sym equipped_at);
}

unsafe extern "C" fn equipped_at(save: u32, slot: u32, caller: u32) -> u32 {
    let slot = draw_slot(slot);
    if let Some(i) = native(save, slot) {
        return physical_call(|| unsafe { equipped_at(save, i, caller) });
    }
    if for_save(save).is_some() {
        if let Some((cell, _)) = missing::at(slot) {
            return u32::from(missing::worn(save, cell));
        }
        let equipped = inventory::selection();
        return u32::from(row(slot, |r| Some(r.instance.id) == equipped) == Some(true));
    }
    // 144594 uses the same literal-load pattern to reach the hunter manager.
    unsafe {
        let manager = read::<u32>(forge::mem::text_addr(), 0x1885b58);
        let equipment = gu!(0x277454, manager);
        if equipment == 0 {
            return 0;
        }
        let weapon = gu!(0xe100c, equipment + 4, 0) == slot;
        if weapon {
            let ui = matches!(
                caller.wrapping_sub(forge::mem::text_addr()),
                0x5b6db4 | 0x5b6ebc | 0x5b9330 | 0x6f6e94 | 0x71f3b4 | 0x720d90 | 0x72abb8
            );
            return u32::from(!ui || inventory::selection().is_none());
        }
        u32::from((1..7).any(|part| gu!(0xe100c, equipment + 4, part) == slot))
    }
}

#[forge::hook(offset = 0x1449b4)]
unsafe fn compatible(save: u32, slot: u32) -> u32 {
    if let Some(i) = native(save, slot) {
        return physical_call(|| unsafe {
            inventory::with_effective_weapon_kind(|| original!(save, i))
        });
    }
    if for_save(save).is_some() {
        return u32::from(missing::at(slot).is_some() || row(slot, |_| ()).is_some());
    }
    unsafe { inventory::with_effective_weapon_kind(|| original!(save, slot)) }
}

#[forge::hook(offset = 0x144880)]
unsafe fn fusion_compatible(save: u32, kind: u32, slot: u32) -> u32 {
    if kind == 0 {
        return unsafe { inventory::with_effective_weapon_kind(|| original!(save, kind, slot)) };
    }
    original!(save, kind, slot)
}

// 144AD8 loads a PC-relative literal in its second instruction, so replace it
// directly instead of bouncing through a Forge trampoline.
unsafe extern "C" fn fusion_preview_compatible(_save: u32, record: u32) -> u32 {
    if record == 0 {
        return 0;
    }
    unsafe {
        let manager = read::<u32>(forge::mem::text_addr(), 0x1885b58);
        let equipment = gu!(0x277454, manager);
        if equipment == 0 {
            return 0;
        }
        let category = u32::from(read::<u16>(record, 4) & 0x1f);
        if category == 0 {
            return 0;
        }
        if gu!(0xdae68, category) == 0 {
            return 1;
        }
        let kind = if let Some((_, entry)) = inventory::selected()
            && let Some(weapon_kind) = entry.kind
        {
            if weapon_kind.ranged { 10u8 } else { 0u8 }
        } else {
            read::<u8>(equipment, 1236)
        };
        match kind {
            4..=6 | 10 => gu!(0xdb160, record),
            15 => 0,
            _ => gu!(0xdb0b0, record),
        }
    }
}

#[forge::hook(offset = 0x58a188)]
unsafe fn class_label(panel: u32) -> u32 {
    unsafe { inventory::with_effective_weapon_kind(|| original!(panel)) }
}

#[forge::hook(offset = 0x58ef9c)]
unsafe fn armor_class_label(panel: u32) -> u32 {
    unsafe { inventory::with_effective_weapon_kind(|| original!(panel)) }
}

#[forge::hook(offset = 0x144b68)]
unsafe fn can_remove(save: u32, slot: u32) -> u32 {
    if let Some(i) = native(save, slot) {
        return physical_call(|| unsafe {
            inventory::with_effective_weapon_kind(|| original!(save, i))
        });
    }
    if for_save(save).is_some() {
        return u32::from(
            missing::at(slot)
                .is_some_and(|(cell, info)| info.part() != 0 && missing::equipped(save, cell)),
        );
    }
    original!(save, slot)
}

#[forge::hook(offset = 0x145b58)]
unsafe fn weapon_class(save: u32, slot: u32) -> u32 {
    if let Some(s) = for_save(save)
        && matches!(s.phase, Phase::Input)
        && unsafe { read::<u32>(s.owner, 136) } == 1
    {
        // GU's confirmation compares the equipped weapon, then the target.
        if s.compared_current {
            if let Some(i) = native(save, slot) {
                return physical_call(|| original!(save, i));
            }
            if missing::at(slot).is_some_and(|(_, info)| info.part() == 0) {
                return 0;
            }
            return row(slot, |r| u32::from(r.ranged)).unwrap_or(255);
        }
        SCOPE.with(|scope| scope.as_mut().unwrap().compared_current = true);
        if let Some((_, entry)) = inventory::selected() {
            return u32::from(ranged(entry.style.weapon));
        }
        if fallback::selected_missing()
            || (slot < u32::from(NATIVE_SLOTS)
                && reserve::item(save, slot as u16).is_some_and(native_missing))
        {
            return 0;
        }
    }
    if let Some((_, entry)) = inventory::selected()
        && let Some(kind) = entry.kind
    {
        let current = unsafe { inventory::current_equipment() };
        if current != 0 && unsafe { gu!(0xe100c, current + 4, 0) } == slot {
            return u32::from(kind.ranged);
        }
    }
    original!(save, slot)
}

// GU prepares and applies its stock sort through these save entry points.
unsafe extern "C" fn build_sort(save: u32, kind: u32) -> u32 {
    if kind == 0 && for_save(save).is_some() {
        GRID.with(|g| {
            if let Some(g) = g {
                g.preview = Some(reserve::order(save, g));
            }
        });
        return 0;
    }
    // 149360 branches relative to the entry. Call each original sort directly.
    unsafe {
        match kind {
            0 => gu!(0x142268, save, kind),
            1 => gu!(0x149374, save, kind),
            _ => save,
        }
    }
}

#[forge::hook(offset = 0x1424ec)]
unsafe fn apply_sort(save: u32, kind: u32) -> u32 {
    if kind == 0 && for_save(save).is_some() {
        GRID.with(|grid| {
            if let Some(grid) = grid.as_mut() {
                let order = grid
                    .preview
                    .take()
                    .unwrap_or_else(|| reserve::order(save, grid));
                grid.slots = order.into_iter().map(|i| grid.slots[i]).collect();
                save_grid(grid);
            }
        });
        return 0;
    }
    if kind == 0 && save != 0 && save == reserve::save() && crate::save::character_loaded() {
        let result = crate::equipment::sets::retail_sort(save, reserve::capacity(), || {
            original!(save, kind)
        });
        // The kinsect exchange list can sort GU's underlying bank.
        if let Some((owner, panel)) = GRID.with(|g| {
            let grid = g.as_ref().filter(|g| g.view == View::NativeUpgrade)?;
            Some((grid.owner, grid.panel))
        }) {
            populate(owner, panel, View::NativeUpgrade);
        }
        return result;
    }
    original!(save, kind)
}

#[forge::hook(offset = 0x149e6c)]
unsafe fn stock_box_view(save: u32, kind: u32, mode: u32, slot: u32) -> u32 {
    if kind == 0 && for_save(save).is_some() {
        GRID.with(|g| {
            if let Some(g) = g {
                g.filter = (mode, slot)
            }
        });
        return 0;
    }
    original!(save, kind, mode, slot)
}

#[forge::hook(offset = 0x72aa48)]
unsafe fn skill_cursor(owner: u32, slot: u32) -> u32 {
    if let Some(i) = native(reserve::save(), slot) {
        return physical_call(|| original!(owner, i));
    }
    if scope().is_some_and(|s| s.owner == owner) {
        let current = unsafe { inventory::current_equipment() };
        let fallback = missing::at(slot).is_some();
        if (!fallback && row(slot, |_| ()).is_none())
            || current == 0
            || unsafe { read::<u32>(current, 396) } == 0
        {
            unsafe {
                gu!(0x54edec, owner + 444, 5, 0, 0);
                gu!(0x54ee34, owner + 444, 0, 6);
            }
            return 0;
        }
        if fallback {
            return original!(owner, slot);
        }
        return with_scope(owner, Phase::Comparison, || original!(owner, slot));
    }
    original!(owner, slot)
}

// 1446B8 normally rebuilds jewel points in the retail inventory cell by index.
// The extension candidate has a different inventory and is evaluated on its copy below.
#[forge::hook(offset = 0x1446b8)]
unsafe fn refresh_cell(save: u32, kind: u32, slot: u32) -> u32 {
    if kind == 0
        && let Some(i) = native(save, slot)
    {
        return physical_call(|| original!(save, kind, i));
    }
    if kind == 0 && for_save(save).is_some() {
        return u32::from(row(slot, |_| ()).is_some());
    }
    original!(save, kind, slot)
}

// GU makes an independent cEquip for each side of its skill comparison.
#[forge::hook(offset = 0x72c6cc)]
unsafe fn compare_weapon(arg: u32, copy: u32, slot: u32) -> u32 {
    if scope().is_some_and(|s| matches!(s.phase, Phase::Comparison)) {
        if let Some((item, ranged)) = row(slot, |r| (r.instance, r.ranged)) {
            unsafe {
                inventory::check_armor(copy, ranged, false);
                crate::weapon::records::remember(
                    copy,
                    crate::weapon::records::DisplayEquipment::owned(item),
                );
                gu!(0x26e580, copy, 1);
                gu!(0x26fc24, copy);
                let session: u32 = read(forge::mem::text_addr(), 0x188ca48);
                let slot = if session != 0 {
                    gu!(0x3f8398, session)
                } else {
                    0
                };
                return gu!(
                    0x4d0720,
                    read::<u32>(forge::mem::text_addr(), 0x1896c20),
                    slot,
                    copy
                );
            }
        }
        return 0;
    }
    original!(arg, copy, slot)
}

#[forge::hook(offset = 0x72ab38)]
unsafe fn details(owner: u32, kind: u32, phase: u32) -> u32 {
    if kind != 0 || !scope().is_some_and(|s| s.owner == owner) || phase != 0 {
        return original!(owner, kind, phase);
    }
    unsafe {
        if missing::at(read(owner, 824)).is_some() {
            return original!(owner, kind, phase);
        }
        if let Some(i) = native(reserve::save(), read(owner, 824)) {
            let logical = read::<u32>(owner, 824);
            set(owner, 824, i);
            let out = physical_call(|| original!(owner, kind, phase));
            set(owner, 824, logical);
            return out;
        }
        let current = inventory::current_equipment();
        if current != 0 && read::<u32>(current, 396) != 0 {
            return with_scope(owner, Phase::Comparison, || original!(owner, kind, phase));
        }
        let candidate = row(read(owner, 824), |r| (r.equipment, r.instance));
        if candidate.is_none() {
            gu!(0x65cc0c, owner, 3);
            gu!(0x65cc0c, owner, 4);
            return 0;
        }
        let current_panel = gu!(0x65cbe8, owner, 3);
        let panel = gu!(0x65cbe8, owner, 4);
        if current_panel != 0 && panel != 0 {
            if let Some((item, _)) = inventory::selected()
                && let Some((_, equipment)) = inventory::definition(item.equipment.get())
            {
                crate::weapon::menu::details_for_equipment(
                    current_panel,
                    Some(equipment),
                    u32::from(item.upgrade) + 1,
                    crate::weapon::decorations::installed(item.id),
                    inventory::local_equipment(),
                );
            } else {
                let equipment = inventory::local_equipment();
                let record = if equipment == 0 { 0 } else { equipment + 24 };
                gu!(0x57f468, current_panel, record, 0, 0, 0, 0x8000, 0, 0);
            }
        }
        crate::weapon::menu::details(
            if panel == 0 { current_panel } else { panel },
            candidate.map(|(e, _)| e),
            candidate.map_or(0, |(_, item)| u32::from(item.upgrade) + 1),
            candidate.map_or([0; 3], |(_, item)| {
                crate::weapon::decorations::installed(item.id)
            }),
        );
    }
    0
}

fn row_display(panel: u32, record: u32) -> Option<(inventory::RegisteredEquipment, u16)> {
    if !matches!(scope()?.phase, Phase::Draw) {
        return None;
    }
    GRID.with(|grid| {
        let grid = grid.as_ref().filter(|grid| grid.panel == panel)?;
        let begin = grid.rows.as_ptr() as u32;
        let at = record.checked_sub(begin)? as usize / core::mem::size_of::<Row>();
        let row = grid.rows.get(at)?;
        (row.record.as_ptr() as u32 == record).then_some((row.equipment, row.instance.upgrade))
    })
}

#[forge::hook(offset = 0x56ea38)]
unsafe fn icon(panel: u32, group: u32, part: u32, record: u32, style: u32, flag: u32) -> u32 {
    if record == missing::ICON.as_ptr() as u32 {
        unsafe {
            gu!(0x56e6a8, panel, group, part, 0, 12);
            let palette = read::<u32>(forge::mem::text_addr(), 0x1899458);
            return gu!(
                0x56e6fc,
                panel,
                group,
                part,
                gu!(0x560d3c, palette, 3, flag)
            );
        }
    }
    if let Some((entry, _)) = row_display(panel, record) {
        return unsafe { crate::weapon::icon::equipment(panel, group, part, entry) };
    }
    if let Some(w) = unsafe { crate::weapon::records::for_record(record) } {
        return unsafe { crate::weapon::icon::equipment(panel, group, part, w.definition) };
    }
    original!(panel, group, part, record, style, flag)
}

#[forge::hook(offset = 0x5b973c)]
unsafe fn name(panel: u32, record: u32, kind: u32) -> u32 {
    if let Some((entry, _)) = row_display(panel, record) {
        let (count, room) = crate::weapon::menu::owned_count(entry.equipment.id.get());
        return unsafe {
            gu!(
                0x5b8f38,
                panel,
                entry.name.as_ptr() as u32,
                1,
                count,
                u32::from(room),
                0
            )
        };
    }
    original!(panel, record, kind)
}

fn panel_owner(panel: u32) -> Option<u32> {
    GRID.with(|grid| {
        grid.as_ref()
            .filter(|grid| grid.panel == panel && grid.view != View::NativeUpgrade)
            .map(|grid| grid.owner)
    })
}

#[forge::hook(offset = 0x5b91e0)]
unsafe fn draw(panel: u32) -> u32 {
    let Some(owner) = panel_owner(panel) else {
        return original!(panel);
    };
    let sorted = scope().is_some_and(|s| s.owner == owner && s.sorted);
    with_scope(owner, Phase::Draw, || {
        reserve::draw_page(owner, sorted, || {
            let out = original!(panel);
            missing::label(panel);
            out
        })
    })
}

#[forge::hook(offset = 0x5b6c78)]
unsafe fn draw_sort(panel: u32, kind: u32) -> u32 {
    if let Some(owner) = panel_owner(panel) {
        // 5B6C78 reads a fixed 2,000-cell scratch buffer. Route preview
        // through the regular renderer with a permutation of logical slots.
        return with_scope(owner, Phase::Draw, || {
            SCOPE.with(|scope| scope.as_mut().unwrap().sorted = true);
            unsafe { gu!(0x5b91e0, panel) }
        });
    }
    original!(panel, kind)
}

// The stock equipment-box confirmation (case 3) calls 144768 for equips.
#[forge::hook(offset = 0x144768)]
unsafe fn equip_native(save: u32, index: u32, refresh: u32) -> u32 {
    let index = if let Some(s) = for_save(save) {
        let cell = source(index);
        let confirm = matches!(s.phase, Phase::Input) && unsafe { read::<u32>(s.owner, 136) } == 3;
        if let Some((_, info)) = missing::at(index)
            && (!confirm
                || unsafe { read::<u32>(s.owner, 132) } != 0
                || missing::Info::inspect(save, cell) != Some(info))
        {
            return 0;
        }
        if let Cell::Sdk(id) = cell {
            return u32::from(confirm && inventory::select(Some(id)));
        }
        let Some(i) = resident(save, index, cell) else {
            return 0;
        };
        i
    } else {
        index
    };
    if save != 0 && index < u32::from(NATIVE_SLOTS) {
        let category = unsafe { read::<u8>(save, 44 * index + 32) } & 0x1f;
        if (7..=21).contains(&category) {
            let previous = arts::capture();
            inventory::set_selection(None);
            let out = physical_call(|| original!(save, index, refresh));
            arts::switched(previous);
            return out;
        }
    }
    physical_call(|| original!(save, index, refresh))
}

pub(super) fn install(base: u32) {
    forge::install_hook!(base, open_smith);
    forge::install_hook!(base, open_decorations);
    forge::install_hook!(base, decoration_input);
    forge::install_hook!(base, open_sale);
    forge::install_hook!(base, sale_input);
    forge::install_hook!(base, smith_input);
    forge::install_hook!(base, equip_native);
    reserve::install(base);
    management::install(base);
    forge::install_hook!(base, update_child);
    for (offset, replacement) in [
        (0x1418e0, box_size as unsafe extern "C" fn(u32, u32) -> u32),
        (0x144590, equipped),
        (0x144ad8, fusion_preview_compatible),
        (0x14935c, build_sort),
    ] {
        unsafe {
            forge::sys::hook::forge_hook_create(
                (base + offset) as *const _,
                replacement as *const _,
                core::ptr::null_mut(),
            );
        }
    }
    forge::install_hook!(base, cell);
    forge::install_hook!(base, selection);
    forge::install_hook!(base, can_equip);
    forge::install_hook!(base, category);
    forge::install_hook!(base, occupied);
    forge::install_hook!(base, equipment_type);
    forge::install_hook!(base, compatible);
    forge::install_hook!(base, fusion_compatible);
    forge::install_hook!(base, class_label);
    forge::install_hook!(base, armor_class_label);
    forge::install_hook!(base, can_remove);
    forge::install_hook!(base, weapon_class);
    forge::install_hook!(base, apply_sort);
    forge::install_hook!(base, stock_box_view);
    forge::install_hook!(base, skill_cursor);
    forge::install_hook!(base, compare_weapon);
    forge::install_hook!(base, refresh_cell);
    forge::install_hook!(base, details);
    forge::install_hook!(base, icon);
    forge::install_hook!(base, name);
    forge::install_hook!(base, draw);
    forge::install_hook!(base, draw_sort);
}
